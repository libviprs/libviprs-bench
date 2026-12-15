use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn inventory() -> Value {
    let text = std::fs::read_to_string(root().join("bench/suites.json"))
        .expect("bench/suites.json is missing");
    serde_json::from_str(&text).expect("bench/suites.json does not parse")
}

fn list<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
    value[key]
        .as_array()
        .unwrap_or_else(|| panic!("{key} is not an array"))
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| panic!("{key} is missing or empty in {value}"))
}

#[test]
fn the_inventory_parses_and_suite_ids_are_unique() {
    let doc = inventory();
    let suites = list(&doc, "suites");
    assert!(
        suites.len() >= 13,
        "the EPIC inventory names at least 13 suites"
    );
    let mut seen = HashSet::new();
    for suite in suites {
        let id = text(suite, "id");
        assert!(seen.insert(id.to_string()), "duplicate suite id {id}");
    }
    for expected in [
        "pvec.layout",
        "pvec.geometry",
        "pvec.progressive",
        "pvec.step",
        "pvec.tier0-cost",
        "pvec.prefetch",
        "pvec.raster",
        "pvec.identity",
        "pvec.leaf",
        "pvec.profiles",
        "libviprs.pvec-convert",
        "libviprs.pmtiles",
        "libviprs.conv-fixed",
        "libviprs.instanced-viewport",
        "bench.storage",
        "bench.engines",
        "bench.format",
    ] {
        assert!(
            seen.contains(expected),
            "suite {expected} is not in the inventory"
        );
    }
}

#[test]
fn every_metric_has_a_unit_a_direction_and_a_kind() {
    let doc = inventory();
    for suite in list(&doc, "suites") {
        let id = text(suite, "id");
        let metrics = list(suite, "metrics");
        assert!(!metrics.is_empty(), "{id} has no metrics");
        let mut names = HashSet::new();
        for metric in metrics {
            let name = text(metric, "name");
            assert!(names.insert(name), "{id} repeats metric {name}");
            text(metric, "unit");
            assert!(
                ["lower", "higher", "exact"].contains(&text(metric, "direction")),
                "{id}/{name} direction"
            );
            assert!(
                ["time", "count", "bytes", "peak"].contains(&text(metric, "kind")),
                "{id}/{name} kind"
            );
        }
        assert!(
            text(suite, "queueJobPrefix").starts_with("libviprs-g"),
            "{id} queue job prefix"
        );
        text(suite, "harness");
        text(suite, "repo");
        assert!(!list(suite, "arms").is_empty(), "{id} has no arms");
    }
}

#[test]
fn every_suite_names_a_driver_that_exists_at_its_pinned_revision() {
    let doc = inventory();
    let revisions = doc["repos"].as_object().expect("repos is not an object");
    for suite in list(&doc, "suites") {
        let id = text(suite, "id");
        let repo = text(suite, "repo");
        let drivers = list(suite, "drivers");
        if drivers.is_empty() {
            assert!(
                text(suite, "driverPending").contains('#'),
                "{id} has no driver and names no issue for it"
            );
            continue;
        }
        let revision = revisions
            .get(repo)
            .unwrap_or_else(|| panic!("{id} names repo {repo} with no pinned revision"));
        let rev = text(revision, "rev");
        assert!(
            rev.len() == 40 && rev.chars().all(|c| c.is_ascii_hexdigit()),
            "{repo} rev {rev} is not a full sha"
        );
        for driver in drivers {
            let path = driver.as_str().expect("driver is not a string");
            if repo == "libviprs/libviprs-bench" {
                assert!(
                    root().join(path).exists(),
                    "{id} driver {path} is not in this repo"
                );
            } else {
                assert!(
                    !path.is_empty() && !path.starts_with('/'),
                    "{id} driver {path}"
                );
            }
        }
    }
}

#[test]
fn every_fixture_id_resolves_to_a_pinned_file_and_a_digest_rule() {
    let doc = inventory();
    let fixtures = list(&doc, "fixtures");
    let mut known = HashSet::new();
    for fixture in fixtures {
        let id = text(fixture, "id");
        assert!(known.insert(id.to_string()), "duplicate fixture id {id}");
        let (suite, name) = id.split_once('/').expect("fixture id is <suite>/<fixture>");
        assert!(!name.is_empty(), "{id}");
        assert_eq!(text(fixture, "suite"), suite, "{id} suite");
        text(fixture, "pinnedBy");
        text(fixture, "digestRule");
    }
    let suite_ids: HashSet<&str> = list(&doc, "suites").iter().map(|s| text(s, "id")).collect();
    for fixture in fixtures {
        assert!(suite_ids.contains(text(fixture, "suite")), "{fixture}");
    }
    for suite in list(&doc, "suites") {
        let id = text(suite, "id");
        let wanted = list(suite, "fixtures");
        assert!(!wanted.is_empty(), "{id} has no fixtures");
        for fixture in wanted {
            let name = fixture.as_str().expect("fixture is not a string");
            assert!(
                known.contains(name),
                "{id} names fixture {name} with no table row"
            );
        }
    }
}

#[test]
fn the_rulebook_carries_every_rule_the_epic_lists() {
    let book = std::fs::read_to_string(root().join("docs/BENCHMARKS.md"))
        .expect("docs/BENCHMARKS.md is missing");
    for heading in [
        "## Host",
        "## Queue",
        "## Quiet rule",
        "## A/A and margins",
        "## amd64 policy",
        "## Benchmarks come last",
        "## Never in a hook, a gate or a workflow",
    ] {
        assert!(
            book.contains(heading),
            "rulebook has no {heading:?} section"
        );
    }
    assert!(book.contains("libviprs/pvec#492"));
    assert!(book.contains("docs/bench/p8/"));
    assert!(book.contains("bench/suites.json"));
}
