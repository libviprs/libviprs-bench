use std::path::Path;

use serde_json::Value;

use crate::storage::archive::read_index;
use crate::storage::integrity::parse_document;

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
        .find(|c| {
            c["backend"] == backend && c["scenario"] == "generate_scan" && c["key"] == key
        })
        .and_then(|c| c["median"].as_f64())
}

fn row(doc: &Value, backend: &str, tool_version: Option<String>) -> Result<StoreRow, String> {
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

    Ok(vec![
        row(latest, "pvec", None)?,
        row(previous, "pmtiles", None)?,
        row(latest, "gdal-cog", Some(gdal_version))?,
    ])
}
