use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Lower,
    Higher,
    Exact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Time,
    Peak,
    Bytes,
    Count,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metric {
    pub name: String,
    pub direction: Direction,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub value: Option<f64>,
    pub quiet: bool,
    pub era: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Adopt {
    pub primary_gain: f64,
    pub max_regression: f64,
    pub resolve: f64,
    pub hard: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    pub schema: String,
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    pub suite: String,
    pub source: String,
    pub adopt: Adopt,
    pub spread: BTreeMap<String, f64>,
    #[serde(rename = "aaRuns")]
    pub aa_runs: Vec<String>,
    #[serde(rename = "aaQuiet")]
    pub aa_quiet: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Regressed,
    Improved,
    WithinNoise,
    Unarmed,
    NotComparable,
    NotTaken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArmedLines {
    pub regression: bool,
    pub gain: bool,
}

pub const RULES_SCHEMA: &str = "libviprs-bench.rules";

pub fn verdict(rules: &Rules, metric: &Metric, base: &Point, head: &Point) -> Verdict {
    let _ = (rules, metric, base, head);
    unimplemented!("G1.3 verdict")
}

pub fn armed_lines(rules: &Rules, metric: &Metric) -> ArmedLines {
    let _ = (rules, metric);
    unimplemented!("G1.3 armed lines")
}

pub fn pair_shift(first: &[f64], second: &[f64]) -> Result<(), String> {
    let _ = (first, second);
    unimplemented!("G1.3 pair check")
}

pub fn rules_from_pvec_toml(
    suite: &str,
    metrics: &[&str],
    toml: &str,
    source: &str,
) -> Result<Rules, String> {
    let _ = (suite, metrics, toml, source);
    unimplemented!("G1.3 rules from rules.toml")
}
