use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Map, Value, json};

const STEP_METRICS: [&str; 8] = [
    "encoded_bytes",
    "compressed_bytes",
    "cold_open_ms",
    "viewport_p50_ms",
    "viewport_p95_ms",
    "viewport_bytes_max",
    "peak_rss_kib",
    "wasm_gz_bytes",
];
const PIN_COLUMNS: [&str; 7] = [
    "commit",
    "lock_hash",
    "rustc",
    "features",
    "corpus_digest",
    "kernel",
    "cpu",
];
const TIDY_MEASURED: [&str; 3] = ["metric", "value", "note"];

fn text<'a>(entry: &'a Value, key: &str) -> Option<&'a str> {
    entry.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn kind_and_unit(metric: &str) -> (&'static str, &'static str) {
    let has = |parts: &[&str]| parts.iter().any(|p| metric.contains(p));
    if metric.contains("peak_rss") {
        return ("peak", if metric.ends_with("kib") { "kib" } else { "bytes" });
    }
    if metric.contains("bytes") {
        return ("bytes", "bytes");
    }
    if metric.ends_with("_spread") {
        return ("time", "ratio");
    }
    if has(&["_ns"]) {
        return ("time", "ns");
    }
    if has(&["_ms"]) {
        return ("time", "ms");
    }
    if has(&["mib_s", "mib_per_s"]) {
        return ("time", "mib_per_s");
    }
    if metric.contains("per_s") {
        return ("time", "per_s");
    }
    if metric.ends_with("_s") || has(&["_s_p9"]) {
        return ("time", "s");
    }
    if has(&["share", "fraction", "coverage", "ratio", "duplication", "variance"]) {
        return ("count", "ratio");
    }
    if has(&["error", "tolerance", "_px"]) {
        return ("count", "px");
    }
    if metric.contains("tracked_peak") || metric.contains("_peak") {
        return ("peak", "bytes");
    }
    if metric.ends_with("held") {
        return ("bytes", "bytes");
    }
    if metric.contains("secs") {
        return ("time", "s");
    }
    if metric.starts_with("ns_") {
        return ("time", "ns");
    }
    if metric.contains("pct") {
        return ("count", "percent");
    }
    ("count", "count")
}

fn plain_range(raw: &str) -> bool {
    let magnitude = raw.parse::<f64>().map(f64::abs).unwrap_or(0.0);
    magnitude == 0.0 || (1e-6..1e21).contains(&magnitude)
}

fn import_source(entry: &Value, csv: &str) -> Result<Value, String> {
    let id = text(entry, "id").ok_or("a source has no id")?;
    let host = text(entry, "host")
        .ok_or_else(|| format!("{id}: hostless, the table names no host, so it is not imported"))?;
    let platform = text(entry, "platform");
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next().ok_or_else(|| format!("{id}: empty file"))?.split(',').collect();
    let column = |name: &str| header.iter().position(|h| *h == name);
    let platform_column = column("platform").ok_or_else(|| format!("{id}: no platform column"))?;

    let wide = text(entry, "format") == Some("step");
    let mut rows = Vec::new();
    let mut not_taken = Vec::new();
    let mut out_of_range = Vec::new();
    let mut pins: Map<String, Value> = Map::new();
    let mut source_rows = 0usize;
    for (index, line) in lines.enumerate() {
        let fields: Vec<&str> = line.split(',').collect();
        if fields.len() != header.len() {
            return Err(format!(
                "{id}: line {} has {} fields, the header has {}",
                index + 2,
                fields.len(),
                header.len()
            ));
        }
        if platform.is_some_and(|p| fields[platform_column] != p) {
            continue;
        }
        source_rows += 1;
        for name in PIN_COLUMNS {
            let Some(at) = column(name) else { continue };
            match pins.get(name) {
                Some(seen) if seen != fields[at] => {
                    return Err(format!("{id}: {name} changes inside one file"));
                }
                Some(_) => {}
                None => {
                    pins.insert(name.to_string(), json!(fields[at]));
                }
            }
        }
        let field = |name: &str| column(name).map(|at| fields[at]).unwrap_or("");
        let note = field("note");
        let metrics: Vec<(&str, &str)> = if wide {
            STEP_METRICS.iter().map(|m| (*m, field(m))).collect()
        } else {
            vec![(field("metric"), field("value"))]
        };
        let mut cell = Map::new();
        for (at, name) in header.iter().enumerate() {
            let carried = PIN_COLUMNS.contains(name) || *name == "note";
            let measured = if wide {
                STEP_METRICS.contains(name)
            } else {
                TIDY_MEASURED.contains(name)
            };
            if !carried && !measured && !fields[at].is_empty() {
                cell.insert(name.to_string(), json!(fields[at]));
            }
        }
        let row_host = if wide {
            field("host").to_uppercase()
        } else {
            host.to_string()
        };
        if row_host != host {
            return Err(format!("{id}: a row names host {row_host}, the table names {host}"));
        }
        for (metric, raw) in metrics {
            if raw.is_empty() {
                not_taken.push(json!({"metric": metric, "cell": cell, "note": note}));
                continue;
            }
            if !plain_range(raw) {
                out_of_range.push(json!({"metric": metric, "cell": cell, "raw": raw}));
                continue;
            }
            let (kind, unit) = kind_and_unit(metric);
            rows.push(json!({
                "metric": metric,
                "kind": kind,
                "value": serde_json::from_str::<Value>(raw)
                    .ok()
                    .filter(Value::is_number)
                    .ok_or_else(|| format!("{id}: {metric}: {raw:?} is not a number"))?,
                "unit": unit,
                "host": host,
                "cell": cell,
            }));
        }
    }

    document(entry, source_rows, rows, not_taken, out_of_range, &pins)
}

