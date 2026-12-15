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
    let taken = |point: &Point| point.value.filter(|v| v.is_finite());
    let (Some(before), Some(after)) = (taken(base), taken(head)) else {
        return Verdict::NotTaken;
    };
    if base.era != head.era {
        return Verdict::NotComparable;
    }
    let timed = matches!(metric.kind, Kind::Time | Kind::Peak);
    let mut threshold = 0.0;
    if timed {
        let Some(spread) = rules.spread.get(&metric.name) else {
            return Verdict::Unarmed;
        };
        if !(base.quiet && head.quiet && rules.aa_quiet) {
            return Verdict::Unarmed;
        }
        threshold = rules.adopt.max_regression.max(rules.adopt.resolve * spread);
    }
    if before == after {
        return Verdict::WithinNoise;
    }
    if metric.direction == Direction::Exact {
        return Verdict::Regressed;
    }
    if timed && before <= 0.0 {
        return Verdict::NotComparable;
    }
    let change = if timed {
        (after - before) / before
    } else {
        after - before
    };
    let worse = match metric.direction {
        Direction::Lower => change,
        Direction::Higher | Direction::Exact => -change,
    };
    if worse > threshold {
        Verdict::Regressed
    } else if worse < -threshold {
        Verdict::Improved
    } else {
        Verdict::WithinNoise
    }
}

pub fn armed_lines(rules: &Rules, metric: &Metric) -> ArmedLines {
    if !matches!(metric.kind, Kind::Time | Kind::Peak) {
        return ArmedLines {
            regression: true,
            gain: true,
        };
    }
    let Some(spread) = rules.spread.get(&metric.name).filter(|_| rules.aa_quiet) else {
        return ArmedLines {
            regression: false,
            gain: false,
        };
    };
    let margin = rules.adopt.resolve * spread;
    ArmedLines {
        regression: margin <= rules.adopt.max_regression,
        gain: margin <= rules.adopt.primary_gain,
    }
}

pub fn pair_shift(first: &[f64], second: &[f64]) -> Result<(), String> {
    if first.len() != second.len() || first.is_empty() {
        return Err(format!(
            "the pair has {} and {} cases, so it cannot be compared case by case",
            first.len(),
            second.len()
        ));
    }
    let above = first.iter().zip(second).filter(|(a, b)| b > a).count();
    let below = first.iter().zip(second).filter(|(a, b)| b < a).count();
    let (one_side, side) = if above >= below {
        (above, "above")
    } else {
        (below, "below")
    };
    let cases = first.len();
    if cases >= 5 && one_side * 10 >= cases * 9 {
        return Err(format!(
            "{}% of {} cases sit {} their twin in the second run, a shift of the whole run and not noise, so this pair cannot write margins",
            (one_side * 100 + cases / 2) / cases,
            cases,
            side
        ));
    }
    Ok(())
}

pub fn rules_from_pvec_toml(
    suite: &str,
    metrics: &[&str],
    toml: &str,
    source: &str,
) -> Result<Rules, String> {
    let mut table = "";
    let mut adopt: BTreeMap<&str, &str> = BTreeMap::new();
    let mut spread = BTreeMap::new();
    for line in toml.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            table = name;
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("not a key and a value: {line}"))?;
        let key = key.trim().trim_matches('"');
        let value = value.split('#').next().unwrap_or("").trim();
        match table {
            "adopt" => {
                adopt.insert(key, value);
            }
            "spread" if metrics.contains(&key) => {
                let number: f64 = value
                    .parse()
                    .map_err(|_| format!("spread of {key} is not a number: {value}"))?;
                spread.insert(key.to_string(), number);
            }
            _ => {}
        }
    }
    let number = |key: &str| -> Result<f64, String> {
        adopt
            .get(key)
            .ok_or_else(|| format!("[adopt] has no {key}"))?
            .parse()
            .map_err(|_| format!("[adopt] {key} is not a number"))
    };
    let hard = adopt
        .get("hard")
        .ok_or("[adopt] has no hard")?
        .trim_matches(|c| c == '[' || c == ']')
        .split(',')
        .map(|name| name.trim().trim_matches('"').to_string())
        .filter(|name| !name.is_empty())
        .collect();
    Ok(Rules {
        schema: RULES_SCHEMA.to_string(),
        schema_version: 1,
        suite: suite.to_string(),
        source: source.to_string(),
        adopt: Adopt {
            primary_gain: number("primary_gain")?,
            max_regression: number("max_regression")?,
            resolve: number("resolve")?,
            hard,
        },
        spread,
        aa_runs: Vec::new(),
        aa_quiet: false,
    })
}
