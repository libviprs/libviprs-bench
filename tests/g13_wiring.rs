use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("g13-wiring-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

fn rules_json(suite: &str, spread: Value, quiet: bool) -> Value {
    json!({
        "schema": "libviprs-bench.rules",
        "schemaVersion": 1,
        "suite": suite,
        "source": "test",
        "adopt": {"primary_gain": 0.15, "max_regression": 0.05, "resolve": 3.0, "hard": []},
        "spread": spread,
        "aaRuns": [],
        "aaQuiet": quiet
    })
}

fn run_doc_rows(host: &str, load: f64, cores: u64, rows: Vec<Value>) -> Value {
    json!({
        "family": "bench-run",
        "suite": "pvec.layout",
        "provenance": {"hostName": host, "arch": "aarch64", "cpuModel": "m1"},
        "harness": {"version": "1.4.2"},
        "protocol": {"warmups": 1, "runs": 5, "statistic": "p95"},
        "fixtures": [
            {"id": "pvec.layout/a", "digest": "sha256:aaa"},
            {"id": "pvec.layout/b", "digest": "sha256:bbb"}
        ],
        "load": {
            "before": {"cores": cores, "loadAvg1m": load},
            "during": [{"cores": cores, "loadAvg1m": load}],
            "after": {"cores": cores, "loadAvg1m": load}
        },
        "rows": rows
    })
}

fn run_doc(host: &str, load: f64, rows: &[(&str, f64)]) -> Value {
    run_doc_rows(
        host,
        load,
        4,
        rows.iter()
            .map(|(metric, value)| json!({"metric": metric, "value": value, "host": host}))
            .collect(),
    )
}

fn row(metric: &str, value: f64) -> Value {
    json!({"metric": metric, "value": value, "host": "MERCURY"})
}

fn cell_row(metric: &str, cell: Value, value: f64) -> Value {
    json!({"metric": metric, "cell": cell, "value": value, "host": "MERCURY"})
}

fn write(dir: &Path, name: &str, value: &Value) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_string(value).expect("json")).expect("write");
    path
}

fn aggregate(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_storage-aggregate"))
        .args(args)
        .output()
        .expect("storage-aggregate runs")
}

struct Compared {
    code: i32,
    lines: Vec<String>,
    stderr: String,
}

fn compare_in(root: &Path, base: &Value, head: &Value) -> Compared {
    let base = write(root, "base.json", base);
    let head = write(root, "head.json", head);
    let inventory = manifest().join("bench/suites.json");
    let out = aggregate(&[
        "--compare",
        base.to_str().unwrap(),
        head.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
        "--inventory",
        inventory.to_str().unwrap(),
    ]);
    Compared {
        code: out.status.code().expect("exit code"),
        lines: String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_string)
            .collect(),
        stderr: String::from_utf8_lossy(&out.stderr).to_string(),
    }
}

fn root_with_rules(name: &str, spread: Value, quiet: bool) -> PathBuf {
    let root = scratch(name);
    let suite = libviprs_bench::storage::archive::suite_dir(&root, "pvec.layout");
    std::fs::create_dir_all(&suite).expect("suite dir");
    write(
        &suite,
        "rules.json",
        &rules_json("pvec.layout", spread, quiet),
    );
    root
}

fn verdict_of(compared: &Compared, metric: &str) -> String {
    compared
        .lines
        .iter()
        .find_map(|line| line.strip_prefix(&format!("{metric}\t")))
        .unwrap_or_else(|| panic!("no line for {metric} in {:?}", compared.lines))
        .to_string()
}

#[test]
fn a_slower_lower_is_better_metric_reads_regressed_and_the_exit_code_says_so() {
    let root = root_with_rules("slower", json!({"pass_s_p95": 0.01}), true);
    let compared = compare_in(
        &root,
        &run_doc("MERCURY", 0.2, &[("pass_s_p95", 1.0)]),
        &run_doc("MERCURY", 0.2, &[("pass_s_p95", 1.2)]),
    );
    assert_eq!(verdict_of(&compared, "pass_s_p95"), "regressed");
    assert_eq!(compared.code, 1);
}

