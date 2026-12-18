use std::path::{Path, PathBuf};

use libviprs_bench::cross_version_store::read;
use libviprs_bench::storage::verdict::Verdict;
use serde_json::{Value, json};

const REAL_DOCUMENT: &str =
    "20261031T185444Z-428eaab59a0f415f6446e441ede33450023a94fc-80c9e360.json";

fn archive_storage() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("archive/storage")
}

fn real_document() -> Value {
    let body =
        std::fs::read_to_string(archive_storage().join(REAL_DOCUMENT)).expect("real document");
    serde_json::from_str(&body).expect("real document parses")
}

fn earlier_release(version: &str, started: &str, pmtiles_wall: f64) -> Value {
    let mut doc = real_document();
    doc["startedAt"] = json!(started);
    doc["provenance"]["library"]["version"] = json!(version);
    doc["provenance"]["library"]["commit"] = json!("0123456789abcdef0123456789abcdef01234567");
    for cell in doc["cells"].as_array_mut().expect("cells") {
        if cell["backend"] == "pmtiles" && cell["key"] == "generate_scan.wall" {
            cell["median"] = json!(pmtiles_wall);
        }
    }
    doc
}

fn store(name: &str, docs: &[(&str, Value, bool)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("g17-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    let mut index = Vec::new();
    for (file, doc, listed) in docs {
        std::fs::write(dir.join(file), serde_json::to_string(doc).expect("json")).expect("doc");
        if *listed {
            index.push(json!({"runId": file.trim_end_matches(".json"), "startedAt": doc["startedAt"], "file": file}));
        }
    }
    std::fs::write(
        dir.join("index.json"),
        serde_json::to_string(&index).expect("json"),
    )
    .expect("index");
    dir
}

fn release_and_latest() -> Vec<(&'static str, Value, bool)> {
    vec![
        (
            "previous.json",
            earlier_release("0.6.0", "2026-10-24T06:26:24.000Z", 7000.5),
            true,
        ),
        ("latest.json", real_document(), true),
    ]
}

fn gone(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_pvec_row_sits_next_to_the_previous_releases_pmtiles_row_and_the_gdal_row() {
    let dir = store("three", &release_and_latest());
    let rows = read(&dir).expect("three rows");
    assert_eq!(
        rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
        ["pvec", "pmtiles", "gdal-cog"]
    );
    assert_eq!(rows[0].version, "0.6.1");
    assert_eq!(rows[0].commit, "428eaab59a0f415f6446e441ede33450023a94fc");
    assert_eq!(rows[0].wall_ms, 8309.525106000001);
    assert_eq!(rows[1].version, "0.6.0");
    assert_eq!(rows[1].wall_ms, 7000.5);
    assert_eq!(rows[1].commit, "0123456789abcdef0123456789abcdef01234567");
    assert_eq!(rows[2].version, "0.6.1");
    assert_eq!(rows[2].wall_ms, 1960.7957379999998);
    assert_eq!(rows[0].arch, "x86_64");
    gone(&dir);
}

#[test]
fn the_gdal_row_carries_the_version_of_the_tool_that_ran() {
    let dir = store("gdal", &release_and_latest());
    let rows = read(&dir).expect("rows");
    assert_eq!(
        rows[2].tool_version.as_deref(),
        Some("GDAL 3.6.2, released 2023/01/02")
    );
    assert_eq!(rows[0].tool_version, None);
    assert_eq!(rows[1].tool_version, None);
    gone(&dir);
}

#[test]
fn peak_and_output_come_from_the_same_document_as_the_wall_time() {
    let dir = store("peak", &release_and_latest());
    let rows = read(&dir).expect("rows");
    assert_eq!(rows[0].peak_rss_bytes, 761065472.0);
    assert_eq!(rows[0].output_bytes, 111570160.0);
    assert_eq!(rows[1].peak_rss_bytes, 650137600.0);
    assert_eq!(rows[2].output_bytes, 5674192.0);
    gone(&dir);
}

#[test]
fn a_store_with_no_earlier_release_says_so_instead_of_picking_the_same_one() {
    let dir = store("only-one", &release_and_latest()[1..]);
    let err = read(&dir).expect_err("there is nothing to compare against");
    assert!(err.contains("previous release"), "{err}");
    gone(&dir);
}

#[test]
fn a_gdal_row_without_its_tool_version_is_refused_not_left_blank() {
    let mut docs = release_and_latest();
    docs[1].1["provenance"]["invocation"]["resolved"]["externalTools"]
        .as_object_mut()
        .expect("tools")
        .remove("gdal-cog");
    let dir = store("no-gdal", &docs);
    let err = read(&dir).expect_err("the pinned version is part of the row");
    assert!(err.contains("gdal-cog") && err.contains("version"), "{err}");
    gone(&dir);
}

#[test]
fn only_documents_the_index_lists_are_read() {
    let mut docs = release_and_latest();
    let mut newer = earlier_release("0.7.0", "2026-11-30T00:00:00.000Z", 1.0);
    newer["provenance"]["library"]["version"] = json!("0.7.0");
    docs.push(("unlisted.json", newer, false));
    let dir = store("unlisted", &docs);
    let rows = read(&dir).expect("rows");
    assert_eq!(rows[0].version, "0.6.1");
    gone(&dir);
}

#[test]
fn an_empty_store_is_an_error_naming_the_directory() {
    let dir = store("empty", &[]);
    let err = read(&dir).expect_err("nothing archived");
    assert!(err.contains(&dir.display().to_string()), "{err}");
    gone(&dir);
}

#[test]
fn the_real_archive_storage_puts_the_pvec_row_next_to_the_previous_pmtiles_row_and_the_pinned_gdal_row()
 {
    let rows = read(&archive_storage())
        .expect("the real archive has a pvec row and an earlier pmtiles row");
    let row = |label: &str| {
        rows.iter()
            .find(|r| r.label == label)
            .unwrap_or_else(|| panic!("no {label} row in {rows:?}"))
    };
    let pvec = row("pvec");
    assert_eq!(pvec.version, "0.7.0");
    assert_eq!(pvec.commit, "bddb557cc7d2b010546aa46e9928eab9c686e2e7");
    assert_eq!(pvec.arch, "aarch64");
    let pmtiles = row("pmtiles");
    assert_eq!(pmtiles.version, "0.6.1");
    assert_eq!(pmtiles.commit, "428eaab59a0f415f6446e441ede33450023a94fc");
    assert_eq!(pmtiles.arch, "x86_64");
    let gdal = row("gdal-cog");
    assert_eq!(gdal.commit, pvec.commit);
    assert_eq!(
        gdal.tool_version.as_deref(),
        Some("GDAL 3.6.2, released 2023/01/02")
    );
}

fn verdict_of(
    rows: &[libviprs_bench::cross_version_store::StoreRow],
    label: &str,
    metric: &str,
) -> Verdict {
    rows.iter()
        .find(|r| r.label == label)
        .unwrap_or_else(|| panic!("no {label} row"))
        .verdicts
        .iter()
        .find(|(name, _)| name == metric)
        .unwrap_or_else(|| panic!("no {metric} verdict on the {label} row"))
        .1
}

#[test]
fn the_baseline_row_has_no_verdict_and_the_other_two_have_one_per_timed_metric() {
    let dir = store("verdict-shape", &release_and_latest());
    let rows = read(&dir).expect("rows");
    assert!(rows[1].verdicts.is_empty(), "{:?}", rows[1].verdicts);
    for row in [&rows[0], &rows[2]] {
        let names: Vec<&str> = row.verdicts.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["peak_rss_bytes", "wall_s"], "{}", row.label);
    }
    gone(&dir);
}

#[test]
fn without_rules_the_timed_verdicts_are_unarmed_not_guessed() {
    let dir = store("unarmed", &release_and_latest());
    let rows = read(&dir).expect("rows");
    assert_eq!(verdict_of(&rows, "pvec", "wall_s"), Verdict::Unarmed);
    assert_eq!(verdict_of(&rows, "gdal-cog", "wall_s"), Verdict::Unarmed);
    assert_eq!(
        verdict_of(&rows, "pvec", "peak_rss_bytes"),
        Verdict::Unarmed
    );
    gone(&dir);
}

#[test]
fn with_armed_rules_each_row_is_judged_against_the_previous_pmtiles_row() {
    let mut docs = release_and_latest();
    for (_, doc, _) in docs.iter_mut() {
        for cell in doc["cells"].as_array_mut().expect("cells") {
            cell["machineLoad"]["loadAvg1m"] = json!(0.5);
            cell["machineLoad"]["quiet"] = json!(true);
        }
    }
    let dir = store("armed", &docs);
    let suite = dir.file_name().expect("name").to_string_lossy().to_string();
    let rules = json!({
        "schema": "libviprs-bench.rules",
        "schemaVersion": 1,
        "suite": suite,
        "source": "test",
        "adopt": {"primary_gain": 0.15, "max_regression": 0.05, "resolve": 3.0, "hard": []},
        "spread": {"wall_s": 0.01, "peak_rss_bytes": 0.01},
        "aaRuns": [],
        "aaQuiet": true
    });
    std::fs::write(
        dir.join("rules.json"),
        serde_json::to_string(&rules).expect("json"),
    )
    .expect("rules");
    let rows = read(&dir).expect("rows");
    assert_eq!(verdict_of(&rows, "pvec", "wall_s"), Verdict::Regressed);
    assert_eq!(verdict_of(&rows, "gdal-cog", "wall_s"), Verdict::Improved);
    gone(&dir);
}

#[test]
fn the_same_machine_with_a_different_warmup_is_not_comparable() {
    let mut docs = release_and_latest();
    docs[0].1["measurement"]["warmup"] = json!({"policy": "one-discarded-pass", "passes": 1});
    let dir = store("other-warmup", &docs);
    let rows = read(&dir).expect("rows");
    for metric in ["wall_s", "peak_rss_bytes"] {
        assert_eq!(verdict_of(&rows, "pvec", metric), Verdict::NotComparable);
        assert_eq!(
            verdict_of(&rows, "gdal-cog", metric),
            Verdict::NotComparable
        );
    }
    gone(&dir);
}

#[test]
fn the_same_machine_with_other_generate_reps_or_statistic_is_not_comparable() {
    for (pointer, other) in [
        ("/reps/generate", json!(9)),
        ("/interval/statistic", json!("p95")),
    ] {
        let mut docs = release_and_latest();
        *docs[0].1["measurement"]
            .pointer_mut(pointer)
            .expect("field") = other;
        let dir = store("other-protocol", &docs);
        let rows = read(&dir).expect("rows");
        assert_eq!(
            verdict_of(&rows, "pvec", "wall_s"),
            Verdict::NotComparable,
            "{pointer}"
        );
        gone(&dir);
    }
}

#[test]
fn a_row_from_another_machine_is_not_comparable_to_the_pmtiles_row() {
    let mut docs = release_and_latest();
    docs[1].1["provenance"]["arch"] = json!("aarch64");
    docs[1].1["provenance"]["cpuModel"] = json!("another cpu");
    let dir = store("other-machine", &docs);
    let rows = read(&dir).expect("rows");
    for metric in ["wall_s", "peak_rss_bytes"] {
        assert_eq!(verdict_of(&rows, "pvec", metric), Verdict::NotComparable);
        assert_eq!(
            verdict_of(&rows, "gdal-cog", metric),
            Verdict::NotComparable
        );
    }
    gone(&dir);
}

#[test]
fn the_real_archive_pairs_an_arm64_pvec_row_with_an_x86_64_pmtiles_row_and_says_not_comparable() {
    let rows = read(&archive_storage()).expect("real archive");
    assert_eq!(verdict_of(&rows, "pvec", "wall_s"), Verdict::NotComparable);
    assert_eq!(
        verdict_of(&rows, "pvec", "peak_rss_bytes"),
        Verdict::NotComparable
    );
    assert_eq!(
        verdict_of(&rows, "gdal-cog", "wall_s"),
        Verdict::NotComparable
    );
}
