use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use libviprs_bench::storage::archive;
use serde_json::{Value, json};

fn legacy_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/legacy")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("g14-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

fn import(manifest: &Path, out: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_legacy-import"))
        .arg("--manifest")
        .arg(manifest)
        .arg("--root")
        .arg(legacy_root())
        .arg("--out")
        .arg(out)
        .output()
        .expect("legacy-import runs")
}

fn aggregate(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_storage-aggregate"))
        .args(args)
        .output()
        .expect("storage-aggregate runs")
}

fn documents(dir: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("output directory") {
        let path = entry.expect("entry").path();
        found.insert(
            path.file_name().expect("name").to_string_lossy().to_string(),
            std::fs::read_to_string(&path).expect("document text"),
        );
    }
    found
}

fn imported(name: &str) -> BTreeMap<String, Value> {
    let out = scratch(name);
    let run = import(&legacy_root().join("sources.json"), &out);
    assert!(
        run.status.success(),
        "legacy-import failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    documents(&out)
        .into_iter()
        .map(|(file, text)| (file, serde_json::from_str(&text).expect("document json")))
        .collect()
}

fn data_rows(doc: &Value) -> usize {
    let path = legacy_root().join("pvec").join(doc["source"]["path"].as_str().expect("path"));
    std::fs::read_to_string(path).expect("source file").lines().count() - 1
}

fn find<'a>(docs: &'a BTreeMap<String, Value>, path: &str) -> Vec<&'a Value> {
    docs.values()
        .filter(|doc| doc["source"]["path"] == path)
        .collect()
}

fn codes(doc: &Value) -> Vec<&'static str> {
    archive::admit(doc).iter().map(|r| r.code).collect()
}

fn tree_bytes(root: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("directory") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
            } else {
                found.insert(
                    path.strip_prefix(root).expect("inside").to_string_lossy().to_string(),
                    std::fs::read_to_string(&path).expect("file text"),
                );
            }
        }
    }
    found
}

#[test]
fn the_e14_aa_layout_and_geometry_rows_match_their_source_files() {
    let docs = imported("counts-e14");
    let layout = find(&docs, "docs/bench/e14/aa/linux-aarch64/layout.rows.csv");
    let geometry = find(&docs, "docs/bench/e14/aa/linux-aarch64/geometry.rows.csv");
    assert_eq!((layout.len(), geometry.len()), (1, 1));
    assert_eq!(data_rows(layout[0]), 1323, "1324 lines with the header");
    assert_eq!(data_rows(geometry[0]), 920, "921 lines with the header");
    for (doc, expected) in [(layout[0], 1323), (geometry[0], 920)] {
        assert_eq!(doc["source"]["rows"], expected);
        let taken = doc["rows"].as_array().expect("rows").len();
        let not_taken = doc["notTaken"].as_array().expect("notTaken").len();
        let apart = doc["outOfPlainRange"].as_array().expect("outOfPlainRange").len();
        assert_eq!(taken + not_taken + apart, expected);
        assert!(not_taken > 0, "a cell the source left empty is kept as not taken");
    }
}

#[test]
fn an_e14b_step_run_has_ninety_source_rows_and_every_metric_cell() {
    let docs = imported("counts-e14b");
    for path in [
        "docs/bench/e14b/aa/step/linux-aarch64/rows.csv",
        "docs/bench/e14b/aa/step/linux-aarch64/run2/rows.csv",
        "docs/bench/e14b/baseline/step/linux-aarch64/rows.csv",
    ] {
        let found = find(&docs, path);
        assert_eq!(found.len(), 1, "{path}");
        let doc = found[0];
        assert_eq!(data_rows(doc), 90, "{path}");
        assert_eq!(doc["source"]["rows"], 90, "{path}");
        let taken = doc["rows"].as_array().expect("rows").len();
        let not_taken = doc["notTaken"].as_array().expect("notTaken").len();
        let apart = doc["outOfPlainRange"].as_array().expect("outOfPlainRange").len();
        assert_eq!(taken + not_taken + apart, 90 * 8, "{path}");
    }
}