#[test]
fn a_faster_higher_is_better_metric_reads_improved_and_exits_clean() {
    let root = root_with_rules("faster", json!({"entities_per_s": 0.01}), true);
    let compared = compare_in(
        &root,
        &run_doc("MERCURY", 0.2, &[("entities_per_s", 1000.0)]),
        &run_doc("MERCURY", 0.2, &[("entities_per_s", 1200.0)]),
    );
    assert_eq!(verdict_of(&compared, "entities_per_s"), "improved");
    assert_eq!(compared.code, 0);
}

#[test]
fn an_exact_metric_that_moved_reads_regressed_whichever_way_it_moved() {
    let root = root_with_rules("exact", json!({}), true);
    for (before, after) in [(1000.0, 1001.0), (1000.0, 999.0)] {
        let compared = compare_in(
            &root,
            &run_doc("NAS", 0.2, &[("bytes_total", before)]),
            &run_doc("NAS", 0.2, &[("bytes_total", after)]),
        );
        assert_eq!(verdict_of(&compared, "bytes_total"), "regressed");
        assert_eq!(compared.code, 1);
    }
}

#[test]
fn an_exact_metric_that_did_not_move_reads_within_noise() {
    let root = root_with_rules("exact-same", json!({}), true);
    let compared = compare_in(
        &root,
        &run_doc("NAS", 0.2, &[("ranges_total", 42.0)]),
        &run_doc("NAS", 0.2, &[("ranges_total", 42.0)]),
    );
    assert_eq!(verdict_of(&compared, "ranges_total"), "within-noise");
    assert_eq!(compared.code, 0);
}

#[test]
fn a_time_metric_with_no_spread_in_the_rules_reads_unarmed_and_is_never_defaulted() {
    let root = root_with_rules("no-spread", json!({"entities_per_s": 0.01}), true);
    let compared = compare_in(
        &root,
        &run_doc("MERCURY", 0.2, &[("pass_s_p99", 1.0)]),
        &run_doc("MERCURY", 0.2, &[("pass_s_p99", 5.0)]),
    );
    assert_eq!(verdict_of(&compared, "pass_s_p99"), "unarmed");
    assert_eq!(compared.code, 0);
}

#[test]
fn a_suite_without_a_rules_file_reads_time_unarmed_and_counts_exact() {
    let root = scratch("no-rules");
    let compared = compare_in(
        &root,
        &run_doc(
            "MERCURY",
            0.2,
            &[("pass_s_p95", 1.0), ("ranges_total", 10.0)],
        ),
        &run_doc(
            "MERCURY",
            0.2,
            &[("pass_s_p95", 9.0), ("ranges_total", 11.0)],
        ),
    );
    assert_eq!(verdict_of(&compared, "pass_s_p95"), "unarmed");
    assert_eq!(verdict_of(&compared, "ranges_total"), "regressed");
}

#[test]
fn a_loud_run_reads_unarmed_for_time_metrics() {
    let root = root_with_rules("loud", json!({"pass_s_p95": 0.01}), true);
    let compared = compare_in(
        &root,
        &run_doc("MERCURY", 0.2, &[("pass_s_p95", 1.0)]),
        &run_doc("MERCURY", 6.0, &[("pass_s_p95", 1.5)]),
    );
    assert_eq!(verdict_of(&compared, "pass_s_p95"), "unarmed");
}

#[test]
fn runs_from_different_hosts_are_not_comparable() {
    let root = root_with_rules("hosts", json!({"pass_s_p95": 0.01}), true);
    let compared = compare_in(
        &root,
        &run_doc("MERCURY", 0.2, &[("pass_s_p95", 1.0)]),
        &run_doc("NAS", 0.2, &[("pass_s_p95", 1.5)]),
    );
    assert_eq!(verdict_of(&compared, "pass_s_p95"), "not-comparable");
}