fn document(
    entry: &Value,
    source_rows: usize,
    rows: Vec<Value>,
    not_taken: Vec<Value>,
    out_of_range: Vec<Value>,
    pins: &Map<String, Value>,
) -> Result<Value, String> {
    let id = text(entry, "id").ok_or("a source has no id")?;
    let host = text(entry, "host").ok_or_else(|| format!("{id}: hostless"))?;
    let pin = |name: &str| pins.get(name).and_then(Value::as_str).filter(|s| !s.is_empty());
    let source_commit = text(entry, "commit").ok_or_else(|| format!("{id}: no source commit"))?;
    let measured_commit = pin("commit");
    let commit = measured_commit.unwrap_or(source_commit);
    let spaced = |name: &str| pin(name).map(|v| v.replace('_', " "));
    let rustc = spaced("rustc")
        .or_else(|| text(entry, "rustc").map(str::to_string))
        .unwrap_or_else(|| "unrecorded".to_string());
    let cpu = spaced("cpu")
        .or_else(|| text(entry, "cpu").map(str::to_string))
        .unwrap_or_else(|| "unrecorded".to_string());
    let kernel = spaced("kernel").unwrap_or_else(|| "unrecorded".to_string());
    let suite = text(entry, "suite").ok_or_else(|| format!("{id}: no suite"))?;
    Ok(json!({
        "schema": "bench-run",
        "schemaVersion": 1,
        "family": "bench-run",
        "suite": suite,
        "role": text(entry, "role"),
        "startedAt": text(entry, "committedAt"),
        "finishedAt": null,
        "legacy": true,
        "disturbed": entry.get("disturbed"),
        "source": {
            "repo": text(entry, "repo"),
            "commit": source_commit,
            "path": text(entry, "path"),
            "rows": source_rows,
            "startedAtFrom": "the commit date of the source commit, not a measured start",
            "measuredCommit": measured_commit.is_some(),
            "cleanTree": text(entry, "cleanTree"),
            "hostFrom": text(entry, "hostFrom"),
            "why": entry.get("why"),
        },
        "provenance": {
            "hostName": host,
            "os": "linux",
            "arch": text(entry, "arch"),
            "cpuModel": cpu,
            "ncpu": null,
            "kernel": kernel,
            "containerLimits": null,
            "emulated": false,
            "commit": commit,
            "dirty": false,
            "allowDirty": false,
            "library": null,
            "pvec": {"commit": commit, "dirty": false},
            "node": {
                "rustc": rustc,
                "cargo": "unrecorded",
                "buildProfile": "release",
                "buildFlags": "",
                "rustflags": "",
                "debugAssertions": false,
                "features": pin("features").map(|f| vec![f]).unwrap_or_default(),
            },
            "lockfileHash": pin("lock_hash").unwrap_or("unrecorded"),
        },
        "load": null,
        "harness": {
            "name": "pvec-bench",
            "version": "unrecorded",
            "commit": commit,
            "driver": "unrecorded",
            "queueJob": null,
            "ticket": null,
        },
        "fixtures": [{
            "id": format!("{suite}/corpus"),
            "digest": pin("corpus_digest").unwrap_or("unrecorded"),
        }],
        "corpusLockDigest": null,
        "protocol": entry.get("protocol"),
        "rows": rows,
        "notTaken": not_taken,
        "outOfPlainRange": out_of_range,
    }))
}

