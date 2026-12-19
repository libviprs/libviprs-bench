use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use libviprs_bench::storage::archive;
use libviprs_bench::storage::document::BenchRun;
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

fn time_row(host: &str) -> Value {
    json!({"metric": "pass_s_p95", "kind": "time", "value": 1.25, "unit": "s", "host": host})
}

fn mercury_time_run() -> Value {
    let mut doc = clean_run();
    doc["provenance"]["hostName"] = json!("MERCURY");
    doc["provenance"]["arch"] = json!("aarch64");
    doc["harness"]["queueJob"] = json!("libviprs-g12-pmtiles");
    doc["rows"] = json!([time_row("MERCURY")]);
    doc
}

fn codes(doc: &Value) -> Vec<&'static str> {
    archive::admit(doc).iter().map(|r| r.code).collect()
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

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

#[test]
fn a_complete_peak_and_count_run_from_any_host_is_admitted() {
    let doc = clean_run();
    assert_eq!(codes(&doc), Vec::<&str>::new());
    let typed: BenchRun = serde_json::from_value(doc.clone()).expect("the document is a BenchRun");
    assert_eq!(
        codes(&serde_json::to_value(&typed).expect("serialises")),
        Vec::<&str>::new()
    );
    for row in doc["rows"].as_array().expect("rows") {
        assert_eq!(row["host"], "NAS");
    }
}

#[test]
fn a_row_without_its_host_is_refused() {
    let mut doc = clean_run();
    doc["rows"][0].as_object_mut().expect("row").remove("host");
    assert_eq!(codes(&doc), vec!["row-host"]);
}

#[test]
fn a_missing_fixture_digest_is_refused_with_the_field_named() {
    let mut doc = clean_run();
    doc["fixtures"][0]
        .as_object_mut()
        .expect("fixture")
        .remove("digest");
    let refusals = archive::admit(&doc);
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].code, "bench-run-field");
    assert!(refusals[0].detail.contains("fixtures[0].digest"));
}

#[test]
fn a_missing_harness_version_is_refused_with_the_field_named() {
    let mut doc = clean_run();
    doc["harness"]
        .as_object_mut()
        .expect("harness")
        .remove("version");
    let refusals = archive::admit(&doc);
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].code, "bench-run-field");
    assert!(refusals[0].detail.contains("harness.version"));
}

#[test]
fn a_time_row_from_a_host_that_is_not_mercury_is_refused() {
    let mut doc = mercury_time_run();
    doc["rows"] = json!([time_row("NAS")]);
    assert_eq!(codes(&doc), vec!["time-host"]);
}

#[test]
fn a_time_row_with_no_queue_job_is_refused() {
    let mut doc = mercury_time_run();
    doc["harness"]["queueJob"] = Value::Null;
    assert_eq!(codes(&doc), vec!["time-queue-job"]);
}

#[test]
fn a_time_row_from_a_pass_with_a_load_sample_above_two_is_refused_and_not_archived() {
    let mut doc = mercury_time_run();
    doc["load"]["during"][1]["loadAvg1m"] = json!(2.4);
    assert_eq!(codes(&doc), vec!["time-load"]);
    let dir = scratch("hot");
    let out = aggregate(&[
        "--archive",
        write_doc(&dir, "run.json", &doc).to_str().unwrap(),
        "--root",
        dir.join("archive").to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    let suite = dir.join("archive").join("libviprs-pmtiles");
    let filed: Vec<String> = std::fs::read_dir(&suite)
        .expect("the refusal is recorded in the suite directory")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(filed, vec!["refused.json".to_string()]);
    let recorded: Value = serde_json::from_str(
        &std::fs::read_to_string(suite.join("refused.json")).expect("refused.json"),
    )
    .expect("json");
    let refused = recorded["refused"].as_array().expect("refused list");
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0]["runId"], archive::run_id(&doc).expect("run id").as_str());
    assert_eq!(refused[0]["class"], "time-load");
    assert_eq!(refused[0]["codes"], json!(["time-load"]));
}