#[test]
fn a_metric_one_run_did_not_take_reads_not_taken() {
    let root = root_with_rules("not-taken", json!({"pass_s_p95": 0.01}), true);
    let compared = compare_in(
        &root,
        &run_doc("MERCURY", 0.2, &[("pass_s_p95", 1.0)]),
        &run_doc("MERCURY", 0.2, &[("pass_s_p99", 1.5)]),
    );
    assert_eq!(verdict_of(&compared, "pass_s_p95"), "not-taken");
}

#[test]
fn a_rules_file_for_another_suite_is_refused_naming_the_file() {
    let root = scratch("wrong-suite");
    let suite = libviprs_bench::storage::archive::suite_dir(&root, "pvec.layout");
    std::fs::create_dir_all(&suite).expect("suite dir");
    write(
        &suite,
        "rules.json",
        &rules_json("pvec.step", json!({}), true),
    );
    let compared = compare_in(
        &root,
        &run_doc("NAS", 0.2, &[("bytes_total", 1.0)]),
        &run_doc("NAS", 0.2, &[("bytes_total", 1.0)]),
    );
    assert_eq!(compared.code, 2);
    assert!(
        compared.stderr.contains("rules.json"),
        "{}",
        compared.stderr
    );
    assert!(compared.stderr.contains("pvec.step"), "{}", compared.stderr);
}

#[test]
fn a_rules_file_that_does_not_parse_is_refused_naming_the_file() {
    let root = scratch("garbage");
    let suite = libviprs_bench::storage::archive::suite_dir(&root, "pvec.layout");
    std::fs::create_dir_all(&suite).expect("suite dir");
    std::fs::write(suite.join("rules.json"), "{ not json").expect("write");
    let compared = compare_in(
        &root,
        &run_doc("NAS", 0.2, &[("bytes_total", 1.0)]),
        &run_doc("NAS", 0.2, &[("bytes_total", 1.0)]),
    );
    assert_eq!(compared.code, 2);
    assert!(
        compared.stderr.contains("rules.json"),
        "{}",
        compared.stderr
    );
}

#[test]
fn a_small_spread_arms_both_lines_of_its_time_metric() {
    let root = root_with_rules("armed-small", json!({"pass_s_p95": 0.01}), true);
    let inventory = manifest().join("bench/suites.json");
    let out = aggregate(&[
        "--armed",
        "pvec.layout",
        "--root",
        root.to_str().unwrap(),
        "--inventory",
        inventory.to_str().unwrap(),
    ]);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        text.lines().any(|l| l == "pass_s_p95\t5%:armed\t15%:armed"),
        "{text}"
    );
    assert!(
        text.lines()
            .any(|l| l == "pass_s_p99\t5%:unarmed\t15%:unarmed"),
        "{text}"
    );
}

#[test]
fn the_rules_the_archive_resolves_for_a_suite_are_the_committed_ones() {
    let rules =
        libviprs_bench::storage::archive::read_rules(&manifest().join("archive"), "pvec.layout")
            .expect("committed rules read");
    assert_eq!(
        rules.source.split(':').next(),
        Some("libviprs/pvec@4601a4e9fee8e6bb298fdee3dc56ce9e376bd1ee")
    );
    assert!(rules.spread.contains_key("pass_s_p95"));
}

#[test]
fn the_armed_lines_of_the_committed_pvec_layout_rules_are_printed_per_metric() {
    let root = manifest().join("archive");
    let inventory = manifest().join("bench/suites.json");
    let out = aggregate(&[
        "--armed",
        "pvec.layout",
        "--root",
        root.to_str().unwrap(),
        "--inventory",
        inventory.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines.contains(&"bytes_total\t5%:armed\t15%:armed"),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"pass_s_p95\t5%:unarmed\t15%:unarmed"),
        "{lines:?}"
    );
    assert_eq!(lines.len(), 6, "{lines:?}");
}