#[test]
fn every_document_names_its_file_its_commit_and_its_era() {
    let docs = imported("trace");
    assert_eq!(docs.len(), 38);
    for (file, doc) in &docs {
        assert_eq!(doc["legacy"], true, "{file}");
        let source = &doc["source"];
        let repo = source["repo"].as_str().expect("source repo");
        assert!(["libviprs/pvec", "libviprs/libviprs"].contains(&repo), "{file}");
        let commit = source["commit"].as_str().expect("source commit");
        assert!(commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()), "{file}");
        assert!(
            legacy_root()
                .join(repo.rsplit('/').next().expect("repo name"))
                .join(source["path"].as_str().expect("path"))
                .is_file()
        );
        for path in [
            "/provenance/hostName",
            "/provenance/arch",
            "/harness/version",
            "/fixtures/0/digest",
            "/protocol/statistic",
        ] {
            assert!(
                doc.pointer(path).and_then(Value::as_str).is_some_and(|s| !s.is_empty()),
                "{file} has no {path}"
            );
        }
        assert!(doc["rows"].as_array().expect("rows").iter().all(|row| {
            row["host"].as_str().is_some_and(|h| !h.is_empty())
        }));
    }
}

#[test]
fn no_imported_run_is_marked_quiet_or_carries_a_load_it_never_had() {
    let docs = imported("quiet");
    assert_eq!(docs.len(), 38);
    for (file, doc) in &docs {
        assert!(doc.get("quiet").is_none(), "{file}");
        assert!(doc["load"].is_null(), "{file}");
    }
}

#[test]
fn a_disturbed_run_is_archived_as_disturbed_and_is_never_a_baseline() {
    let docs = imported("disturbed");
    let first = find(&docs, "docs/bench/e14/baseline/linux-aarch64/layout.rows.csv");
    let rerun = find(&docs, "docs/bench/e14/baseline-rerun/linux-aarch64/layout.rows.csv");
    assert_eq!(first[0]["disturbed"], true);
    assert_ne!(first[0]["role"], "baseline");
    assert_eq!(rerun[0]["disturbed"], false);
    assert_eq!(rerun[0]["role"], "baseline");
    for doc in docs.values().filter(|d| d["disturbed"] == true) {
        assert!(!["baseline", "release"].contains(&doc["role"].as_str().expect("role")));
        assert!(doc["source"]["why"].as_str().is_some_and(|w| !w.is_empty()));
        assert_eq!(codes(doc), Vec::<&str>::new());
        let mut promoted = doc.clone();
        promoted["role"] = json!("baseline");
        assert_eq!(codes(&promoted), vec!["disturbed-baseline"]);
    }
}

#[test]
fn a_hostless_table_is_refused_and_a_hostless_row_is_not_admitted() {
    let manifest: Value = serde_json::from_str(
        &std::fs::read_to_string(legacy_root().join("sources.json")).expect("manifest"),
    )
    .expect("manifest json");
    let mut hostless = manifest.clone();
    let sources = hostless["sources"].as_array_mut().expect("sources");
    sources.truncate(1);
    sources[0].as_object_mut().expect("source").remove("host");
    let dir = scratch("hostless");
    let path = dir.join("sources.json");
    std::fs::write(&path, serde_json::to_string(&hostless).expect("json")).expect("write");
    let out = scratch("hostless-out");
    let run = import(&path, &out);
    assert_eq!(run.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&run.stderr).contains("hostless"));
    assert!(documents(&out).is_empty());

    let docs = imported("hostless-row");
    let mut doc = docs.values().next().expect("a document").clone();
    doc["rows"][0].as_object_mut().expect("row").remove("host");
    assert!(codes(&doc).contains(&"row-host"));
}

#[test]
fn the_p8_rows_are_split_by_arch_and_never_merged_across_it() {
    let docs = imported("p8");
    let layout = find(&docs, "docs/bench/p8/layout.csv");
    assert_eq!(layout.len(), 2);
    let mut total = 0;
    for doc in &layout {
        let arch = doc["provenance"]["arch"].as_str().expect("arch");
        let host = doc["provenance"]["hostName"].as_str().expect("host");
        assert_eq!((arch, host), match arch {
            "x86_64" => ("x86_64", "MARS"),
            _ => ("aarch64", "MERCURY"),
        });
        assert!(doc["rows"].as_array().expect("rows").iter().all(|r| r["host"] == host));
        assert_eq!(doc["legacy"], true);
        total += doc["source"]["rows"].as_u64().expect("rows");
    }
    assert_eq!(total as usize, data_rows(layout[0]));
    assert_ne!(layout[0]["provenance"]["arch"], layout[1]["provenance"]["arch"]);
}

