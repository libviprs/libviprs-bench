use std::path::PathBuf;

use libviprs_bench::storage::archive::{admit, seal};
use serde_json::Value;

const ARCHIVED_RUN_LIBRARY_COMMIT: &str = "1fe51533390ab1774ea88f61e1bbdfc9e5b184af";
const A0_CELL: &str = "scan@18720x13240";

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn the_document() -> (Value, Value) {
    let mut found = Vec::new();
    for dir in std::fs::read_dir(repo("archive")).expect("the archive directory") {
        let dir = dir.unwrap().path();
        let Ok(index) = std::fs::read_to_string(dir.join("index.json")) else {
            continue;
        };
        let rows: Vec<Value> = serde_json::from_str(&index).expect("an index is a JSON array");
        for row in rows {
            let Some(file) = row["file"].as_str() else {
                continue;
            };
            if row["libraryCommit"] != ARCHIVED_RUN_LIBRARY_COMMIT {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(dir.join(file)) else {
                continue;
            };
            let doc: Value = serde_json::from_str(&text).expect("an archived document is JSON");
            let measures_the_scan = doc["cells"].as_array().is_some_and(|cells| {
                cells
                    .iter()
                    .any(|c| c["backend"] == "pvec" && c["cell"] == A0_CELL)
            });
            if measures_the_scan && doc["provenance"]["arch"] == "aarch64" {
                found.push((row, doc));
            }
        }
    }
    assert_eq!(
        found.len(),
        1,
        "expected one arm64 pvec-sink document of the A0 scan in the archive"
    );
    found.remove(0)
}

fn cell<'a>(doc: &'a Value, backend: &str, metric: &str) -> &'a Value {
    doc["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["backend"] == backend && c["metric"] == metric && c["cell"] == A0_CELL)
        .unwrap_or_else(|| panic!("no {metric} row for {backend}"))
}

#[test]
fn ci_and_storage_measured_pin_the_epic_e_tip() {
    for workflow in [
        ".github/workflows/ci.yml",
        ".github/workflows/storage-measured.yml",
    ] {
        let pinned = std::fs::read_to_string(repo(workflow))
            .unwrap_or_else(|e| panic!("{workflow}: {e}"))
            .lines()
            .find_map(|line| line.trim().strip_prefix("LIBVIPRS_REV:"))
            .map(|rev| rev.trim().to_string())
            .unwrap_or_else(|| panic!("{workflow} declares no LIBVIPRS_REV"));
        assert_eq!(
            pinned, "bddb557cc7d2b010546aa46e9928eab9c686e2e7",
            "{workflow}"
        );
    }
}

#[test]
fn an_arm64_pvec_sink_document_with_real_commits_is_archived() {
    let (_, doc) = the_document();
    let provenance = &doc["provenance"];
    for (what, commit) in [
        ("harness", &provenance["commit"]),
        ("library", &provenance["library"]["commit"]),
    ] {
        let is_commit = commit
            .as_str()
            .is_some_and(|s| s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(is_commit, "{what} commit {commit:?}");
    }
    assert_eq!(provenance["dirty"], false);
    assert_eq!(provenance["library"]["dirty"], false);
    assert_eq!(provenance["library"]["commit"], ARCHIVED_RUN_LIBRARY_COMMIT);
    assert_eq!(provenance["emulated"], false);
    assert_eq!(provenance["os"], "linux");
}

#[test]
fn the_archived_document_is_admitted_and_its_digests_hold() {
    let (row, doc) = the_document();
    assert!(
        admit(&doc).is_empty(),
        "{:?}",
        admit(&doc).iter().map(|r| r.code).collect::<Vec<_>>()
    );
    let sealed = seal(&doc).expect("the document canonicalises");
    assert_eq!(
        sealed.digests.document,
        row["documentDigest"].as_str().unwrap()
    );
    assert_eq!(doc["integrity"]["document"], row["documentDigest"]);
    assert_eq!(row["libraryCommit"], ARCHIVED_RUN_LIBRARY_COMMIT);
    assert_eq!(row["emulated"], false);
}

#[test]
fn the_run_was_seven_fresh_process_reps_per_backend_at_five_cpus_and_ten_gb() {
    let (_, doc) = the_document();
    assert_eq!(doc["profile"], "full");
    assert_eq!(doc["provenance"]["inContainer"], true);
    assert_eq!(doc["provenance"]["cgroupCpuQuota"], 5.0);
    assert_eq!(doc["provenance"]["cgroupMemoryLimit"], 10_737_418_240u64);
    for backend in ["pvec", "pmtiles", "gdal-cog", "libvips-zip"] {
        let wall = cell(&doc, backend, "wall");
        assert_eq!(wall["reps"], 7, "{backend}");
        assert_eq!(wall["outcome"], "ok", "{backend}");
        assert_eq!(wall["isolation"], "process-per-rep", "{backend}");
        assert_eq!(wall["machineLoad"]["quiet"], true, "{backend}");
        assert!(
            wall["machineLoad"]["loadAvg1m"].as_f64().unwrap() <= 2.0,
            "{backend} load {}",
            wall["machineLoad"]["loadAvg1m"]
        );
    }
}

#[test]
fn the_a0_peak_rows_of_both_sinks_are_in_the_document() {
    let (_, doc) = the_document();
    for backend in ["pvec", "pmtiles"] {
        let peak = cell(&doc, backend, "peak_rss");
        assert_eq!(peak["outcome"], "ok", "{backend}");
        assert!(peak["median"].as_f64().unwrap() > 0.0, "{backend}");
        let heap = cell(&doc, backend, "heap_peak");
        assert!(heap["median"].as_f64().unwrap() > 0.0, "{backend}");
    }
}
