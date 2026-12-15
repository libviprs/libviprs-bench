use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tools/report/fixtures/history");

fn refused_run_path() -> PathBuf {
    let dir = Path::new(FIXTURES).join("refused");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("refused fixture directory")
        .map(|entry| entry.expect("entry").path())
        .collect();
    files.sort();
    files.remove(0)
}

fn clean_run() -> Value {
    json!({
        "schema": "bench-run",
        "schemaVersion": 1,
        "family": "bench-run",
        "suite": "libviprs.pmtiles",
        "role": "candidate",
        "startedAt": "2026-12-14T10:00:00.000Z",
        "provenance": {
            "hostName": "NAS",
            "os": "linux",
            "arch": "x86_64",
            "cpuModel": "Celeron-N5105",
            "ncpu": 4,
            "kernel": "6.1.0",
            "containerLimits": {"cpus": 2, "memory": "3g"},
            "emulated": false,
            "commit": "c2c3255aa11bb22cc33dd44ee55ff6600112233",
            "dirty": false,
            "allowDirty": false,
            "library": {
                "commit": "0f1e2d3c4b5a69788796a5b4c3d2e1f0a9b8c7d6",
                "dirty": false
            },
            "node": {
                "rustc": "rustc 1.100.0",
                "cargo": "cargo 1.100.0",
                "buildProfile": "release",
                "buildFlags": "lto=thin",
                "rustflags": "",
                "debugAssertions": false,
                "features": []
            },
            "lockfileHash": "sha256:0000000000000000000000000000000000000000000000000000000000000000"
        },
        "load": {
            "before": {"cores": 4, "loadAvg1m": 0.4},
            "during": [{"cores": 4, "loadAvg1m": 0.6}, {"cores": 4, "loadAvg1m": 0.9}],
            "after": {"cores": 4, "loadAvg1m": 0.5}
        },
        "harness": {
            "name": "pmtiles-doc-cells",
            "version": "0.3.0",
            "commit": "c2c3255aa11bb22cc33dd44ee55ff6600112233",
            "driver": "tests/pmtiles_doc_cells.rs",
            "queueJob": null,
            "ticket": null
        },
        "fixtures": [
            {"id": "libviprs.pmtiles/doc-cells", "digest": "sha256:1111111111111111111111111111111111111111111111111111111111111111"}
        ],
        "protocol": {"warmups": 1, "runs": 5, "statistic": "median"},
        "rows": [
            {"metric": "peak_rss_bytes", "kind": "peak", "value": 52428800, "unit": "bytes", "host": "NAS"},
            {"metric": "tiles", "kind": "count", "value": 21851, "unit": "tiles", "host": "NAS"}
        ]
    })
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
    )
    .expect("json")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("i202-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

fn archive(document: &Path, root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_storage-aggregate"))
        .args([
            "--archive",
            document.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("storage-aggregate runs")
}

fn refused_file(root: &Path) -> PathBuf {
    root.join("pvec-progressive").join("refused.json")
}

fn expected_entry() -> Value {
    read_json(&Path::new(FIXTURES).join("archive/pvec-progressive/refused.json"))["refused"][0]
        .clone()
}

#[test]
fn issue_202_a_refused_run_is_written_to_the_suite_refused_json() {
    let root = scratch("write").join("archive");
    let out = archive(&refused_run_path(), &root);
    assert_eq!(out.status.code(), Some(1));
    let file = read_json(&refused_file(&root));
    assert_eq!(file["schema"], "refused");
    assert_eq!(file["schemaVersion"], 1);
    assert_eq!(file["suite"], "pvec.progressive");
    assert_eq!(file["refused"].as_array().expect("list").len(), 1);
}

#[test]
fn issue_202_the_entry_has_the_keys_and_values_the_page_reads() {
    let root = scratch("shape").join("archive");
    archive(&refused_run_path(), &root);
    let entry = read_json(&refused_file(&root))["refused"][0].clone();
    let expected = expected_entry();
    let keys = |v: &Value| {
        v.as_object()
            .expect("object")
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(&entry), keys(&expected));
    assert_eq!(entry["runId"], expected["runId"]);
    assert_eq!(entry["startedAt"], expected["startedAt"]);
    assert_eq!(entry["hostName"], expected["hostName"]);
    assert_eq!(entry["class"], "time-host");
    assert!(
        entry["codes"]
            .as_array()
            .expect("codes")
            .contains(&json!("time-host"))
    );
    assert!(!entry["reason"].as_str().expect("reason").is_empty());
}

#[test]
fn issue_202_a_refused_run_still_writes_no_run_file() {
    let root = scratch("nofile").join("archive");
    archive(&refused_run_path(), &root);
    let runs: Vec<_> = std::fs::read_dir(root.join("pvec-progressive"))
        .expect("suite directory")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .filter(|name| name != "refused.json")
        .collect();
    assert_eq!(runs, Vec::<String>::new());
}

#[test]
fn issue_202_refusing_the_same_run_twice_keeps_one_entry_and_the_same_bytes() {
    let root = scratch("twice").join("archive");
    archive(&refused_run_path(), &root);
    let first = std::fs::read(refused_file(&root)).expect("first");
    archive(&refused_run_path(), &root);
    let second = std::fs::read(refused_file(&root)).expect("second");
    assert_eq!(first, second);
}

#[test]
fn issue_202_entries_already_in_the_file_are_kept() {
    let root = scratch("keep").join("archive");
    let legacy = json!({
        "source": {"repo": "libviprs/pvec", "path": "docs/bench/progressive.csv", "committedAt": "2026-10-28T10:42:48Z"},
        "class": "duplicate",
        "reason": "byte-identical to another import",
        "codes": []
    });
    std::fs::create_dir_all(root.join("pvec-progressive")).expect("dir");
    std::fs::write(
        refused_file(&root),
        serde_json::to_string_pretty(&json!({
            "schema": "refused", "schemaVersion": 1, "suite": "pvec.progressive", "refused": [legacy]
        }))
        .expect("json"),
    )
    .expect("seed");
    archive(&refused_run_path(), &root);
    let list = read_json(&refused_file(&root))["refused"].clone();
    let list = list.as_array().expect("list");
    assert_eq!(list.len(), 2);
    assert!(list.contains(&legacy));
    assert!(list.iter().any(|e| e["runId"] == expected_entry()["runId"]));
}

#[test]
fn issue_202_an_admitted_run_writes_no_refused_json() {
    let dir = scratch("admitted");
    let root = dir.join("archive");
    let path = dir.join("admitted.json");
    std::fs::write(&path, serde_json::to_string(&clean_run()).expect("json")).expect("write");
    let out = archive(&path, &root);
    assert_eq!(out.status.code(), Some(0));
    assert!(!root.join("libviprs-pmtiles").join("refused.json").exists());
}

fn refused_document_with(edit: impl FnOnce(&mut Value)) -> Value {
    let mut doc = read_json(&refused_run_path());
    edit(&mut doc);
    doc
}

#[test]
fn issue_202_a_refused_non_bench_run_writes_no_refused_json() {
    let dir = scratch("nonbench");
    let root = dir.join("archive");
    let path = dir.join("storage.json");
    let doc = refused_document_with(|doc| {
        doc["family"] = json!("storage-bench");
        doc["provenance"]["library"] =
            json!({"commit": "0f1e2d3c4b5a69788796a5b4c3d2e1f0a9b8c7d6", "dirty": false});
        doc.as_object_mut().expect("object").remove("suite");
    });
    std::fs::write(&path, serde_json::to_string(&doc).expect("json")).expect("write");
    let out = archive(&path, &root);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!root.join("refused.json").exists());
    assert!(!root.join("unknown").exists());
}

#[test]
fn issue_202_the_refused_json_sits_in_the_same_directory_as_the_runs_for_a_padded_suite() {
    let dir = scratch("padded");
    let root = dir.join("archive");
    let path = dir.join("padded.json");
    let doc = refused_document_with(|doc| doc["suite"] = json!("  pvec.progressive  "));
    std::fs::write(&path, serde_json::to_string(&doc).expect("json")).expect("write");
    let out = archive(&path, &root);
    assert_eq!(out.status.code(), Some(1));
    assert!(refused_file(&root).exists());
}