#[test]
fn a_mercury_time_run_at_or_under_load_two_is_admitted() {
    let mut doc = mercury_time_run();
    doc["load"]["during"][1]["loadAvg1m"] = json!(2.0);
    assert_eq!(codes(&doc), Vec::<&str>::new());
}

#[test]
fn a_null_commit_gets_the_refusal_a_storage_document_gets() {
    let mut doc = clean_run();
    doc["provenance"]["library"]["commit"] = Value::Null;
    assert_eq!(codes(&doc), vec!["commit"]);
}

#[test]
fn an_emulated_run_gets_the_refusal_a_storage_document_gets() {
    let mut doc = clean_run();
    doc["provenance"]["emulated"] = json!(true);
    assert_eq!(codes(&doc), vec!["emulated"]);
}

#[test]
fn check_archive_verify_list_round_trip_and_the_old_archive_still_verifies() {
    let dir = scratch("round");
    let archive_root = dir.join("archive");
    let path = write_doc(&dir, "run.json", &clean_run());
    let path = path.to_str().unwrap();
    let root = archive_root.to_str().unwrap();

    assert_eq!(aggregate(&["--check", path]).status.code(), Some(0));
    assert_eq!(
        aggregate(&["--archive", path, "--root", root])
            .status
            .code(),
        Some(0)
    );

    let suite_dir = archive_root.join("libviprs-pmtiles");
    let filed: Vec<_> = std::fs::read_dir(&suite_dir)
        .expect("suite directory")
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n != "index.json")
        .collect();
    assert_eq!(filed.len(), 1);
    let filed_path = suite_dir.join(&filed[0]);
    assert_eq!(
        aggregate(&["--verify", filed_path.to_str().unwrap()])
            .status
            .code(),
        Some(0)
    );

    let suites = aggregate(&["--list", "--root", root]);
    assert_eq!(suites.status.code(), Some(0));
    assert!(stdout(&suites).contains("libviprs-pmtiles"));
    let runs = aggregate(&["--list", "libviprs-pmtiles", "--root", root]);
    assert_eq!(runs.status.code(), Some(0));
    assert!(stdout(&runs).contains(filed[0].trim_end_matches(".json")));

    let repo_archive = Path::new(env!("CARGO_MANIFEST_DIR")).join("archive");
    for family in ["storage", "engines"] {
        for entry in std::fs::read_dir(repo_archive.join(family)).expect("old archive") {
            let file = entry.unwrap().path();
            let name = file.file_name().unwrap().to_string_lossy().to_string();
            if name == "index.json" || !name.ends_with(".json") {
                continue;
            }
            let out = aggregate(&["--verify", file.to_str().unwrap()]);
            assert_eq!(out.status.code(), Some(0), "{name} no longer verifies");
        }
    }
}

#[test]
fn a_time_run_with_no_load_sample_during_the_pass_is_refused() {
    let mut doc = mercury_time_run();
    doc["load"]["during"] = json!([]);
    assert_eq!(codes(&doc), vec!["time-load"]);
}

#[test]
fn a_dirty_tree_without_the_flag_gets_the_refusal_a_storage_document_gets() {
    let mut doc = clean_run();
    doc["provenance"]["library"]["dirty"] = json!(true);
    doc["provenance"]["allowDirty"] = json!(false);
    assert_eq!(codes(&doc), vec!["dirty-not-allowed"]);
}

#[test]
fn a_pvec_suite_without_the_pvec_commit_is_refused() {
    let mut doc = clean_run();
    doc["suite"] = json!("pvec.layout");
    assert_eq!(codes(&doc), vec!["commit", "dirty"]);
}

#[test]
fn a_run_with_no_provenance_gets_the_commit_and_dirty_refusals_a_storage_document_gets() {
    let mut doc = clean_run();
    doc["provenance"] = Value::Null;
    let got = codes(&doc);
    assert!(got.contains(&"commit"), "{got:?}");
    assert!(got.contains(&"dirty"), "{got:?}");
}

