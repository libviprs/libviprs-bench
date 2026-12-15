use libviprs_bench::storage::verdict::{Rules, rules_from_pvec_toml};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const PVEC_REV: &str = "4601a4e9fee8e6bb298fdee3dc56ce9e376bd1ee";
const SUITES: [&str; 4] = ["pvec.layout", "pvec.geometry", "pvec.progressive", "pvec.step"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn toml_text() -> String {
    std::fs::read_to_string(root().join("tests/fixtures/g13_pvec_rules.toml"))
        .expect("g13_pvec_rules.toml is missing")
}

fn inventory() -> Value {
    let text = std::fs::read_to_string(root().join("bench/suites.json")).expect("suites.json");
    serde_json::from_str(&text).expect("suites.json parses")
}

fn metric_names(suite: &str) -> Vec<String> {
    let inv = inventory();
    let found = inv["suites"]
        .as_array()
        .expect("suites")
        .iter()
        .find(|s| s["id"] == suite)
        .unwrap_or_else(|| panic!("{suite} is not in the inventory"));
    found["metrics"]
        .as_array()
        .expect("metrics")
        .iter()
        .map(|m| m["name"].as_str().expect("metric name").to_string())
        .collect()
}

fn source() -> String {
    format!("libviprs/pvec@{PVEC_REV}:docs/bench/rules.toml")
}

fn generated(suite: &str) -> Rules {
    let names = metric_names(suite);
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    rules_from_pvec_toml(suite, &refs, &toml_text(), &source()).expect("rules.toml converts")
}

fn path_of(suite: &str) -> PathBuf {
    root().join("archive").join(suite).join("rules.json")
}

fn toml_spread() -> BTreeMap<String, f64> {
    toml_text()
        .lines()
        .filter_map(|line| {
            let (key, value) = line.split_once(" = ")?;
            let name = key.strip_prefix('"')?.strip_suffix('"')?;
            Some((name.to_string(), value.trim().parse().ok()?))
        })
        .collect()
}

#[test]
fn regenerate_when_asked() {
    if std::env::var("G13_REGEN").is_err() {
        return;
    }
    for suite in SUITES {
        let path = path_of(suite);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        let body = serde_json::to_string_pretty(&generated(suite)).expect("serialise");
        std::fs::write(path, format!("{body}\n")).expect("write");
    }
}

#[test]
fn the_pinned_pvec_revision_is_the_one_the_inventory_names() {
    assert_eq!(inventory()["repos"]["libviprs/pvec"]["rev"], PVEC_REV);
}

#[test]
fn every_pvec_suite_has_a_committed_rules_file_equal_to_the_generated_one() {
    for suite in SUITES {
        let text = std::fs::read_to_string(path_of(suite))
            .unwrap_or_else(|e| panic!("archive/{suite}/rules.json: {e}"));
        let committed: Rules = serde_json::from_str(&text).expect("rules.json parses");
        assert_eq!(committed, generated(suite), "{suite}");
    }
}

#[test]
fn the_spread_matches_rules_toml_metric_for_metric() {
    let toml = toml_spread();
    assert!(!toml.is_empty(), "the fixture has no spread table");
    for suite in SUITES {
        let rules = generated(suite);
        for name in metric_names(suite) {
            assert_eq!(rules.spread.get(&name), toml.get(&name), "{suite} {name}");
        }
        for name in rules.spread.keys() {
            assert!(metric_names(suite).contains(name), "{suite} carries foreign metric {name}");
        }
    }
}

#[test]
fn the_adopt_table_is_the_one_in_rules_toml_byte_for_byte() {
    let rules = generated("pvec.layout");
    assert_eq!(rules.adopt.primary_gain, 0.15);
    assert_eq!(rules.adopt.max_regression, 0.05);
    assert_eq!(rules.adopt.resolve, 3.0);
    assert_eq!(
        rules.adopt.hard,
        ["conformance", "hostile", "limits", "fidelity", "identity"]
    );
}

#[test]
fn a_metric_with_no_spread_in_rules_toml_stays_without_one() {
    let rules = rules_from_pvec_toml("pvec.layout", &["not_in_the_table"], &toml_text(), &source())
        .expect("converts");
    assert!(rules.spread.is_empty());
}

#[test]
fn the_source_and_the_suite_are_recorded() {
    let rules = generated("pvec.step");
    assert_eq!(rules.suite, "pvec.step");
    assert_eq!(rules.source, source());
    assert!(rules.aa_runs.is_empty());
}

#[test]
fn text_that_is_not_a_rules_table_is_refused() {
    assert!(rules_from_pvec_toml("pvec.layout", &["m"], "[spread]\n\"m\" = 0.1\n", "x").is_err());
    assert!(rules_from_pvec_toml("pvec.layout", &["m"], "", "x").is_err());
}