#[test]
fn legacy_time_rows_off_mercury_are_admitted_only_as_legacy() {
    let docs = imported("legacy-time");
    let doc = docs
        .values()
        .find(|d| d["provenance"]["hostName"] == "MARS")
        .expect("a MARS document");
    assert!(doc["rows"].as_array().expect("rows").iter().any(|r| r["kind"] == "time"));
    assert_eq!(codes(doc), Vec::<&str>::new());
    let mut live = doc.clone();
    live["legacy"] = json!(false);
    assert!(codes(&live).contains(&"time-host"));
    assert!(codes(&live).contains(&"time-queue-job"));
}

#[test]
fn a_legacy_document_with_no_source_commit_is_refused() {
    let docs = imported("no-commit");
    let mut doc = docs.values().next().expect("a document").clone();
    doc["source"]["commit"] = json!(null);
    assert!(codes(&doc).contains(&"bench-run-field"));
}

#[test]
fn the_import_is_deterministic_and_archiving_it_twice_changes_no_byte() {
    let first = scratch("twice-a");
    let second = scratch("twice-b");
    let manifest = legacy_root().join("sources.json");
    assert!(import(&manifest, &first).status.success());
    assert!(import(&manifest, &second).status.success());
    let one = documents(&first);
    assert_eq!(one, documents(&second));
    assert_eq!(one.len(), 38);

    let root = scratch("twice-archive");
    for file in one.keys() {
        let door = aggregate(&[
            "--archive",
            first.join(file).to_str().expect("path"),
            "--root",
            root.to_str().expect("root"),
        ]);
        assert!(door.status.success(), "{file}: {}", String::from_utf8_lossy(&door.stderr));
    }
    let before = tree_bytes(&root);
    for file in one.keys() {
        let door = aggregate(&[
            "--archive",
            second.join(file).to_str().expect("path"),
            "--root",
            root.to_str().expect("root"),
        ]);
        assert!(door.status.success(), "{file}");
    }
    assert_eq!(before, tree_bytes(&root));
    let archived = before
        .keys()
        .filter(|k| k.contains('/') && !k.ends_with("/index.json"))
        .count();
    assert_eq!(archived, 38);
    assert!(before.contains_key("index.json"));
    assert!(before.keys().any(|k| k.starts_with("pvec-layout/")));
}

const BASELINE: &str = "tests/fixtures/pvec_bench_baseline.json";

fn baseline_rows(platform: &str) -> Vec<(String, Value)> {
    let text = std::fs::read_to_string(legacy_root().join("libviprs").join(BASELINE))
        .expect("baseline json");
    let baseline: Value = serde_json::from_str(&text).expect("baseline parses");
    baseline["rows"]
        .as_object()
        .expect("rows")
        .iter()
        .filter(|(_, row)| row["platform"] == platform)
        .map(|(key, row)| (key.clone(), row.clone()))
        .collect()
}

