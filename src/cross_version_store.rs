use std::path::Path;

use serde_json::{Value, json};

use crate::storage::archive::{compare_runs, read_index, read_rules};
use crate::storage::integrity::parse_document;
use crate::storage::verdict::{Metric, Verdict};

const SUITE_ID: &str = "bench.storage";

#[derive(Debug)]
pub struct StoreRow {
    pub label: String,
    pub version: String,
    pub commit: String,
    pub arch: String,
    pub wall_ms: f64,
    pub peak_rss_bytes: f64,
    pub output_bytes: f64,
    pub tool_version: Option<String>,
    pub verdicts: Vec<(String, Verdict)>,
}

fn release_key(version: &str) -> Vec<u64> {
    version
        .split('+')
        .next()
        .unwrap_or("")
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

fn text<'a>(doc: &'a Value, pointer: &str) -> &'a str {
    doc.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

fn median(doc: &Value, backend: &str, key: &str) -> Option<f64> {
    doc["cells"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["backend"] == backend && c["scenario"] == "generate_scan" && c["key"] == key)
        .and_then(|c| c["median"].as_f64())
}

fn run_document(doc: &Value, backend: &str) -> Result<Value, String> {
    let cell = |key: &str| {
        doc["cells"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| {
                c["backend"] == backend && c["scenario"] == "generate_scan" && c["key"] == key
            })
            .ok_or_else(|| format!("the document has no {key} cell for {backend}"))
    };
    let wall = cell("generate_scan.wall")?;
    let peak = cell("generate_scan.peak_rss")?;
    let value = |cell: &Value, scale: f64| cell["median"].as_f64().map(|v| v / scale);
    let fixture = text(wall, "/cell");
    let load = wall["machineLoad"].clone();
    let provenance = &doc["provenance"];
    Ok(json!({
        "family": "bench-run",
        "suite": SUITE_ID,
        "provenance": {
            "arch": provenance["arch"],
            "cpuModel": provenance["cpuModel"],
        },
        "protocol": {
            "warmups": doc["measurement"]["warmup"],
            "runs": doc["measurement"]["reps"]["generate"],
            "statistic": doc["measurement"]["interval"]["statistic"],
        },
        "fixtures": [{"id": format!("{SUITE_ID}/storage"), "digest": fixture}],
        "load": {"before": load},
        "rows": [
            {"metric": "storage/wall_s", "value": value(wall, 1000.0)},
            {"metric": "storage/peak_rss_bytes", "value": value(peak, 1.0)},
        ],
    }))
}

fn timed_metrics() -> Result<Vec<Metric>, String> {
    let timed = ["wall_s", "peak_rss_bytes"];
    let inventory: Value = serde_json::from_str(include_str!("../bench/suites.json"))
        .map_err(|e| format!("bench/suites.json does not parse: {e}"))?;
    let metrics = inventory["suites"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|suite| suite["id"] == SUITE_ID)
        .map(|suite| suite["metrics"].clone())
        .ok_or_else(|| format!("{SUITE_ID} is not in bench/suites.json"))?;
    let metrics: Vec<Metric> = serde_json::from_value(metrics)
        .map_err(|e| format!("the metrics of {SUITE_ID} do not parse: {e}"))?;
    Ok(metrics
        .into_iter()
        .filter(|m| timed.contains(&m.name.as_str()))
        .collect())
}

fn row(
    doc: &Value,
    backend: &str,
    tool_version: Option<String>,
    verdicts: Vec<(String, Verdict)>,
) -> Result<StoreRow, String> {
    let metric_median = |metric: &str| {
        let key = format!("generate_scan.{metric}");
        median(doc, backend, &key)
            .ok_or_else(|| format!("the document has no {key} median for {backend}"))
    };
    Ok(StoreRow {
        label: backend.to_string(),
        version: text(doc, "/provenance/library/version").to_string(),
        commit: text(doc, "/provenance/library/commit").to_string(),
        arch: text(doc, "/provenance/arch").to_string(),
        wall_ms: metric_median("wall")?,
        peak_rss_bytes: metric_median("peak_rss")?,
        output_bytes: metric_median("output_bytes")?,
        tool_version,
        verdicts,
    })
}

pub fn read(suite_dir: &Path) -> Result<Vec<StoreRow>, String> {
    let index = read_index(suite_dir).map_err(|e| format!("{}: {e}", suite_dir.display()))?;
    let mut documents = Vec::new();
    for entry in &index {
        let file = entry["file"].as_str().unwrap_or("");
        let path = suite_dir.join(file);
        let body =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let doc = parse_document(&body).map_err(|e| format!("{}: {e}", path.display()))?;
        documents.push(doc);
    }
    documents.sort_by(|a, b| text(b, "/startedAt").cmp(text(a, "/startedAt")));

    let latest = documents
        .iter()
        .find(|d| median(d, "pvec", "generate_scan.wall").is_some())
        .ok_or_else(|| {
            format!(
                "{}: no archived document has a pvec row",
                suite_dir.display()
            )
        })?;
    let latest_version = text(latest, "/provenance/library/version");
    let previous = documents
        .iter()
        .filter(|d| median(d, "pmtiles", "generate_scan.wall").is_some())
        .filter(|d| {
            release_key(text(d, "/provenance/library/version")) < release_key(latest_version)
        })
        .max_by_key(|d| {
            (
                release_key(text(d, "/provenance/library/version")),
                text(d, "/startedAt").to_string(),
            )
        })
        .ok_or_else(|| {
            format!(
                "{}: no previous release has a pmtiles row to put next to pvec {latest_version}",
                suite_dir.display()
            )
        })?;
    let gdal_version = latest
        .pointer("/provenance/invocation/resolved/externalTools/gdal-cog/version")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| {
            "the gdal-cog row has no pinned tool version in provenance.invocation.resolved.externalTools"
                .to_string()
        })?;

    let rules_suite = suite_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{} has no directory name", suite_dir.display()))?;
    let rules = read_rules(suite_dir.parent().unwrap_or(Path::new(".")), rules_suite)
        .map_err(|e| e.to_string())?;
    let metrics = timed_metrics()?;
    let baseline = run_document(previous, "pmtiles")?;
    let verdicts_of = |backend: &str| -> Result<Vec<(String, Verdict)>, String> {
        let head = run_document(latest, backend)?;
        Ok(compare_runs(&rules, &metrics, &baseline, &head)
            .into_iter()
            .map(|(key, verdict)| (key.rsplit('/').next().unwrap_or(&key).to_string(), verdict))
            .collect())
    };

    Ok(vec![
        row(latest, "pvec", None, verdicts_of("pvec")?)?,
        row(previous, "pmtiles", None, Vec::new())?,
        row(
            latest,
            "gdal-cog",
            Some(gdal_version),
            verdicts_of("gdal-cog")?,
        )?,
    ])
}
