use std::path::{Path, PathBuf};

use std::process::{Command, Output};

use libviprs_bench::storage::archive::{self, ArchiveError};
use libviprs_bench::storage::integrity;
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

fn timed_run(host: &str, arch: &str, started_at: &str) -> Value {
    let mut doc = clean_run();
    doc["startedAt"] = json!(started_at);
    doc["provenance"]["hostName"] = json!(host);
    doc["provenance"]["arch"] = json!(arch);
    doc["harness"]["queueJob"] = json!("libviprs-222-time-hosts");
    doc["rows"] = json!([
        {"metric": "pass_s_p95", "kind": "time", "value": 1.25, "unit": "s", "host": host}
    ]);
    doc
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("issue-222-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

fn list_hosts(root: &Path, hosts: &[(&str, &str)]) {
    let time: Vec<Value> = hosts
        .iter()
        .map(|(name, arch)| json!({"name": name, "arch": arch}))
        .collect();
    let body = json!({"schema": "libviprs-bench.hosts", "time": time});
    std::fs::write(root.join("hosts.json"), body.to_string()).expect("write hosts.json");
}

fn refusal_text(result: Result<archive::ArchiveEntry, ArchiveError>) -> String {
    match result {
        Err(ArchiveError::Refused(refusals)) => refusals
            .iter()
            .filter(|r| r.code == "time-host")
            .map(|r| r.detail.clone())
            .collect::<Vec<_>>()
            .join("\n"),
        Err(other) => panic!("expected a refusal, got {other}"),
        Ok(entry) => panic!("expected a refusal, but {} was archived", entry.run_id),
    }
}

#[test]
fn without_a_hosts_file_a_mars_time_row_is_refused_naming_mercury() {
    let root = scratch("default");
    let detail = refusal_text(archive::archive(
        &timed_run("MARS", "x86_64", "2026-12-14T10:00:00.000Z"),
        &root,
    ));
    assert!(
        detail.contains("a time row is only admitted from MERCURY"),
        "{detail}"
    );
}

#[test]
fn a_listed_mars_run_archives_verifies_and_indexes_under_mars() {
    let root = scratch("listed");
    list_hosts(&root, &[("MERCURY", "aarch64"), ("MARS", "x86_64")]);
    let entry = archive::archive(
        &timed_run("MARS", "x86_64", "2026-12-14T10:00:00.000Z"),
        &root,
    )
    .expect("a listed host archives");
    assert!(entry.written);
    let archived = std::fs::read_to_string(&entry.path).expect("archived document reads");
    integrity::verify_text(&archived).expect("the archived document verifies");
    let index = archive::read_index(&root).expect("index reads");
    assert_eq!(index.len(), 1);
    assert_eq!(index[0]["hostName"], "MARS");
}

#[test]
fn a_listed_mars_run_that_says_aarch64_is_refused_naming_the_arch() {
    let root = scratch("arch");
    list_hosts(&root, &[("MARS", "x86_64")]);
    let detail = refusal_text(archive::archive(
        &timed_run("MARS", "aarch64", "2026-12-14T10:00:00.000Z"),
        &root,
    ));
    assert!(detail.contains("x86_64"), "{detail}");
    assert!(detail.contains("aarch64"), "{detail}");
}

#[test]
fn the_refusal_names_the_list_it_checked_against() {
    let root = scratch("names-list");
    list_hosts(&root, &[("MARS", "x86_64")]);
    let detail = refusal_text(archive::archive(
        &timed_run("NAS", "x86_64", "2026-12-14T10:00:00.000Z"),
        &root,
    ));
    assert!(detail.contains("MARS"), "{detail}");
    assert!(detail.contains("NAS"), "{detail}");
}

#[test]
fn a_mercury_run_still_archives_with_the_file_present() {
    let root = scratch("mercury");
    list_hosts(&root, &[("MERCURY", "aarch64"), ("MARS", "x86_64")]);
    let entry = archive::archive(
        &timed_run("MERCURY", "aarch64", "2026-12-14T10:00:00.000Z"),
        &root,
    )
    .expect("MERCURY archives");
    assert!(entry.written);
}

#[test]
fn the_host_name_is_matched_case_insensitively() {
    let root = scratch("case");
    list_hosts(&root, &[("mars", "X86_64")]);
    archive::archive(
        &timed_run("MARS", "x86_64", "2026-12-14T10:00:00.000Z"),
        &root,
    )
    .expect("case does not matter");
}

#[test]
fn two_archiving_orders_give_the_same_index_bytes() {
    let mercury = timed_run("MERCURY", "aarch64", "2026-12-14T10:00:00.000Z");
    let mars = timed_run("MARS", "x86_64", "2026-12-14T11:00:00.000Z");
    let forward = scratch("order-forward");
    let backward = scratch("order-backward");
    for root in [&forward, &backward] {
        list_hosts(root, &[("MERCURY", "aarch64"), ("MARS", "x86_64")]);
    }
    archive::archive(&mercury, &forward).expect("mercury");
    archive::archive(&mars, &forward).expect("mars");
    archive::archive(&mars, &backward).expect("mars");
    archive::archive(&mercury, &backward).expect("mercury");
    assert_eq!(
        std::fs::read(forward.join("index.json")).expect("forward index"),
        std::fs::read(backward.join("index.json")).expect("backward index"),
    );
}

#[test]
fn a_malformed_hosts_file_is_an_error_naming_the_file() {
    let root = scratch("malformed");
    std::fs::write(root.join("hosts.json"), "{not json").expect("write");
    match archive::archive(
        &timed_run("MERCURY", "aarch64", "2026-12-14T10:00:00.000Z"),
        &root,
    ) {
        Err(err) => assert!(err.to_string().contains("hosts.json"), "{err}"),
        Ok(_) => panic!("a malformed hosts.json must not be read as the default"),
    }
}

#[test]
fn a_time_row_naming_another_listed_host_than_its_run_is_refused() {
    let root = scratch("row-host");
    list_hosts(&root, &[("MERCURY", "aarch64"), ("MARS", "x86_64")]);
    let mut doc = timed_run("MARS", "x86_64", "2026-12-14T10:00:00.000Z");
    doc["rows"][0]["host"] = json!("MERCURY");
    let detail = refusal_text(archive::archive(&doc, &root));
    assert!(detail.contains("rows[0] on MERCURY"), "{detail}");
}

#[test]
fn a_hosts_path_that_cannot_be_read_names_the_path() {
    let root = scratch("unreadable");
    std::fs::create_dir(root.join("hosts.json")).expect("directory in the way");
    match archive::archive(
        &timed_run("MERCURY", "aarch64", "2026-12-14T10:00:00.000Z"),
        &root,
    ) {
        Err(err) => assert!(err.to_string().contains("hosts.json"), "{err}"),
        Ok(_) => panic!("an unreadable hosts.json must not be read as the default"),
    }
}

fn aggregate(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_storage-aggregate"))
        .args(args)
        .output()
        .expect("storage-aggregate runs")
}

#[test]
fn check_and_archive_agree_through_the_suite_hosts_file() {
    let dir = scratch("cli");
    let store = dir.join("store");
    let suite = store.join("libviprs-pmtiles");
    std::fs::create_dir_all(&suite).expect("suite directory");
    let document = dir.join("run.json");
    let doc = timed_run("MARS", "x86_64", "2026-12-14T10:00:00.000Z");
    std::fs::write(&document, doc.to_string()).expect("write document");
    let args = |mode: &'static str| {
        [
            mode,
            document.to_str().unwrap(),
            "--root",
            store.to_str().unwrap(),
        ]
        .map(str::to_string)
    };
    let run = |mode: &'static str| {
        let owned = args(mode);
        let borrowed: Vec<&str> = owned.iter().map(String::as_str).collect();
        aggregate(&borrowed).status.code()
    };
    assert_eq!(run("--check"), Some(1));
    assert_eq!(run("--archive"), Some(1));
    list_hosts(&suite, &[("MARS", "x86_64")]);
    assert_eq!(run("--check"), Some(0));
    assert_eq!(run("--archive"), Some(0));
}