#[test]
fn the_libviprs_baseline_is_one_document_per_platform_and_never_merged_across_arch() {
    let docs = imported("baseline");
    let found = find(&docs, BASELINE);
    assert_eq!(found.len(), 3);
    for (platform, host, arch, expected) in [
        ("aarch64-linux-mercury", "MERCURY", "aarch64", 48),
        ("x86_64-linux-mars", "MARS", "x86_64", 51),
        ("x86_64-linux-nas", "NAS", "x86_64", 24),
    ] {
        let doc = found
            .iter()
            .find(|d| d["source"]["platform"] == platform)
            .unwrap_or_else(|| panic!("no document for {platform}"));
        assert_eq!(baseline_rows(platform).len(), expected);
        assert_eq!(doc["source"]["rows"], expected, "{platform}");
        assert_eq!(doc["source"]["repo"], "libviprs/libviprs");
        assert_eq!(doc["provenance"]["hostName"], host);
        assert_eq!(doc["provenance"]["arch"], arch);
        assert_eq!(doc["legacy"], true);
        assert_eq!(doc["disturbed"], false);
        assert_eq!(doc["role"], "history");
        assert_eq!(codes(doc), Vec::<&str>::new(), "{platform}");
        let keys: std::collections::BTreeSet<&str> = doc["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|r| r["cell"]["key"].as_str().expect("row key"))
            .collect();
        assert_eq!(keys.len(), expected, "every source row yields a metric: {platform}");
        assert!(doc["rows"].as_array().expect("rows").iter().all(|r| r["host"] == host));
    }
}

#[test]
fn a_baseline_row_keeps_its_numbers_its_kinds_and_its_blanks() {
    let docs = imported("baseline-values");
    let found = find(&docs, BASELINE);
    let mercury = found
        .iter()
        .find(|d| d["source"]["platform"] == "aarch64-linux-mercury")
        .expect("mercury document");
    let key = "bounded_memory/direct/block_heavy/x1.0";
    let metric = |name: &str| {
        mercury["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .find(|r| r["metric"] == name && r["cell"]["key"] == key)
            .unwrap_or_else(|| panic!("no {name} for {key}"))
    };
    assert_eq!(metric("peak_rss_bytes")["value"], 63107072);
    assert_eq!(metric("peak_rss_bytes")["kind"], "peak");
    assert_eq!(metric("tracked_peak")["kind"], "peak");
    assert_eq!(metric("artifact_bytes")["kind"], "bytes");
    let wall = metric("wall_secs_median");
    assert_eq!((wall["kind"].as_str(), wall["unit"].as_str()), (Some("time"), Some("s")));
    assert_eq!(wall["value"], 0.194903428);
    assert_eq!(metric("wall_secs_max")["value"], 0.195496465);
    assert_eq!(metric("entities")["kind"], "count");
    assert_eq!(wall["cell"]["strategy"], "direct");
    assert_eq!(wall["cell"]["scale"], "1.0");

    let blanks: usize = found
        .iter()
        .map(|d| d["notTaken"].as_array().expect("notTaken").len())
        .sum();
    assert!(blanks > 0, "a null in the source is kept as not taken");
}

#[test]
fn the_progressive_csvs_name_no_host_so_they_are_refused_with_what_admit_returns() {
    let docs = imported("progressive");
    let hostless_sources = [
        "docs/bench/progressive.csv",
        "docs/bench/p8/progressive.csv",
        "docs/bench/e14/aa/linux-aarch64/progressive.rows.csv",
        "docs/bench/e14/aa/linux-aarch64/run2/progressive.rows.csv",
        "docs/bench/e14/baseline/linux-aarch64/progressive.rows.csv",
    ];
    for path in hostless_sources {
        assert!(find(&docs, path).is_empty(), "{path} is not imported");
    }
    let mut hostless = docs.values().next().expect("a document").clone();
    hostless["provenance"]["hostName"] = json!(null);
    for row in hostless["rows"].as_array_mut().expect("rows") {
        row.as_object_mut().expect("row").remove("host");
    }
    let mut expected: Vec<&str> = codes(&hostless);
    expected.sort_unstable();
    expected.dedup();
    assert_eq!(expected, vec!["bench-run-field", "row-host"]);

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("archive/pvec-progressive/refused.json");
    let refused: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("refused.json")).expect("json");
    assert_eq!(refused["suite"], "pvec.progressive");
    let entries = refused["refused"].as_array().expect("refused");
    assert_eq!(entries.len(), hostless_sources.len());
    for entry in entries {
        let source = &entry["source"];
        let path = source["path"].as_str().expect("path");
        assert!(hostless_sources.contains(&path));
        assert_eq!(source["repo"], "libviprs/pvec");
        let commit = source["commit"].as_str().expect("commit");
        assert!(commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()));
        let lines = std::fs::read_to_string(legacy_root().join("pvec").join(path))
            .expect("source file")
            .lines()
            .count();
        assert_eq!(source["rows"], lines - 1);
        assert!(entry["reason"].as_str().is_some_and(|r| r.contains("host")));
        let listed: Vec<&str> = entry["codes"]
            .as_array()
            .expect("codes")
            .iter()
            .map(|c| c.as_str().expect("code"))
            .collect();
        assert_eq!(listed, expected, "{path}");
    }
    assert!(!path.with_file_name("index.json").exists(), "nothing was admitted for it");
}

fn md_manifest() -> PathBuf {
    legacy_root().join("sources-md.json")
}

fn md_import(name: &str) -> (PathBuf, BTreeMap<String, Value>) {
    let out = scratch(name);
    let run = import(&md_manifest(), &out);
    assert!(
        run.status.success(),
        "legacy-import failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let docs = documents(&out)
        .into_iter()
        .map(|(file, text)| (file, serde_json::from_str(&text).expect("document json")))
        .collect();
    (out, docs)
}

fn md_run<'a>(docs: &'a BTreeMap<String, Value>, id: &str) -> &'a Value {
    docs.get(&format!("{id}.json")).unwrap_or_else(|| panic!("no document {id}"))
}

