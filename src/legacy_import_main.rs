use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Map, Value, json};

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

fn slug(name: &str) -> String {
    let spaced = name.to_lowercase().replace("/s", " per s");
    spaced
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

fn split_row(line: &str) -> Vec<String> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    inner.split('|').map(|cell| cell.trim().to_string()).collect()
}

struct MdTable<'a> {
    line: usize,
    headings: Vec<String>,
    rows: Vec<&'a str>,
}

fn import_md_tables(entry: &Value, source: &str) -> Result<Vec<(String, Value)>, String> {
    let id = text(entry, "id").ok_or("a source has no id")?;
    let suite = text(entry, "suite").ok_or_else(|| format!("{id}: no suite"))?;
    let cell_columns: Vec<&str> = entry["cellColumns"]
        .as_array()
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let unit_of = |name: &str| -> Option<(String, String)> {
        let pair = entry["columnUnits"].get(name)?.as_array()?;
        Some((pair.first()?.as_str()?.to_string(), pair.get(1)?.as_str()?.to_string()))
    };

    let mut chain: Vec<(usize, String)> = Vec::new();
    let mut fenced = false;
    let mut tables: Vec<MdTable> = Vec::new();
    let mut open: Option<MdTable> = None;
    for (index, line) in source.lines().enumerate() {
        if line.starts_with("```") {
            fenced = !fenced;
        }
        if !fenced && line.starts_with('|') {
            open.get_or_insert_with(|| MdTable {
                line: index + 1,
                headings: chain.iter().map(|(_, t)| t.clone()).collect(),
                rows: Vec::new(),
            })
            .rows
            .push(line);
            continue;
        }
        tables.extend(open.take());
        let depth = line.bytes().take_while(|b| *b == b'#').count();
        if !fenced && depth > 0 && line.as_bytes().get(depth) == Some(&b' ') {
            while chain.last().is_some_and(|(d, _)| *d >= depth) {
                chain.pop();
            }
            chain.push((depth, line[depth + 1..].to_string()));
        }
    }
    tables.extend(open.take());

    let mut refused = Vec::new();
    let mut by_host: Vec<(&'static str, Vec<MdTable>)> = Vec::new();
    for table in tables {
        let MdTable { line, headings, rows } = &table;
        let line = *line;
        let data_rows = rows.len().saturating_sub(2);
        let named: Vec<&'static str> = headings
            .iter()
            .rev()
            .map(|heading| {
                let tokens = slug(heading);
                let tokens: Vec<&str> = tokens.split('_').collect();
                ["MERCURY", "MARS", "NAS"]
                    .into_iter()
                    .filter(|host| tokens.contains(&host.to_lowercase().as_str()))
                    .collect::<Vec<_>>()
            })
            .find(|hosts| !hosts.is_empty())
            .unwrap_or_default();
        let section = headings.last().cloned().unwrap_or_default();
        let source = json!({
            "repo": text(entry, "repo"),
            "commit": text(entry, "commit"),
            "committedAt": text(entry, "committedAt"),
            "path": text(entry, "path"),
            "line": line,
            "section": section,
            "rows": data_rows,
        });
        let verdict = &entry["tables"][line.to_string()];
        let (class, reason, evidence_line) = if let Some(class) = text(verdict, "class") {
            (
                class.to_string(),
                text(verdict, "reason").ok_or_else(|| format!("{id}: table {line} has a class and no reason"))?.to_string(),
                verdict["evidenceLine"].as_u64().ok_or_else(|| format!("{id}: table {line} has no evidenceLine"))?,
            )
        } else {
            match named.as_slice() {
                [host] => {
                    match by_host.iter_mut().find(|(seen, _)| seen == host) {
                        Some((_, group)) => group.push(table),
                        None => by_host.push((host, vec![table])),
                    }
                    continue;
                }
                [] => (
                    "no-host-in-heading".to_string(),
                    format!("the table at line {line}, under \"{section}\" and the headings above it, names no host, so it cannot say which machine each number came from; by the rule of #167 a table with no host is not imported"),
                    line as u64,
                ),
                _ => (
                    "no-host-in-heading".to_string(),
                    format!("the table at line {line}, under \"{section}\", names more than one host, so it cannot say which machine each number came from"),
                    line as u64,
                ),
            }
        };
        let hostless = !["transcript", "not-a-measurement", "refused-by-runner"].contains(&class.as_str());
        refused.push(json!({
            "source": source,
            "class": class,
            "reason": reason,
            "evidenceLine": evidence_line,
            "codes": if hostless { json!(["bench-run-field", "row-host"]) } else { json!([]) },
        }));
    }

    let mut documents = Vec::new();
    for (host, group) in by_host {
        let arch = match host {
            "MERCURY" => "aarch64",
            _ => "x86_64",
        };
        let mut scoped = entry.clone();
        scoped["host"] = json!(host);
        scoped["arch"] = json!(arch);
        let mut rows = Vec::new();
        let mut not_taken = Vec::new();
        let mut out_of_range = Vec::new();
        let mut source_rows = 0usize;
        for MdTable { line, headings, rows: table } in group {
            let header = split_row(table[0]);
            let section = headings.last().cloned().unwrap_or_default();
            for row_line in &table[2..] {
                let fields = split_row(row_line);
                if fields.len() != header.len() {
                    return Err(format!(
                        "{id}: table at line {line} has a row of {} fields, the header has {}",
                        fields.len(),
                        header.len()
                    ));
                }
                source_rows += 1;
                let mut cell = Map::new();
                cell.insert("section".to_string(), json!(section));
                cell.insert("tableLine".to_string(), json!(line));
                let mut note = "";
                for (name, field) in header.iter().zip(&fields) {
                    if cell_columns.contains(&name.as_str()) {
                        cell.insert(name.clone(), json!(field));
                    } else if name == "note" {
                        note = field;
                    }
                }
                for (name, raw) in header.iter().zip(&fields) {
                    if cell_columns.contains(&name.as_str()) || name == "note" {
                        continue;
                    }
                    let metric = slug(name);
                    let cleaned = raw.replace(',', "");
                    let cleaned = cleaned.trim_end_matches('%');
                    let number = serde_json::from_str::<Value>(cleaned).ok().filter(Value::is_number);
                    let Some(value) = number else {
                        let why = if note.is_empty() { raw.as_str() } else { note };
                        not_taken.push(json!({"metric": metric, "cell": cell, "note": why}));
                        continue;
                    };
                    if !plain_range(cleaned) {
                        out_of_range.push(json!({"metric": metric, "cell": cell, "raw": raw}));
                        continue;
                    }
                    let (kind, unit) = unit_of(&metric)
                        .unwrap_or_else(|| {
                            let (kind, unit) = kind_and_unit(&metric);
                            (kind.to_string(), unit.to_string())
                        });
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
        }
        scoped["id"] = json!(format!("{id}-{}", host.to_lowercase()));
        let mut doc = document(&scoped, source_rows, rows, not_taken, out_of_range, &Map::new())?;
        let commit = doc["source"]["commit"].clone();
        doc["provenance"]["pvec"] = json!(null);
        doc["provenance"]["library"] = json!({"commit": commit, "dirty": false});
        documents.push((format!("{id}-{}.json", host.to_lowercase()), doc));
    }
    documents.push((
        format!("{id}.refused.json"),
        json!({"schema": "refused", "schemaVersion": 1, "suite": suite, "refused": refused}),
    ));
    Ok(documents)
}

fn import_all(manifest: &Path, root: &Path) -> Result<Vec<(String, Value)>, String> {
    let read = |path: &Path| {
        std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
    };
    let manifest: Value = serde_json::from_str(&read(manifest)?).map_err(|e| e.to_string())?;
    let sources = manifest["sources"].as_array().ok_or("the manifest has no sources")?;
    let mut documents = Vec::new();
    for entry in sources {
        let imported: Result<Vec<(String, Value)>, String> = (|| {
            let repo = text(entry, "repo").ok_or("a source has no repo")?;
            let name = repo.rsplit('/').next().unwrap_or(repo);
            let path = text(entry, "path").ok_or("a source has no path")?;
            let csv = read(&root.join(name).join(path))?;
            let file = format!("{}.json", text(entry, "id").unwrap_or("unknown"));
            match text(entry, "format") {
                Some("baseline-json") => Ok(vec![(file, import_baseline(entry, &csv)?)]),
                Some("md-tables") => import_md_tables(entry, &csv),
                _ => Ok(vec![(file, import_source(entry, &csv)?)]),
            }
        })();
        documents.extend(imported?);
    }
    Ok(documents)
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
