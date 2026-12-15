use std::path::{Path, PathBuf};

use libviprs_bench::cross_version_store::read;
use serde_json::{Value, json};

fn document(
    started: &str,
    versions: [&str; 3],
    wall: [f64; 3],
    gdal_version: Option<&str>,
) -> Value {
    let names = ["pvec", "pmtiles", "gdal-cog"];
    let mut libraries = serde_json::Map::new();
    let mut samples = Vec::new();
    for (i, name) in names.iter().enumerate() {
        libraries.insert(
            name.to_string(),
            json!({"package": "libviprs", "version": versions[i], "commit": format!("{}{}", name, versions[i])}),
        );
        samples.push(json!({"library": name, "key": "generate_scan.wall", "median": wall[i]}));
        samples.push(json!({"library": name, "key": "generate_scan.peak_rss", "median": 1000.0 * (i as f64 + 1.0)}));
        samples.push(json!({"library": name, "key": "generate_scan.output_bytes", "median": 10.0 * (i as f64 + 1.0)}));
    }
    let tools = match gdal_version {
        Some(v) => json!({"gdal-cog": {"version": v}}),
        None => json!({"gdal-cog": {"unavailable": "no gdal"}}),
    };
    json!({
        "startedAt": started,
        "host": {"arch": "x86_64"},
        "libraries": libraries,
        "provenance": {"invocation": {"resolved": {"externalTools": tools}}},
        "samples": samples,
    })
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
            "a.json",
            document(
                "2026-10-24T06:26:24Z",
                ["0.6.0", "0.6.0", "0.6.0"],
                [100.0, 200.0, 300.0],
                Some("GDAL 3.6.2"),
            ),
            true,
        ),
        (
            "b.json",
            document(
                "2026-10-31T18:54:44Z",
                ["0.6.1", "0.6.1", "0.6.1"],
                [111.0, 222.0, 333.0],
                Some("GDAL 3.8.4, released 2024/01/04"),
            ),
            true,
        ),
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
    assert_eq!(rows[0].wall_ms, 111.0);
    assert_eq!(rows[1].version, "0.6.0");
    assert_eq!(rows[1].wall_ms, 200.0);
    assert_eq!(rows[1].commit, "pmtiles0.6.0");
    assert_eq!(rows[2].version, "0.6.1");
    assert_eq!(rows[2].wall_ms, 333.0);
    assert_eq!(rows[0].arch, "x86_64");
    gone(&dir);
}

#[test]
fn the_gdal_row_carries_the_version_of_the_tool_that_ran() {
    let dir = store("gdal", &release_and_latest());
    let rows = read(&dir).expect("rows");
    assert_eq!(
        rows[2].tool_version.as_deref(),
        Some("GDAL 3.8.4, released 2024/01/04")
    );
    assert_eq!(rows[0].tool_version, None);
    assert_eq!(rows[1].tool_version, None);
    gone(&dir);
}

#[test]
fn peak_and_output_come_from_the_same_document_as_the_wall_time() {
    let dir = store("peak", &release_and_latest());
    let rows = read(&dir).expect("rows");
    assert_eq!(rows[0].peak_rss_bytes, 1000.0);
    assert_eq!(rows[0].output_bytes, 10.0);
    assert_eq!(rows[1].peak_rss_bytes, 2000.0);
    assert_eq!(rows[2].output_bytes, 30.0);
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
    docs[1].1 = document(
        "2026-10-31T18:54:44Z",
        ["0.6.1", "0.6.1", "0.6.1"],
        [111.0, 222.0, 333.0],
        None,
    );
    let dir = store("no-gdal", &docs);
    let err = read(&dir).expect_err("the pinned version is part of the row");
    assert!(err.contains("gdal-cog") && err.contains("version"), "{err}");
    gone(&dir);
}

#[test]
fn only_documents_the_index_lists_are_read() {
    let mut docs = release_and_latest();
    docs.push((
        "c.json",
        document(
            "2026-11-30T00:00:00Z",
            ["0.7.0", "0.7.0", "0.7.0"],
            [1.0, 2.0, 3.0],
            Some("GDAL 9"),
        ),
        false,
    ));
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
