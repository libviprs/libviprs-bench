use std::path::{Path, PathBuf};

use libviprs_bench::cross_version_store::read;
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
    assert_eq!(pvec.commit, "1fe51533390ab1774ea88f61e1bbdfc9e5b184af");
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