#[test]
fn a_sample_over_two_reads_unarmed_whatever_the_core_count() {
    let root = root_with_rules("load-2-5", json!({"pass_s_p95": 0.01}), true);
    let compared = compare_in(
        &root,
        &run_doc_rows("MERCURY", 0.2, 8, vec![row("pass_s_p95", 1.0)]),
        &run_doc_rows("MERCURY", 2.5, 8, vec![row("pass_s_p95", 1.5)]),
    );
    assert_eq!(verdict_of(&compared, "pass_s_p95"), "unarmed");
}

#[test]
fn a_load_of_one_and_a_half_on_one_core_is_quiet_by_the_store_rule() {
    let root = root_with_rules("load-1-5", json!({"pass_s_p95": 0.01}), true);
    let compared = compare_in(
        &root,
        &run_doc_rows("MERCURY", 1.5, 1, vec![row("pass_s_p95", 1.0)]),
        &run_doc_rows("MERCURY", 1.5, 1, vec![row("pass_s_p95", 1.5)]),
    );
    assert_eq!(verdict_of(&compared, "pass_s_p95"), "regressed");
}

#[test]
fn a_sample_with_no_load_average_reads_unarmed() {
    let root = root_with_rules("load-missing", json!({"pass_s_p95": 0.01}), true);
    let mut head = run_doc_rows("MERCURY", 0.2, 4, vec![row("pass_s_p95", 1.5)]);
    head["load"]["after"] = json!({"cores": 4});
    let compared = compare_in(
        &root,
        &run_doc_rows("MERCURY", 0.2, 4, vec![row("pass_s_p95", 1.0)]),
        &head,
    );
    assert_eq!(verdict_of(&compared, "pass_s_p95"), "unarmed");
}

#[test]
fn rows_of_two_cases_with_one_metric_are_compared_one_by_one() {
    let root = root_with_rules("per-case", json!({"pass_s_p95": 0.01}), true);
    let compared = compare_in(
        &root,
        &run_doc_rows(
            "MERCURY",
            0.2,
            4,
            vec![row("a/pass_s_p95", 1.0), row("b/pass_s_p95", 1.0)],
        ),
        &run_doc_rows(
            "MERCURY",
            0.2,
            4,
            vec![row("a/pass_s_p95", 1.5), row("b/pass_s_p95", 0.5)],
        ),
    );
    assert_eq!(verdict_of(&compared, "a/pass_s_p95"), "regressed");
    assert_eq!(verdict_of(&compared, "b/pass_s_p95"), "improved");
    assert_eq!(compared.lines.len(), 2, "{:?}", compared.lines);
}

#[test]
fn rows_of_one_metric_in_two_cells_are_compared_cell_by_cell() {
    let root = root_with_rules("per-cell", json!({"pass_s_p95": 0.01}), true);
    let a = json!({"cell": "a", "arm": "x"});
    let b = json!({"arm": "x", "cell": "b"});
    let compared = compare_in(
        &root,
        &run_doc_rows(
            "MERCURY",
            0.2,
            4,
            vec![
                cell_row("pass_s_p95", a.clone(), 1.0),
                cell_row("pass_s_p95", b.clone(), 1.0),
            ],
        ),
        &run_doc_rows(
            "MERCURY",
            0.2,
            4,
            vec![
                cell_row("pass_s_p95", a, 1.5),
                cell_row("pass_s_p95", b, 0.5),
            ],
        ),
    );
    let mut verdicts: Vec<&str> = compared
        .lines
        .iter()
        .filter_map(|line| line.rsplit_once('\t').map(|(_, v)| v))
        .collect();
    verdicts.sort();
    assert_eq!(verdicts, ["improved", "regressed"], "{:?}", compared.lines);
}

