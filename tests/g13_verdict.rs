use libviprs_bench::storage::verdict::{
    ArmedLines, Direction, Kind, Metric, Point, Rules, Verdict, armed_lines, pair_shift, verdict,
};
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
struct Case {
    name: String,
    metric: Metric,
    rules: Rules,
    base: Point,
    head: Point,
    expect: Verdict,
}

#[derive(Deserialize)]
struct Cases {
    cases: Vec<Case>,
}

fn cases() -> Vec<Case> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/g13_verdict_cases.json");
    let text = std::fs::read_to_string(path).expect("g13_verdict_cases.json is missing");
    serde_json::from_str::<Cases>(&text)
        .expect("g13_verdict_cases.json does not parse")
        .cases
}

#[test]
fn every_case_in_the_shared_file_gets_its_answer() {
    let mut wrong = Vec::new();
    for case in cases() {
        let got = verdict(&case.rules, &case.metric, &case.base, &case.head);
        if got != case.expect {
            wrong.push(format!(
                "{}: wanted {:?}, got {:?}",
                case.name, case.expect, got
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_shared_file_has_a_case_for_every_answer_and_both_directions() {
    let all = cases();
    for answer in [
        Verdict::Regressed,
        Verdict::Improved,
        Verdict::WithinNoise,
        Verdict::Unarmed,
        Verdict::NotComparable,
        Verdict::NotTaken,
    ] {
        assert!(
            all.iter().any(|c| c.expect == answer),
            "no case answers {answer:?}"
        );
    }
    for direction in [Direction::Lower, Direction::Higher, Direction::Exact] {
        assert!(
            all.iter().any(|c| c.metric.direction == direction),
            "no case has a {direction:?} metric"
        );
    }
    for kind in [Kind::Time, Kind::Peak, Kind::Bytes, Kind::Count] {
        assert!(
            all.iter().any(|c| c.metric.kind == kind),
            "no case has a {kind:?} metric"
        );
    }
}

#[test]
fn a_higher_is_better_metric_that_went_up_reads_improved() {
    let case = cases()
        .into_iter()
        .find(|c| c.metric.direction == Direction::Higher && c.expect == Verdict::Improved)
        .expect("no higher-is-better improved case");
    assert_eq!(
        verdict(&case.rules, &case.metric, &case.base, &case.head),
        Verdict::Improved
    );
    assert!(case.head.value > case.base.value);
}

#[test]
fn the_rules_round_trip_through_json() {
    let case = cases().into_iter().next().expect("no cases");
    let text = serde_json::to_string(&case.rules).expect("rules serialise");
    let back: Rules = serde_json::from_str(&text).expect("rules read back");
    assert_eq!(back, case.rules);
}

fn shifted_pair() -> (Vec<f64>, Vec<f64>) {
    let first: Vec<f64> = (1..=20).map(|i| 100.0 + f64::from(i)).collect();
    let second: Vec<f64> = first.iter().map(|v| v * 1.2).collect();
    (first, second)
}

#[test]
fn a_pair_where_one_run_sits_above_its_twin_on_every_case_is_refused_with_the_share() {
    let (first, second) = shifted_pair();
    let message = pair_shift(&first, &second).expect_err("a whole-run shift must be refused");
    assert!(message.contains("100%"), "{message}");
    assert!(message.contains("20"), "{message}");
}

#[test]
fn the_refusal_names_the_share_when_it_is_not_every_case() {
    let (first, mut second) = shifted_pair();
    second[0] = first[0] * 0.9;
    let message = pair_shift(&first, &second).expect_err("19 of 20 on one side is a shift");
    assert!(message.contains("95%"), "{message}");
}

#[test]
fn a_pair_that_scatters_on_both_sides_is_a_source_of_margins() {
    let first: Vec<f64> = (1..=20).map(|i| 100.0 + f64::from(i)).collect();
    let second: Vec<f64> = first
        .iter()
        .enumerate()
        .map(|(i, v)| if i % 2 == 0 { v * 1.02 } else { v * 0.98 })
        .collect();
    assert_eq!(pair_shift(&first, &second), Ok(()));
}

#[test]
fn a_pair_of_different_length_is_refused() {
    assert!(pair_shift(&[1.0, 2.0, 3.0], &[1.0, 2.0]).is_err());
    assert!(pair_shift(&[], &[]).is_err());
}

fn rules_with(spread: &[(&str, f64)], quiet: bool) -> Rules {
    let cases = cases();
    let mut rules = cases[0].rules.clone();
    rules.spread = spread.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    rules.aa_quiet = quiet;
    rules
}

fn metric(name: &str, direction: Direction, kind: Kind) -> Metric {
    Metric {
        name: name.to_string(),
        direction,
        kind,
    }
}

#[test]
fn the_five_percent_line_is_armed_when_resolve_times_spread_fits_under_it() {
    let rules = rules_with(&[("a", 0.01), ("b", 0.02), ("c", 0.06), ("d", 0.40)], true);
    let time = |name| metric(name, Direction::Lower, Kind::Time);
    assert_eq!(
        armed_lines(&rules, &time("a")),
        ArmedLines {
            regression: true,
            gain: true
        }
    );
    assert_eq!(
        armed_lines(&rules, &time("b")),
        ArmedLines {
            regression: false,
            gain: true
        }
    );
    assert_eq!(
        armed_lines(&rules, &time("c")),
        ArmedLines {
            regression: false,
            gain: false
        }
    );
    assert_eq!(
        armed_lines(&rules, &time("d")),
        ArmedLines {
            regression: false,
            gain: false
        }
    );
}

#[test]
fn no_spread_arms_neither_line_and_a_loud_pair_arms_neither_line() {
    let time = metric("a", Direction::Lower, Kind::Time);
    let none = rules_with(&[], true);
    assert_eq!(
        armed_lines(&none, &time),
        ArmedLines {
            regression: false,
            gain: false
        }
    );
    let loud = rules_with(&[("a", 0.001)], false);
    assert_eq!(
        armed_lines(&loud, &time),
        ArmedLines {
            regression: false,
            gain: false
        }
    );
}

#[test]
fn exact_metrics_have_both_lines_armed_without_a_spread() {
    let rules = rules_with(&[], false);
    let bytes = metric("b", Direction::Lower, Kind::Bytes);
    assert_eq!(
        armed_lines(&rules, &bytes),
        ArmedLines {
            regression: true,
            gain: true
        }
    );
}