#[test]
fn a_pvec_suite_that_built_only_pvec_is_admitted_on_the_pvec_commit() {
    let mut doc = clean_run();
    doc["suite"] = json!("pvec.layout");
    doc["provenance"]
        .as_object_mut()
        .expect("provenance")
        .remove("library");
    doc["provenance"]["pvec"] =
        json!({"commit": "4601a4e9fee8e6bb298fdee3dc56ce9e376bd1ee", "dirty": false});
    assert_eq!(codes(&doc), Vec::<&str>::new());
}

#[test]
fn a_dirty_pvec_tree_gets_the_same_refusal_as_a_dirty_library_tree() {
    let mut doc = clean_run();
    doc["suite"] = json!("pvec.layout");
    doc["provenance"]
        .as_object_mut()
        .expect("provenance")
        .remove("library");
    doc["provenance"]["pvec"] =
        json!({"commit": "4601a4e9fee8e6bb298fdee3dc56ce9e376bd1ee", "dirty": true});
    assert_eq!(codes(&doc), vec!["dirty-not-allowed"]);
}

#[test]
fn a_pvec_run_id_carries_the_pvec_commit_and_a_library_run_id_the_library_commit() {
    let mut pvec = clean_run();
    pvec["suite"] = json!("pvec.layout");
    pvec["provenance"]["pvec"] =
        json!({"commit": "4601a4e9fee8e6bb298fdee3dc56ce9e376bd1ee", "dirty": false});
    let pvec_id = archive::run_id(&pvec).expect("run id");
    assert!(pvec_id.contains("4601a4e9fee8e6bb298fdee3dc56ce9e376bd1ee"));
    assert!(!pvec_id.contains("0f1e2d3c4b5a69788796a5b4c3d2e1f0a9b8c7d6"));
    let library_id = archive::run_id(&clean_run()).expect("run id");
    assert!(library_id.contains("0f1e2d3c4b5a69788796a5b4c3d2e1f0a9b8c7d6"));
}

#[test]
fn an_absent_pvec_tree_serialises_as_null_so_it_hashes_unlike_a_missing_key() {
    let typed: BenchRun = serde_json::from_value(clean_run()).expect("a BenchRun");
    let out = serde_json::to_value(&typed).expect("serialises");
    assert_eq!(out["provenance"]["pvec"], Value::Null);
    assert!(out["provenance"].as_object().unwrap().contains_key("pvec"));
}

#[test]
fn the_optional_row_load_and_run_fields_survive_a_typed_round_trip() {
    let mut doc = clean_run();
    doc["finishedAt"] = json!("2026-12-14T10:30:00.000Z");
    doc["corpusLockDigest"] =
        json!("sha256:2222222222222222222222222222222222222222222222222222222222222222");
    doc["load"]["before"]["at"] = json!("2026-12-14T09:59:50.000Z");
    doc["load"]["during"][0]["at"] = json!("2026-12-14T10:00:10.000Z");
    doc["load"]["after"]["at"] = json!("2026-12-14T10:30:00.000Z");
    doc["rows"][0]["min"] = json!(50000000.0);
    doc["rows"][0]["max"] = json!(54000000.0);
    doc["rows"][0]["samples"] = json!([50000000.0, 52428800.0, 54000000.0]);
    doc["rows"][0]["unstable"] = json!(false);
    doc["rows"][0]["cell"] = json!({"drawing": "A1", "kernel": "lanczos3"});
    let typed: BenchRun = serde_json::from_value(doc.clone()).expect("a BenchRun");
    let out = serde_json::to_value(&typed).expect("serialises");
    for path in [
        "/finishedAt",
        "/corpusLockDigest",
        "/load/before/at",
        "/load/during/0/at",
        "/load/after/at",
        "/load/during/0/loadAvg1m",
        "/rows/0/min",
        "/rows/0/max",
        "/rows/0/samples",
        "/rows/0/unstable",
        "/rows/0/cell",
    ] {
        assert_eq!(out.pointer(path), doc.pointer(path), "{path}");
    }
    assert_eq!(codes(&out), Vec::<&str>::new());
}
