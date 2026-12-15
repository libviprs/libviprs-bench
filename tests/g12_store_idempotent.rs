use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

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

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("g12-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

fn write_doc(dir: &Path, name: &str, doc: &Value) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_string(doc).expect("json")).expect("write document");
    path
}

fn aggregate(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_storage-aggregate"))
        .args(args)
        .output()
        .expect("storage-aggregate runs")
}

fn archive_into(archive_root: &Path, dir: &Path, name: &str, doc: &Value) -> Output {
    let path = write_doc(dir, name, doc);
    aggregate(&[
        "--archive",
        path.to_str().unwrap(),
        "--root",
        archive_root.to_str().unwrap(),
    ])
}

fn later_run() -> Value {
    let mut doc = clean_run();
    doc["startedAt"] = json!("2026-12-14T11:00:00.000Z");
    doc
}

fn other_suite_run() -> Value {
    let mut doc = clean_run();
    doc["suite"] = json!("pvec.layout");
    doc["provenance"]["pvec"] =
        json!({"commit": "4601a4e9fee8e6bb298fdee3dc56ce9e376bd1ee", "dirty": false});
    doc["startedAt"] = json!("2026-12-14T09:00:00.000Z");
    doc
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn archiving_the_same_run_twice_files_it_once_and_changes_no_index_byte() {
    let dir = scratch("twice");
    let root = dir.join("archive");
    assert_eq!(
        archive_into(&root, &dir, "a.json", &clean_run())
            .status
            .code(),
        Some(0)
    );
    let suite_index = read(&root.join("libviprs-pmtiles").join("index.json"));
    let top_index = read(&root.join("index.json"));
    let again = archive_into(&root, &dir, "a.json", &clean_run());
    assert_eq!(again.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&again.stdout).contains("already archived"));
    assert_eq!(
        read(&root.join("libviprs-pmtiles").join("index.json")),
        suite_index
    );
    assert_eq!(read(&root.join("index.json")), top_index);
}

#[test]
fn archiving_in_two_orders_gives_the_same_index_bytes() {
    let dir = scratch("orders");
    let forward = dir.join("forward");
    let backward = dir.join("backward");
    let runs = [clean_run(), later_run(), other_suite_run()];
    for (i, doc) in runs.iter().enumerate() {
        assert_eq!(
            archive_into(&forward, &dir, &format!("f{i}.json"), doc)
                .status
                .code(),
            Some(0)
        );
    }
    for (i, doc) in runs.iter().enumerate().rev() {
        assert_eq!(
            archive_into(&backward, &dir, &format!("b{i}.json"), doc)
                .status
                .code(),
            Some(0)
        );
    }
    for index in [
        "index.json",
        "libviprs-pmtiles/index.json",
        "pvec-layout/index.json",
    ] {
        assert_eq!(
            read(&forward.join(index)),
            read(&backward.join(index)),
            "{index}"
        );
    }
    let top: Value = serde_json::from_str(&read(&forward.join("index.json"))).expect("json");
    let names: Vec<&str> = top
        .as_array()
        .expect("array")
        .iter()
        .map(|r| r["suite"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["libviprs-pmtiles", "pvec-layout"]);
    for entry in top.as_array().expect("array") {
        assert_eq!(entry.as_object().expect("object").len(), 1, "{entry}");
    }
}