fn md_refused<'a>(docs: &'a BTreeMap<String, Value>, id: &str) -> &'a Value {
    docs.get(&format!("{id}.refused.json")).unwrap_or_else(|| panic!("no refused list {id}"))
}

fn counted(doc: &Value) -> usize {
    ["rows", "notTaken", "outOfPlainRange"]
        .iter()
        .map(|key| doc[key].as_array().expect("array").len())
        .sum()
}

#[test]
fn the_pvec_table_with_a_host_in_its_heading_is_one_mercury_document() {
    let (_, docs) = md_import("md-pvec");
    let doc = md_run(&docs, "libviprs-pvec-benchmarks-md-mercury");
    assert_eq!(doc["provenance"]["hostName"], "MERCURY");
    assert_eq!(doc["provenance"]["arch"], "aarch64");
    assert_eq!(doc["legacy"], true);
    assert_eq!(doc["source"]["path"], "docs/pvec-benchmarks.md");
    assert_eq!(doc["source"]["commit"], "69949e6d3d61d8ed7f4617e9d3ca9d6d1c794a7e");
    assert_eq!(doc["source"]["rows"], 42);
    assert_eq!(counted(doc), 190);
    assert_eq!(codes(doc), Vec::<&str>::new());
    assert!(doc["rows"].as_array().expect("rows").iter().all(|r| r["host"] == "MERCURY"));
    let lines: std::collections::BTreeSet<u64> = doc["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|r| r["cell"]["tableLine"].as_u64().expect("tableLine"))
        .collect();
    assert_eq!(lines.into_iter().collect::<Vec<_>>(), vec![349, 360, 385, 399, 416]);
    assert!(
        !docs.keys().any(|f| f.contains("-mars") || f.contains("-nas")),
        "the x86_64 tables name MARS only in prose, never in a heading"
    );
}

#[test]
fn a_table_row_keeps_its_number_its_kind_and_its_blank() {
    let (_, docs) = md_import("md-values");
    let doc = md_run(&docs, "libviprs-pvec-benchmarks-md-mercury");
    let rows = doc["rows"].as_array().expect("rows");
    let find = |metric: &str, cell: &str| {
        rows.iter()
            .find(|r| r["metric"] == metric && r["cell"]["cell"] == cell && r["cell"]["tableLine"] == 349)
            .unwrap_or_else(|| panic!("no {metric} for {cell}"))
    };
    let speed = find("entities_per_s_median", "large_industrial");
    assert_eq!(speed["value"], 754139);
    assert_eq!((speed["kind"].as_str(), speed["unit"].as_str()), (Some("time"), Some("per_s")));
    let rss = find("peak_rss", "simple");
    assert_eq!(rss["value"], 12632064);
    assert_eq!(rss["kind"], "peak");
    let share = rows
        .iter()
        .find(|r| r["metric"] == "tier_0_share_of_bytes" && r["cell"]["cell"] == "block_heavy")
        .expect("share row");
    assert_eq!((share["value"].as_f64(), share["unit"].as_str()), (Some(44.8), Some("percent")));
    let negative = rows
        .iter()
        .find(|r| r["metric"] == "unattributed" && r["cell"]["mix"] == "50%" && r["cell"]["cell"] == "block_heavy")
        .expect("unattributed row");
    assert_eq!(negative["value"].as_f64(), Some(-0.106));
    let pass = rows
        .iter()
        .find(|r| r["metric"] == "visibility" && r["cell"]["cell"] == "large_industrial" && r["cell"]["mix"] == "0%")
        .expect("visibility row");
    assert_eq!((pass["kind"].as_str(), pass["unit"].as_str()), (Some("time"), Some("ns")));
}

#[test]
fn the_pmtiles_sink_table_is_one_mercury_document_and_keeps_not_reported_as_not_taken() {
    let (_, docs) = md_import("md-pmtiles");
    let doc = md_run(&docs, "libviprs-pmtiles-benchmarks-md-mercury");
    assert_eq!(doc["provenance"]["hostName"], "MERCURY");
    assert_eq!(doc["source"]["path"], "docs/pmtiles-benchmarks.md");
    assert_eq!(doc["source"]["rows"], 4);
    assert_eq!(counted(doc), 20);
    let missing: Vec<&str> = doc["notTaken"]
        .as_array()
        .expect("notTaken")
        .iter()
        .map(|n| n["cell"]["backend"].as_str().expect("backend"))
        .collect();
    assert_eq!(missing, vec!["gdal-cog", "libvips-zip"]);
    assert_eq!(codes(doc), Vec::<&str>::new());
    assert!(!docs.keys().any(|f| f.contains("-mars") || f.contains("-nas")));
}

#[test]
fn every_table_with_no_host_in_its_section_is_refused_with_what_admit_returns() {
    let (_, docs) = md_import("md-refused");
    let mut hostless = md_run(&docs, "libviprs-pvec-benchmarks-md-mercury").clone();
    hostless["provenance"]["hostName"] = json!(null);
    for row in hostless["rows"].as_array_mut().expect("rows") {
        row.as_object_mut().expect("row").remove("host");
    }
    let mut expected: Vec<&str> = codes(&hostless);
    expected.sort_unstable();
    expected.dedup();
    assert_eq!(expected, vec!["bench-run-field", "row-host"]);

    for (id, total, hosted) in [
        ("libviprs-pvec-benchmarks-md", 20, 5),
        ("libviprs-pmtiles-benchmarks-md", 19, 1),
    ] {
        let refused = md_refused(&docs, id);
        let entries = refused["refused"].as_array().expect("refused");
        assert_eq!(entries.len(), total - hosted, "{id}");
        for entry in entries {
            assert_eq!(entry["source"]["repo"], "libviprs/libviprs");
            assert_eq!(entry["source"]["commit"], "69949e6d3d61d8ed7f4617e9d3ca9d6d1c794a7e");
            assert!(entry["source"]["line"].as_u64().is_some());
            assert!(entry["source"]["rows"].as_u64().is_some());
            assert!(entry["reason"].as_str().is_some_and(|r| r.contains("host")));
            let listed: Vec<&str> = entry["codes"]
                .as_array()
                .expect("codes")
                .iter()
                .map(|c| c.as_str().expect("code"))
                .collect();
            assert_eq!(listed, expected, "{id}");
        }
    }
    let lines: Vec<u64> = md_refused(&docs, "libviprs-pvec-benchmarks-md")["refused"]
        .as_array()
        .expect("refused")
        .iter()
        .map(|e| e["source"]["line"].as_u64().expect("line"))
        .collect();
    for hosted in [349, 360, 385, 399, 416] {
        assert!(!lines.contains(&hosted), "line {hosted} names a host");
    }
    assert!(lines.contains(&45), "the N8.2 table sits under no host");
}

#[test]
fn the_committed_refused_lists_are_what_the_importer_writes() {
    let (_, docs) = md_import("md-committed");
    for (id, dir) in [
        ("libviprs-pvec-benchmarks-md", "libviprs-pvec-benchmarks"),
        ("libviprs-pmtiles-benchmarks-md", "libviprs-pmtiles-benchmarks"),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("archive").join(dir).join("refused.json");
        let committed: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("refused.json")).expect("json");
        assert_eq!(&committed, md_refused(&docs, id), "{dir}");
        assert!(!path.with_file_name("index.json").exists(), "{dir}: nothing refused was admitted");
    }
}