fn flatten(prefix: &str, value: &Value, cell: &mut Map<String, Value>, measured: &mut Vec<(String, Value)>) {
    match value {
        Value::Object(fields) => {
            for (name, inner) in fields {
                let joined = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}_{name}")
                };
                flatten(&joined, inner, cell, measured);
            }
        }
        Value::Number(_) | Value::Null => measured.push((prefix.to_string(), value.clone())),
        Value::String(text) => {
            cell.insert(prefix.to_string(), json!(text));
        }
        other => {
            cell.insert(prefix.to_string(), json!(other.to_string()));
        }
    }
}

fn import_baseline(entry: &Value, source: &str) -> Result<Value, String> {
    let id = text(entry, "id").ok_or("a source has no id")?;
    let host = text(entry, "host")
        .ok_or_else(|| format!("{id}: hostless, the table names no host, so it is not imported"))?;
    let platform = text(entry, "platform").ok_or_else(|| format!("{id}: no platform"))?;
    let baseline: Value = serde_json::from_str(source).map_err(|e| format!("{id}: {e}"))?;
    let table = baseline["rows"].as_object().ok_or_else(|| format!("{id}: no rows object"))?;
    let mut rows = Vec::new();
    let mut not_taken = Vec::new();
    let mut out_of_range = Vec::new();
    let mut source_rows = 0usize;
    for (key, row) in table {
        if row["platform"] != platform {
            continue;
        }
        source_rows += 1;
        let key = key.strip_suffix(&format!("/{platform}")).unwrap_or(key);
        let mut cell = Map::new();
        cell.insert("key".to_string(), json!(key));
        let mut measured = Vec::new();
        for (name, value) in row.as_object().ok_or_else(|| format!("{id}: {key}: not an object"))? {
            if name == "platform" {
                continue;
            }
            if name == "scale" || name == "spill_budget" {
                let shown = if value.is_null() { "none".to_string() } else { value.to_string() };
                cell.insert(name.clone(), json!(shown));
                continue;
            }
            flatten(name, value, &mut cell, &mut measured);
        }
        for (metric, value) in measured {
            let Value::Number(number) = &value else {
                not_taken.push(json!({"metric": metric, "cell": cell, "note": "null in the source"}));
                continue;
            };
            if !plain_range(&number.to_string()) {
                out_of_range.push(json!({"metric": metric, "cell": cell, "raw": number.to_string()}));
                continue;
            }
            let (kind, unit) = kind_and_unit(&metric);
            rows.push(json!({
                "metric": metric,
                "kind": kind,
                "value": value,
                "unit": unit,
                "host": host,
                "cell": cell,
            }));
        }
    }
    if source_rows == 0 {
        return Err(format!("{id}: no row names the platform {platform}"));
    }
    let mut doc = document(entry, source_rows, rows, not_taken, out_of_range, &Map::new())?;
    let commit = doc["source"]["commit"].clone();
    doc["source"]["platform"] = json!(platform);
    doc["provenance"]["pvec"] = json!(null);
    doc["provenance"]["library"] = json!({"commit": commit, "dirty": false});
    Ok(doc)
}

fn import_all(manifest: &Path, root: &Path) -> Result<Vec<(String, Value)>, String> {
    let read = |path: &Path| {
        std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
    };
    let manifest: Value = serde_json::from_str(&read(manifest)?).map_err(|e| e.to_string())?;
    let sources = manifest["sources"].as_array().ok_or("the manifest has no sources")?;
    sources
        .iter()
        .map(|entry| {
            let repo = text(entry, "repo").ok_or("a source has no repo")?;
            let name = repo.rsplit('/').next().unwrap_or(repo);
            let path = text(entry, "path").ok_or("a source has no path")?;
            let csv = read(&root.join(name).join(path))?;
            let doc = if text(entry, "format") == Some("baseline-json") {
                import_baseline(entry, &csv)?
            } else {
                import_source(entry, &csv)?
            };
            Ok((format!("{}.json", text(entry, "id").unwrap_or("unknown")), doc))
        })
        .collect()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|at| args.get(at + 1))
            .map(PathBuf::from)
    };
    let (Some(manifest), Some(root), Some(out)) = (arg("--manifest"), arg("--root"), arg("--out"))
    else {
        eprintln!("legacy-import --manifest <sources.json> --root <dir> --out <dir>");
        return ExitCode::from(2);
    };
    let documents = match import_all(&manifest, &root) {
        Ok(documents) => documents,
        Err(message) => {
            eprintln!("legacy-import: refused: {message}");
            return ExitCode::from(1);
        }
    };
    if let Err(err) = std::fs::create_dir_all(&out) {
        eprintln!("legacy-import: {}: {err}", out.display());
        return ExitCode::from(2);
    }
    for (file, doc) in documents {
        let body = serde_json::to_string_pretty(&doc).expect("a json value serialises");
        if let Err(err) = std::fs::write(out.join(&file), format!("{body}\n")) {
            eprintln!("legacy-import: {file}: {err}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