#[test]
fn a_changed_fixture_digest_makes_only_its_own_rows_not_comparable() {
    let root = root_with_rules("digest", json!({"pass_s_p95": 0.01}), true);
    let rows = || vec![row("a/pass_s_p95", 1.0), row("b/pass_s_p95", 1.0)];
    let base = run_doc_rows("MERCURY", 0.2, 4, rows());
    let mut head = run_doc_rows("MERCURY", 0.2, 4, rows());
    head["fixtures"][0]["digest"] = json!("sha256:changed");
    head["rows"][0]["value"] = json!(1.5);
    head["rows"][1]["value"] = json!(1.5);
    let compared = compare_in(&root, &base, &head);
    assert_eq!(verdict_of(&compared, "a/pass_s_p95"), "not-comparable");
    assert_eq!(verdict_of(&compared, "b/pass_s_p95"), "regressed");
}

#[test]
fn a_harness_major_bump_makes_everything_not_comparable() {
    let root = root_with_rules("harness-major", json!({"pass_s_p95": 0.01}), true);
    let base = run_doc_rows("MERCURY", 0.2, 4, vec![row("pass_s_p95", 1.0)]);
    let mut head = run_doc_rows("MERCURY", 0.2, 4, vec![row("pass_s_p95", 1.5)]);
    head["harness"]["version"] = json!("2.0.0");
    let compared = compare_in(&root, &base, &head);
    assert_eq!(verdict_of(&compared, "pass_s_p95"), "not-comparable");
}

#[test]
fn a_harness_minor_bump_stays_comparable() {
    let root = root_with_rules("harness-minor", json!({"pass_s_p95": 0.01}), true);
    let base = run_doc_rows("MERCURY", 0.2, 4, vec![row("pass_s_p95", 1.0)]);
    let mut head = run_doc_rows("MERCURY", 0.2, 4, vec![row("pass_s_p95", 1.5)]);
    head["harness"]["version"] = json!("1.9.0");
    let compared = compare_in(&root, &base, &head);
    assert_eq!(verdict_of(&compared, "pass_s_p95"), "regressed");
}

#[test]
fn a_changed_cpu_model_or_protocol_makes_runs_not_comparable() {
    let root = root_with_rules("cpu-protocol", json!({"pass_s_p95": 0.01}), true);
    let base = run_doc_rows("MERCURY", 0.2, 4, vec![row("pass_s_p95", 1.0)]);
    let mut cpu = run_doc_rows("MERCURY", 0.2, 4, vec![row("pass_s_p95", 1.5)]);
    cpu["provenance"]["cpuModel"] = json!("m2");
    assert_eq!(
        verdict_of(&compare_in(&root, &base, &cpu), "pass_s_p95"),
        "not-comparable"
    );
    let mut protocol = run_doc_rows("MERCURY", 0.2, 4, vec![row("pass_s_p95", 1.5)]);
    protocol["protocol"]["runs"] = json!(9);
    assert_eq!(
        verdict_of(&compare_in(&root, &base, &protocol), "pass_s_p95"),
        "not-comparable"
    );
}

#[test]
fn rules_that_name_no_quiet_pair_read_time_unarmed_even_when_the_file_says_quiet() {
    let root = scratch("no-pair");
    let suite = libviprs_bench::storage::archive::suite_dir(&root, "pvec.layout");
    std::fs::create_dir_all(&suite).expect("suite dir");
    let mut rules = rules_json("pvec.layout", json!({"pass_s_p95": 0.01}), false);
    rules["aaRuns"] = json!(["a", "b"]);
    write(&suite, "rules.json", &rules);
    let compared = compare_in(
        &root,
        &run_doc("MERCURY", 0.2, &[("pass_s_p95", 1.0)]),
        &run_doc("MERCURY", 0.2, &[("pass_s_p95", 1.5)]),
    );
    assert_eq!(verdict_of(&compared, "pass_s_p95"), "unarmed");
}