#[test]
fn the_table_import_is_deterministic_and_archives_through_storage_aggregate() {
    let (first, one) = md_import("md-twice-a");
    let (_, two) = md_import("md-twice-b");
    assert_eq!(one, two);
    let root = scratch("md-archive");
    let runs: Vec<&String> = one.keys().filter(|f| !f.ends_with(".refused.json")).collect();
    assert_eq!(runs.len(), 2);
    for file in &runs {
        let door = aggregate(&[
            "--archive",
            first.join(file).to_str().expect("path"),
            "--root",
            root.to_str().expect("root"),
        ]);
        assert!(door.status.success(), "{file}: {}", String::from_utf8_lossy(&door.stderr));
    }
    let before = tree_bytes(&root);
    for file in &runs {
        let door = aggregate(&[
            "--archive",
            first.join(file).to_str().expect("path"),
            "--root",
            root.to_str().expect("root"),
        ]);
        assert!(door.status.success(), "{file}");
    }
    assert_eq!(before, tree_bytes(&root));
    assert!(before.keys().any(|k| k.starts_with("libviprs-pvec-benchmarks/") && !k.ends_with("index.json")));
    assert!(before.keys().any(|k| k.starts_with("libviprs-pmtiles-benchmarks/") && !k.ends_with("index.json")));
}
