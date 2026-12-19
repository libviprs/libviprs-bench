use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::sha256::sha256_hex;
use crate::storage::integrity::{self, CanonicalError, Digests};
use crate::storage::verdict::{Adopt, Metric, Point, RULES_SCHEMA, Rules, Verdict, verdict};

pub const ARCHIVE_ROOT: &str = "archive";
pub const ARCHIVE_DIR: &str = "archive/storage";
pub const INDEX_FILE: &str = "index.json";
const MAX_TIME_LOAD: f64 = 2.0;

pub fn is_bench_run(doc: &Value) -> bool {
    non_empty_str(doc, "family") == Some("bench-run")
}

fn sanitized(name: &str) -> String {
    let leaf: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    if leaf.is_empty() {
        "unknown".to_string()
    } else {
        leaf
    }
}

pub fn dir_for_family(family: &str) -> PathBuf {
    Path::new(ARCHIVE_ROOT).join(sanitized(
        family.strip_prefix("libviprs-").unwrap_or(family),
    ))
}

pub fn suite_dir(archive_root: &Path, suite: &str) -> PathBuf {
    archive_root.join(sanitized(suite))
}

pub fn dir_for_document(doc: &Value) -> PathBuf {
    if is_bench_run(doc) {
        return suite_dir(
            Path::new(ARCHIVE_ROOT),
            non_empty_str(doc, "suite").unwrap_or("unknown"),
        );
    }
    dir_for_family(non_empty_str(doc, "family").unwrap_or("unknown"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub detail: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "REFUSED[{}]: {}", self.code, self.detail)
    }
}

fn refuse(code: &'static str, detail: impl Into<String>) -> Refusal {
    Refusal {
        code,
        detail: detail.into(),
    }
}

fn at<'a>(doc: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cursor = doc;
    for segment in path.split('.') {
        cursor = cursor.get(segment)?;
    }
    Some(cursor)
}

fn non_empty_str<'a>(doc: &'a Value, path: &str) -> Option<&'a str> {
    at(doc, path)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeHost {
    pub name: String,
    pub arch: String,
}

fn default_time_hosts() -> Vec<TimeHost> {
    vec![TimeHost {
        name: "MERCURY".to_string(),
        arch: "aarch64".to_string(),
    }]
}

pub fn time_hosts(root: &Path) -> Result<Vec<TimeHost>, ArchiveError> {
    let path = root.join("hosts.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(default_time_hosts()),
        Err(err) => {
            return Err(ArchiveError::Rules {
                path,
                detail: err.to_string(),
            });
        }
    };
    let bad = |detail: String| ArchiveError::Rules {
        path: path.clone(),
        detail,
    };
    let value: Value = serde_json::from_str(&text).map_err(|e| bad(format!("not JSON: {e}")))?;
    if value.get("schema").and_then(Value::as_str) != Some("libviprs-bench.hosts") {
        return Err(bad("schema is not libviprs-bench.hosts".to_string()));
    }
    let listed = value
        .get("time")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| bad("time has to list at least one host".to_string()))?;
    listed
        .iter()
        .enumerate()
        .map(|(i, host)| {
            let field = |key: &str| non_empty_str(host, key).map(str::to_string);
            match (field("name"), field("arch")) {
                (Some(name), Some(arch)) => Ok(TimeHost { name, arch }),
                _ => Err(bad(format!("time[{i}] needs a non-empty name and arch"))),
            }
        })
        .collect()
}

pub fn admit(doc: &Value) -> Vec<Refusal> {
    admit_with(doc, &default_time_hosts())
}

pub fn admit_with(doc: &Value, time_hosts: &[TimeHost]) -> Vec<Refusal> {
    let mut refusals = Vec::new();
    check_emulation(doc, &mut refusals);
    check_host_and_arch(doc, &mut refusals);
    check_source_trees(doc, &mut refusals);
    check_build(doc, &mut refusals);
    if is_bench_run(doc) {
        check_bench_run(doc, time_hosts, &mut refusals);
        return refusals;
    }
    check_filesystem(doc, &mut refusals);
    check_invocation_and_reps(doc, &mut refusals);
    check_cells(doc, &mut refusals);
    check_profile_walk(doc, &mut refusals);
    refusals
}

pub fn admit_text(text: &str) -> Result<Vec<Refusal>, CanonicalError> {
    admit_text_with(text, &default_time_hosts())
}

pub fn admit_text_with(
    text: &str,
    time_hosts: &[TimeHost],
) -> Result<Vec<Refusal>, CanonicalError> {
    let value = integrity::parse_document(text)?;
    let mut refusals = admit_with(&value, time_hosts);
    refusals.extend(integrity_refusals(&value));
    Ok(refusals)
}

fn check_emulation(doc: &Value, refusals: &mut Vec<Refusal>) {
    match at(doc, "provenance.emulated") {
        Some(Value::Bool(false)) => {}
        Some(Value::Bool(true)) => refusals.push(refuse(
            "emulated",
            format!(
                "the run was instruction-translated, and its timings describe the translator \
                 as much as the code ({})",
                emulation_evidence_line(doc)
            ),
        )),
        Some(Value::String(s)) => refusals.push(refuse(
            "emulated",
            format!(
                "the probe answered {s:?} rather than observing either way, so nothing in \
                 this document can settle whether its numbers were translated ({})",
                emulation_evidence_line(doc)
            ),
        )),
        other => refusals.push(refuse(
            "emulated",
            format!(
                "provenance.emulated is {}, so this document records no platform at all, \
                 which is the defect docs/pmtiles-benchmarks.md has",
                describe(other)
            ),
        )),
    }
}

fn check_host_and_arch(doc: &Value, refusals: &mut Vec<Refusal>) {
    for field in ["os", "arch", "cpuModel"] {
        let path = format!("provenance.{field}");
        if non_empty_str(doc, &path).is_none() {
            refusals.push(refuse(
                "host-arch",
                format!(
                    "{path} is {}, so the archive cannot tell this machine's numbers from any other's",
                    describe(at(doc, &path))
                ),
            ));
        }
    }
}

fn emulation_evidence_line(doc: &Value) -> String {
    let Some(Value::Array(items)) = at(doc, "provenance.emulationEvidence") else {
        return "no evidence recorded".to_string();
    };
    let named: Vec<String> = items
        .iter()
        .map(|e| {
            format!(
                "{}={}",
                e.get("source").and_then(|v| v.as_str()).unwrap_or("?"),
                e.get("verdict").and_then(|v| v.as_str()).unwrap_or("?")
            )
        })
        .collect();
    if named.is_empty() {
        "no evidence recorded".to_string()
    } else {
        format!("evidence: {}", named.join(", "))
    }
}

fn subject_tree(doc: &Value) -> &'static str {
    let pvec_suite =
        is_bench_run(doc) && non_empty_str(doc, "suite").is_some_and(|s| s.starts_with("pvec."));
    if pvec_suite {
        "provenance.pvec"
    } else {
        "provenance.library"
    }
}

fn check_source_trees(doc: &Value, refusals: &mut Vec<Refusal>) {
    let subject = subject_tree(doc);
    let subject_label = if subject == "provenance.library" {
        "the measured library"
    } else {
        "the measured pvec tree"
    };
    let mut trees = vec![("the harness", "provenance"), (subject_label, subject)];
    if subject != "provenance.library"
        && at(doc, "provenance.library").is_some_and(|t| !t.is_null())
    {
        trees.push(("the measured library", "provenance.library"));
    }
    let mut any_dirty = false;
    for (label, base) in &trees {
        let commit_path = format!("{base}.commit");
        let dirty_path = format!("{base}.dirty");
        if non_empty_str(doc, &commit_path).is_none() {
            refusals.push(refuse(
                "commit",
                format!(
                    "{commit_path} is {} for {label}, so this run cannot be tied to a source \
                     tree. A linked git worktree bind-mounted into a container, a tree read \
                     through a share that trips git's safe.directory check, and a git-less \
                     tarball all produce exactly this, and all three are fixed from the \
                     environment rather than by relaxing the rule",
                    describe(at(doc, &commit_path))
                ),
            ));
        }
        match at(doc, &dirty_path) {
            Some(Value::Bool(dirty)) => any_dirty |= *dirty,
            other => refusals.push(refuse(
                "dirty",
                format!(
                    "{dirty_path} is {} for {label}; a missing dirty flag is not a clean tree",
                    describe(other)
                ),
            )),
        }
    }

    if !any_dirty {
        return;
    }
    let allowed = at(doc, "provenance.allowDirty")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !allowed {
        refusals.push(refuse(
            "dirty-not-allowed",
            "a tree is dirty and provenance.allowDirty is not true, so these numbers describe \
             a source state that exists on exactly one machine and cannot be recovered",
        ));
        return;
    }
    let unstamped: Vec<String> = cells(doc)
        .iter()
        .enumerate()
        .filter(|(_, cell)| cell.get("dirty").and_then(Value::as_bool) != Some(true))
        .map(|(i, cell)| cell_name(i, cell))
        .collect();
    if !unstamped.is_empty() {
        refusals.push(refuse(
            "dirty-not-stamped",
            format!(
                "provenance.allowDirty is true but {} of {} cells do not carry dirty: true \
                 ({}), so a reader quoting one cell would not know",
                unstamped.len(),
                cells(doc).len(),
                unstamped.join(", ")
            ),
        ));
    }
}

fn check_build(doc: &Value, refusals: &mut Vec<Refusal>) {
    match at(doc, "provenance.node.debugAssertions") {
        Some(Value::Bool(false)) => {}
        Some(Value::Bool(true)) => refusals.push(refuse(
            "debug-build",
            "debug assertions are on, so every bounds check and overflow check in the engine \
             is in the measurement and the numbers are of a build nobody ships",
        )),
        other => refusals.push(refuse(
            "debug-build",
            format!(
                "provenance.node.debugAssertions is {}, so this document does not say whether \
                 it measured a release build",
                describe(other)
            ),
        )),
    }
    match non_empty_str(doc, "provenance.node.buildProfile") {
        Some("release") => {}
        Some(other) => refusals.push(refuse(
            "debug-build",
            format!("the build profile is {other:?} and only release is measurable"),
        )),
        None => refusals.push(refuse(
            "debug-build",
            "provenance.node.buildProfile is absent, so the document does not say what it \
             measured",
        )),
    }
    if let Some(flags) = at(doc, "provenance.node.rustflags").and_then(|v| v.as_str()) {
        for forbidden in ["-C instrument-coverage", "-Cinstrument-coverage", "-Z"] {
            if flags.contains(forbidden) {
                refusals.push(refuse(
                    "perturbing-rustflags",
                    format!(
                        "RUSTFLAGS carries {forbidden:?} ({flags:?}), which changes the code \
                         being timed"
                    ),
                ));
            }
        }
    }
}

fn check_filesystem(doc: &Value, refusals: &mut Vec<Refusal>) {
    let Some(fs_type) = non_empty_str(doc, "provenance.filesystem.fsType") else {
        refusals.push(refuse(
            "filesystem",
            format!(
                "provenance.filesystem.fsType is {}, so this document does not say what the \
                 scratch directory was on, and overlayfs, a virtiofs bind mount and a real \
                 ext4 are three different benchmarks",
                describe(at(doc, "provenance.filesystem.fsType"))
            ),
        ));
        return;
    };
    if non_empty_str(doc, "provenance.filesystem.scratchDir").is_none() {
        refusals.push(refuse(
            "filesystem",
            "provenance.filesystem.scratchDir is absent, so the fsType above describes a \
             directory nobody can name",
        ));
    }
    if fs_type == "tmpfs"
        && at(doc, "provenance.filesystem.declaredTmpfs").and_then(Value::as_bool) != Some(true)
    {
        refusals.push(refuse(
            "tmpfs",
            "the scratch directory is on tmpfs and the profile does not declare it; tmpfs is \
             RAM with a filesystem interface, so these numbers are a memcpy benchmark wearing \
             a storage benchmark's labels",
        ));
    }
}

fn check_invocation_and_reps(doc: &Value, refusals: &mut Vec<Refusal>) {
    let Some(invocation) = at(doc, "provenance.invocation") else {
        refusals.push(refuse(
            "invocation",
            "provenance.invocation is absent, so nothing records what was asked for and the \
             numbers cannot be reproduced even on this machine",
        ));
        return;
    };
    for field in ["argv", "command", "cwd", "resolved"] {
        if invocation.get(field).map(Value::is_null).unwrap_or(true) {
            refusals.push(refuse(
                "invocation",
                format!("provenance.invocation.{field} is absent"),
            ));
        }
    }

    match at(doc, "provenance.invocation.resolved.scenarios") {
        Some(Value::Array(items)) if !items.is_empty() => {
            if items.iter().any(|i| i.as_str() == Some("all")) {
                refusals.push(refuse(
                    "scenarios-unresolved",
                    "resolved.scenarios still says \"all\"; \"all\" means a different set of \
                     scenarios on every day the suite grows, so two runs that both say it are \
                     not comparable",
                ));
            }
        }
        other => refusals.push(refuse(
            "scenarios-unresolved",
            format!(
                "resolved.scenarios is {}, so the document does not record which scenarios \
                 the defaults expanded to",
                describe(other)
            ),
        )),
    }

    let resolved = at(doc, "provenance.invocation.resolved.reps");
    let declared = at(doc, "measurement.reps");
    match (resolved, declared) {
        (Some(r), Some(d)) if r == d => {}
        (Some(r), Some(d)) => refusals.push(refuse(
            "reps-disagree",
            format!(
                "the invocation resolved to {r} repetitions but the measurement block \
                 declares {d}; a document that cannot agree with itself about how many \
                 times it measured is not one to average in"
            ),
        )),
        (r, d) => refusals.push(refuse(
            "reps-disagree",
            format!(
                "resolved.reps is {} and measurement.reps is {}, so there is nothing to \
                 check the cells against",
                describe(r),
                describe(d)
            ),
        )),
    }

    let short: Vec<String> = cells(doc)
        .iter()
        .enumerate()
        .filter_map(|(i, cell)| {
            let reps = cell.get("reps").and_then(Value::as_u64)?;
            let floor = cell.get("minReps").and_then(Value::as_u64)?;
            (reps < floor).then(|| {
                format!(
                    "{} took {reps} repetitions and declares a floor of {floor}",
                    cell_name(i, cell)
                )
            })
        })
        .collect();
    if !short.is_empty() {
        refusals.push(refuse("reps-disagree", short.join("; ")));
    }
}

fn check_bench_run(doc: &Value, time_hosts: &[TimeHost], refusals: &mut Vec<Refusal>) {
    let run_roles = [
        "aa-1",
        "aa-2",
        "baseline",
        "candidate",
        "release",
        "history",
    ];
    let legacy = at(doc, "legacy").and_then(Value::as_bool) == Some(true);
    let row_kinds = ["time", "count", "bytes", "peak"];
    for path in [
        "suite",
        "startedAt",
        "provenance.hostName",
        "provenance.kernel",
        "provenance.node.rustc",
        "provenance.node.cargo",
        "provenance.lockfileHash",
        "harness.name",
        "harness.version",
        "harness.commit",
        "harness.driver",
        "protocol.statistic",
    ] {
        if non_empty_str(doc, path).is_none() {
            refusals.push(refuse(
                "bench-run-field",
                format!("{path} is {}", describe(at(doc, path))),
            ));
        }
    }
    for path in [
        "provenance.ncpu",
        "provenance.containerLimits",
        "provenance.node.features",
        "protocol.warmups",
        "protocol.runs",
        "load.before",
        "load.during",
        "load.after",
    ] {
        if !legacy && at(doc, path).is_none_or(Value::is_null) {
            refusals.push(refuse(
                "bench-run-field",
                format!("{path} is {}", describe(at(doc, path))),
            ));
        }
    }
    if non_empty_str(doc, "role").is_none_or(|role| !run_roles.contains(&role)) {
        refusals.push(refuse(
            "bench-run-field",
            format!(
                "role is {}, and it has to be one of {}",
                describe(at(doc, "role")),
                run_roles.join(", ")
            ),
        ));
    }

    match at(doc, "fixtures") {
        Some(Value::Array(items)) if !items.is_empty() => {
            for (i, fixture) in items.iter().enumerate() {
                for field in ["id", "digest"] {
                    if non_empty_str(fixture, field).is_none() {
                        refusals.push(refuse(
                            "bench-run-field",
                            format!("fixtures[{i}].{field} is {}", describe(fixture.get(field))),
                        ));
                    }
                }
            }
        }
        other => refusals.push(refuse(
            "bench-run-field",
            format!("fixtures is {}", describe(other)),
        )),
    }

    let rows = match at(doc, "rows") {
        Some(Value::Array(items)) if !items.is_empty() => items.as_slice(),
        other => {
            refusals.push(refuse(
                "bench-run-field",
                format!("rows is {}", describe(other)),
            ));
            return;
        }
    };
    let host_name = non_empty_str(doc, "provenance.hostName").unwrap_or("");
    let mut time_rows = 0;
    let mut foreign_time_hosts = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        for field in ["metric", "unit"] {
            if non_empty_str(row, field).is_none() {
                refusals.push(refuse(
                    "bench-run-field",
                    format!("rows[{i}].{field} is {}", describe(row.get(field))),
                ));
            }
        }
        if row.get("value").is_none_or(|v| !v.is_number()) {
            refusals.push(refuse(
                "bench-run-field",
                format!("rows[{i}].value is {}", describe(row.get("value"))),
            ));
        }
        let host = non_empty_str(row, "host");
        if host.is_none() {
            refusals.push(refuse(
                "row-host",
                format!(
                    "rows[{i}].host is {}, so this number does not say which machine it came from",
                    describe(row.get("host"))
                ),
            ));
        }
        match non_empty_str(row, "kind") {
            Some("time") => {
                time_rows += 1;
                if let Some(host) = host.filter(|h| {
                    !h.eq_ignore_ascii_case(host_name)
                        || !time_hosts.iter().any(|t| t.name.eq_ignore_ascii_case(h))
                }) {
                    foreign_time_hosts.push(format!("rows[{i}] on {host}"));
                }
            }
            Some(kind) if row_kinds.contains(&kind) => {}
            _ => refusals.push(refuse(
                "row-kind",
                format!(
                    "rows[{i}].kind is {}, and it has to be one of {}",
                    describe(row.get("kind")),
                    row_kinds.join(", ")
                ),
            )),
        }
    }
    if legacy {
        for path in ["source.repo", "source.path"] {
            if non_empty_str(doc, path).is_none() {
                refusals.push(refuse(
                    "bench-run-field",
                    format!("{path} is {}", describe(at(doc, path))),
                ));
            }
        }
        let commit = non_empty_str(doc, "source.commit");
        if !commit.is_some_and(|c| c.len() == 40 && c.bytes().all(|b| b.is_ascii_hexdigit())) {
            refusals.push(refuse(
                "bench-run-field",
                format!(
                    "source.commit is {}, so this row does not trace to a commit in its source repo",
                    describe(at(doc, "source.commit"))
                ),
            ));
        }
        match at(doc, "disturbed") {
            Some(Value::Bool(true)) => {
                if matches!(non_empty_str(doc, "role"), Some("baseline" | "release")) {
                    refusals.push(refuse(
                        "disturbed-baseline",
                        "a disturbed run is history, never a baseline and never a source of margins",
                    ));
                }
            }
            Some(Value::Bool(false)) => {}
            other => refusals.push(refuse(
                "bench-run-field",
                format!("disturbed is {}", describe(other)),
            )),
        }
        return;
    }
    if time_rows == 0 {
        return;
    }
    let run_host = time_hosts
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(host_name));
    let run_arch = non_empty_str(doc, "provenance.arch").unwrap_or("");
    let arch_mismatch = run_host.filter(|t| !t.arch.eq_ignore_ascii_case(run_arch));
    if !foreign_time_hosts.is_empty() || run_host.is_none() || arch_mismatch.is_some() {
        let listed: Vec<&str> = time_hosts.iter().map(|t| t.name.as_str()).collect();
        let mut reasons = foreign_time_hosts;
        if let Some(t) = arch_mismatch {
            reasons.push(format!(
                "the run says {run_arch:?} and {} is listed as {:?}",
                t.name, t.arch
            ));
        }
        refusals.push(refuse(
            "time-host",
            format!(
                "a time row is only admitted from {} (the run's host is {host_name:?}; {})",
                listed.join(", "),
                reasons.join(", ")
            ),
        ));
    }
    if non_empty_str(doc, "harness.queueJob").is_none() {
        refusals.push(refuse(
            "time-queue-job",
            format!(
                "harness.queueJob is {}, so nothing says this pass held the bench queue",
                describe(at(doc, "harness.queueJob"))
            ),
        ));
    }
    let samples: Vec<Option<f64>> = ["load.before", "load.after"]
        .iter()
        .map(|path| at(doc, path))
        .chain(match at(doc, "load.during") {
            Some(Value::Array(items)) if !items.is_empty() => items.iter().map(Some).collect(),
            _ => vec![None],
        })
        .map(|load| {
            load.and_then(|l| l.get("loadAvg1m"))
                .and_then(Value::as_f64)
        })
        .collect();
    if samples.iter().any(Option::is_none) {
        refusals.push(refuse(
            "time-load",
            "a load sample has no loadAvg1m, so the pass cannot be shown to have stayed at or under 2",
        ));
    } else if let Some(worst) = samples
        .iter()
        .flatten()
        .copied()
        .filter(|l| *l > MAX_TIME_LOAD)
        .reduce(f64::max)
    {
        refusals.push(refuse(
            "time-load",
            format!("a load sample reached {worst}, above {MAX_TIME_LOAD}; a pass that ran this hot is thrown away"),
        ));
    }
}

fn check_cells(doc: &Value, refusals: &mut Vec<Refusal>) {
    let cells = cells(doc);
    if cells.is_empty() {
        refusals.push(refuse(
            "no-cells",
            "the document has no cells; an empty reading is a refusal, not a result",
        ));
        return;
    }
    for (i, cell) in cells.iter().enumerate() {
        let outcome = cell.get("outcome").and_then(|v| v.as_str()).unwrap_or("");
        if outcome == "ok" {
            if cell.get("attested").and_then(Value::as_bool) != Some(true) {
                refusals.push(refuse(
                    "unattested-cell",
                    format!(
                        "{} claims outcome ok and attested is {}; an ok cell that was never \
                         observed to have produced the artefact it names is a label, not a \
                         measurement",
                        cell_name(i, cell),
                        describe(cell.get("attested"))
                    ),
                ));
            }
        } else if non_empty_str(cell, "reason").is_none() {
            refusals.push(refuse(
                "outcome-without-reason",
                format!(
                    "{} has outcome {outcome:?} and no reason",
                    cell_name(i, cell)
                ),
            ));
        }
    }
}

fn check_profile_walk(doc: &Value, refusals: &mut Vec<Refusal>) {
    use crate::storage::cells::{Cell, Profile, coordinates};
    let Some(profile) = doc
        .get("profile")
        .and_then(Value::as_str)
        .and_then(Profile::parse)
    else {
        return;
    };
    for (i, cell) in cells(doc).iter().enumerate() {
        if cell.get("metric").and_then(Value::as_str) != Some("requests_declared") {
            continue;
        }
        let (Some(spec), Some(found)) = (
            cell.get("cell")
                .and_then(Value::as_str)
                .and_then(Cell::parse),
            cell.get("median").and_then(Value::as_f64),
        ) else {
            continue;
        };
        let Some(plan) = spec.plan() else { continue };
        let expected = profile.read_samples().min(coordinates(&plan).len()) as f64 + 1.0;
        if (found - expected).abs() > f64::EPSILON {
            refusals.push(refuse(
                "profile-walk-mismatch",
                format!(
                    "{} declares {found} requests but the document says profile {:?}, which \
                     walks {expected}; the label and the coordinates came from different \
                     profiles",
                    cell_name(i, cell),
                    profile.label()
                ),
            ));
        }
    }
}

fn integrity_refusals(raw: &Value) -> Vec<Refusal> {
    if raw.get("integrity").is_none_or(Value::is_null) {
        return Vec::new();
    }
    match integrity::verify(raw) {
        Ok(report) if report.ok() => Vec::new(),
        Ok(report) => report
            .lines()
            .into_iter()
            .map(|line| refuse("integrity", line))
            .collect(),
        Err(err) => vec![refuse(
            "integrity",
            format!("the document cannot be canonicalised, so it cannot be digested: {err}"),
        )],
    }
}

fn cells(doc: &Value) -> &[Value] {
    match doc.get("cells") {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

fn cell_name(index: usize, cell: &Value) -> String {
    let backend = cell.get("backend").and_then(|v| v.as_str());
    let scenario = cell.get("scenario").and_then(|v| v.as_str());
    let scale = cell.get("scale").and_then(Value::as_u64);
    match (backend, scenario, scale) {
        (Some(b), Some(s), Some(n)) => format!("cell[{index}] {b}/{s}@{n}"),
        (Some(b), Some(s), None) => format!("cell[{index}] {b}/{s}"),
        _ => format!("cell[{index}]"),
    }
}

fn describe(value: Option<&Value>) -> String {
    match value {
        None => "absent".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(v) => v.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunIdError {
    Missing(&'static str),
}

impl std::fmt::Display for RunIdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunIdError::Missing(path) => write!(
                f,
                "{path} is absent, and a run id derived around a missing field would collide \
                 with every other run missing it"
            ),
        }
    }
}

impl std::error::Error for RunIdError {}

pub fn run_id(doc: &Value) -> Result<String, RunIdError> {
    let started_at = non_empty_str(doc, "startedAt").ok_or(RunIdError::Missing("startedAt"))?;
    let commit_path: &'static str = match subject_tree(doc) {
        "provenance.pvec" => "provenance.pvec.commit",
        _ => "provenance.library.commit",
    };
    let commit = non_empty_str(doc, commit_path).ok_or(RunIdError::Missing(commit_path))?;
    let source = non_empty_str(doc, "source.path")
        .filter(|_| at(doc, "legacy").and_then(Value::as_bool) == Some(true))
        .map(|path| {
            let keyed = match non_empty_str(doc, "source.platform") {
                Some(platform) => format!("{path}\0{platform}"),
                None => path.to_string(),
            };
            format!("-{}", &sha256_hex(keyed.as_bytes())[..8])
        })
        .unwrap_or_default();
    Ok(format!(
        "{}-{}-{}{source}",
        compact_timestamp(started_at),
        commit,
        host8(doc)
    ))
}

fn compact_timestamp(iso: &str) -> String {
    let without_fraction = match iso.split_once('.') {
        Some((head, tail)) => {
            let suffix = if tail.ends_with('Z') { "Z" } else { "" };
            format!("{head}{suffix}")
        }
        None => iso.to_string(),
    };
    without_fraction
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn host8(doc: &Value) -> String {
    let emulated = match at(doc, "provenance.emulated") {
        Some(v) => v.to_string(),
        None => "absent".to_string(),
    };
    let parts = [
        non_empty_str(doc, "provenance.os").unwrap_or("unknown"),
        non_empty_str(doc, "provenance.arch").unwrap_or("unknown"),
        non_empty_str(doc, "provenance.cpuModel").unwrap_or("unknown"),
        non_empty_str(doc, "provenance.node.rustc").unwrap_or("unknown"),
        non_empty_str(doc, "provenance.filesystem.fsType").unwrap_or("unknown"),
        &emulated,
    ];
    let joined = parts.join("\0");
    sha256_hex(joined.as_bytes())[..8].to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub text: String,
    pub digests: Digests,
}

pub fn seal_text(text: &str) -> Result<Sealed, CanonicalError> {
    seal(&integrity::parse_document(text)?)
}

pub fn seal(doc: &Value) -> Result<Sealed, CanonicalError> {
    let digests = integrity::compute_digests(doc)?;
    let mut map: Map<String, Value> = match doc {
        Value::Object(m) => m.clone(),
        _ => Map::new(),
    };
    map.insert(
        "combinedAt".to_string(),
        json!(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
    );
    map.insert(
        "integrity".to_string(),
        serde_json::to_value(&digests).expect("Digests is four strings and always serialises"),
    );
    let sealed = Value::Object(map);
    let body = serde_json::to_string_pretty(&sealed).map_err(|err| CanonicalError::Malformed {
        detail: err.to_string(),
    })?;
    Ok(Sealed {
        text: format!("{body}\n"),
        digests,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
    pub run_id: String,
    pub path: PathBuf,
    pub document_digest: String,
    pub written: bool,
}

#[derive(Debug)]
pub enum ArchiveError {
    Refused(Vec<Refusal>),
    RunId(RunIdError),
    Canonical(CanonicalError),
    Collision {
        run_id: String,
        existing: String,
        incoming: String,
    },
    Io(std::io::Error),
    Rules {
        path: PathBuf,
        detail: String,
    },
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArchiveError::Refused(refusals) => {
                writeln!(
                    f,
                    "the document was refused for {} reasons:",
                    refusals.len()
                )?;
                for r in refusals {
                    writeln!(f, "  {r}")?;
                }
                Ok(())
            }
            ArchiveError::RunId(e) => write!(f, "the run id could not be derived: {e}"),
            ArchiveError::Canonical(e) => write!(f, "{e}"),
            ArchiveError::Collision {
                run_id,
                existing,
                incoming,
            } => write!(
                f,
                "{run_id} is already archived with document digest {existing} and this \
                 document digests to {incoming}; two different runs derived the same id, which \
                 means the id is missing a field that distinguishes them"
            ),
            ArchiveError::Io(e) => write!(f, "{e}"),
            ArchiveError::Rules { path, detail } => write!(f, "{}: {detail}", path.display()),
        }
    }
}

impl std::error::Error for ArchiveError {}

impl From<std::io::Error> for ArchiveError {
    fn from(e: std::io::Error) -> Self {
        ArchiveError::Io(e)
    }
}

pub fn archive_text(text: &str, root: &Path) -> Result<ArchiveEntry, ArchiveError> {
    let refusals = admit_text_with(text, &time_hosts(root)?).map_err(ArchiveError::Canonical)?;
    if !refusals.is_empty() {
        return Err(ArchiveError::Refused(refusals));
    }
    let value = integrity::parse_document(text).map_err(ArchiveError::Canonical)?;
    let run_id = run_id(&value).map_err(ArchiveError::RunId)?;
    let sealed = seal(&value).map_err(ArchiveError::Canonical)?;

    std::fs::create_dir_all(root)?;
    let path = root.join(format!("{run_id}.json"));

    if path.exists() {
        let existing = integrity::parse_document(&std::fs::read_to_string(&path)?)
            .map_err(ArchiveError::Canonical)?;
        let existing_digest = existing
            .get("integrity")
            .and_then(|i| i.get("document"))
            .and_then(|d| d.as_str())
            .unwrap_or("")
            .to_string();
        if existing_digest == sealed.digests.document {
            update_index(root, &run_id, &sealed.digests.document, &value)?;
            return Ok(ArchiveEntry {
                run_id,
                path,
                document_digest: sealed.digests.document,
                written: false,
            });
        }
        return Err(ArchiveError::Collision {
            run_id,
            existing: existing_digest,
            incoming: sealed.digests.document,
        });
    }

    write_atomically(&path, &sealed.text)?;
    update_index(root, &run_id, &sealed.digests.document, &value)?;

    Ok(ArchiveEntry {
        run_id,
        path,
        document_digest: sealed.digests.document,
        written: true,
    })
}

pub fn record_refusal(
    doc: &Value,
    archive_root: &Path,
    refusals: &[Refusal],
) -> Result<Option<PathBuf>, ArchiveError> {
    let Ok(id) = run_id(doc) else {
        return Ok(None);
    };
    let mut codes: Vec<&str> = refusals.iter().map(|r| r.code).collect();
    let mut seen = BTreeSet::new();
    codes.retain(|code| seen.insert(*code));
    let entry = json!({
        "runId": id,
        "startedAt": non_empty_str(doc, "startedAt").unwrap_or(""),
        "hostName": non_empty_str(doc, "provenance.hostName").unwrap_or(""),
        "class": codes.first().copied().unwrap_or("refused"),
        "reason": refusals
            .iter()
            .map(|r| format!("{}: {}", r.code, r.detail))
            .collect::<Vec<_>>()
            .join("; "),
        "codes": codes,
    });

    let dir = suite_dir(
        archive_root,
        non_empty_str(doc, "suite").unwrap_or("unknown"),
    );
    let path = dir.join("refused.json");
    let mut file = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<Value>(&text).map_err(|e| ArchiveError::Rules {
            path: path.clone(),
            detail: e.to_string(),
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({
            "schema": "refused",
            "schemaVersion": 1,
            "suite": non_empty_str(doc, "suite").unwrap_or("unknown"),
            "refused": [],
        }),
        Err(e) => return Err(e.into()),
    };
    let list = file
        .get_mut("refused")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| ArchiveError::Rules {
            path: path.clone(),
            detail: "refused is not a list".to_string(),
        })?;
    list.retain(|item| item.get("runId") != Some(&entry["runId"]));
    list.push(entry);
    list.sort_by(|a, b| {
        let key = |v: &Value| {
            v.get("runId")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| {
                    format!(
                        "~{}",
                        v.pointer("/source/path")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                    )
                })
        };
        key(a).cmp(&key(b))
    });

    std::fs::create_dir_all(&dir)?;
    let body = serde_json::to_string_pretty(&file)
        .map_err(|e| ArchiveError::Io(std::io::Error::other(e)))?;
    write_atomically(&path, &format!("{body}\n"))?;
    Ok(Some(path))
}

pub fn archive(doc: &Value, root: &Path) -> Result<ArchiveEntry, ArchiveError> {
    let text =
        serde_json::to_string(doc).map_err(|e| ArchiveError::Io(std::io::Error::other(e)))?;
    archive_text(&text, root)
}

pub fn write_atomically(path: &Path, text: &str) -> Result<(), ArchiveError> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp = path.with_extension(format!("tmp-{}-{nonce}", std::process::id()));
    std::fs::write(&temp, text)?;
    match std::fs::rename(&temp, path) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = std::fs::remove_file(&temp);
            Err(ArchiveError::Io(err))
        }
    }
}

fn update_index(
    root: &Path,
    run_id: &str,
    document_digest: &str,
    doc: &Value,
) -> Result<(), ArchiveError> {
    let index_path = root.join(INDEX_FILE);
    let mut rows = read_index(root)?;
    if rows
        .iter()
        .any(|row| row.get("runId").and_then(|v| v.as_str()) == Some(run_id))
    {
        return Ok(());
    }
    let mut row = json!({
        "runId": run_id,
        "documentDigest": document_digest,
        "startedAt": at(doc, "startedAt").cloned().unwrap_or(Value::Null),
        "libraryCommit": at(doc, "provenance.library.commit").cloned().unwrap_or(Value::Null),
        "emulated": at(doc, "provenance.emulated").cloned().unwrap_or(Value::Null),
        "fsType": at(doc, "provenance.filesystem.fsType").cloned().unwrap_or(Value::Null),
        "file": format!("{run_id}.json"),
    });
    if is_bench_run(doc) {
        for (key, path) in [
            ("suite", "suite"),
            ("role", "role"),
            ("hostName", "provenance.hostName"),
        ] {
            row[key] = at(doc, path).cloned().unwrap_or(Value::Null);
        }
        if at(doc, "legacy").and_then(Value::as_bool) == Some(true) {
            row["legacy"] = json!(true);
            row["disturbed"] = at(doc, "disturbed").cloned().unwrap_or(Value::Null);
        }
    }
    rows.push(row);
    rows.sort_by(|a, b| {
        a.get("runId")
            .and_then(|v| v.as_str())
            .cmp(&b.get("runId").and_then(|v| v.as_str()))
    });
    let body = serde_json::to_string_pretty(&rows)
        .map_err(|e| ArchiveError::Io(std::io::Error::other(e)))?;
    write_atomically(&index_path, &format!("{body}\n"))?;
    Ok(())
}

pub fn read_index(root: &Path) -> Result<Vec<Value>, ArchiveError> {
    let index_path = root.join(INDEX_FILE);
    if !index_path.exists() {
        return Ok(Vec::new());
    }
    serde_json::from_str(&std::fs::read_to_string(&index_path)?)
        .map_err(|e| ArchiveError::Io(std::io::Error::other(e)))
}

pub fn list_suites(archive_root: &Path) -> Result<Vec<Value>, ArchiveError> {
    let mut dirs: Vec<PathBuf> = match std::fs::read_dir(archive_root) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| path.join(INDEX_FILE).is_file())
            .collect(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(err.into()),
    };
    dirs.sort();
    dirs.into_iter()
        .map(|dir| {
            let rows = read_index(&dir)?;
            let latest = rows
                .iter()
                .filter_map(|row| row.get("startedAt").and_then(Value::as_str))
                .max()
                .map_or(Value::Null, |latest| json!(latest));
            Ok(json!({
                "suite": dir.file_name().map(|n| n.to_string_lossy().to_string()),
                "runs": rows.len(),
                "latest": latest,
            }))
        })
        .collect()
}

pub fn archive_run_text(text: &str, archive_root: &Path) -> Result<ArchiveEntry, ArchiveError> {
    let value = integrity::parse_document(text).map_err(ArchiveError::Canonical)?;
    let dir = suite_dir(
        archive_root,
        non_empty_str(&value, "suite").unwrap_or("unknown"),
    );
    let entry = archive_text(text, &dir)?;
    let names: Vec<Value> = list_suites(archive_root)?
        .into_iter()
        .map(|row| json!({"suite": row["suite"]}))
        .collect();
    let body = serde_json::to_string_pretty(&names)
        .map_err(|e| ArchiveError::Io(std::io::Error::other(e)))?;
    write_atomically(&archive_root.join(INDEX_FILE), &format!("{body}\n"))?;
    Ok(entry)
}

pub fn read_rules(archive_root: &Path, suite: &str) -> Result<Rules, ArchiveError> {
    let path = suite_dir(archive_root, suite).join("rules.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Rules {
                schema: RULES_SCHEMA.to_string(),
                schema_version: 1,
                suite: suite.to_string(),
                source: "none".to_string(),
                adopt: Adopt {
                    primary_gain: 0.0,
                    max_regression: 0.0,
                    resolve: 0.0,
                    hard: Vec::new(),
                },
                spread: Default::default(),
                aa_runs: Vec::new(),
                aa_quiet: false,
            });
        }
        Err(err) => return Err(err.into()),
    };
    let refuse = |detail: String| ArchiveError::Rules {
        path: path.clone(),
        detail,
    };
    let rules: Rules =
        serde_json::from_str(&text).map_err(|err| refuse(format!("is not a rules file: {err}")))?;
    if rules.schema != RULES_SCHEMA || rules.schema_version != 1 {
        return Err(refuse(format!(
            "is {} version {}, not {RULES_SCHEMA} version 1",
            rules.schema, rules.schema_version
        )));
    }
    if rules.suite != suite {
        return Err(refuse(format!(
            "is the rules file of suite {}, not of {suite}",
            rules.suite
        )));
    }
    Ok(rules)
}

fn series(doc: &Value) -> BTreeMap<String, &Value> {
    let mut found = BTreeMap::new();
    for row in doc
        .get("rows")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(metric) = row.get("metric").and_then(Value::as_str) else {
            continue;
        };
        let key = match row.get("cell").filter(|cell| !cell.is_null()) {
            Some(cell) => format!(
                "{metric} {}",
                integrity::canonical_json(cell).unwrap_or_else(|_| cell.to_string())
            ),
            None => metric.to_string(),
        };
        found.entry(key).or_insert(row);
    }
    found
}

fn run_point(doc: &Value, row: Option<&Value>) -> Point {
    let value = row.and_then(|row| row.get("value")).and_then(Value::as_f64);
    let load = doc.get("load");
    let samples: Vec<&Value> = load
        .and_then(|l| l.get("before"))
        .into_iter()
        .chain(
            load.and_then(|l| l.get("during"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten(),
        )
        .chain(load.and_then(|l| l.get("after")))
        .collect();
    let calm = |sample: &&Value| {
        sample
            .get("loadAvg1m")
            .and_then(Value::as_f64)
            .is_some_and(|load| load <= MAX_TIME_LOAD)
    };
    let provenance = doc.get("provenance");
    let text = |name: &str| {
        provenance
            .and_then(|p| p.get(name))
            .and_then(Value::as_str)
            .unwrap_or("unknown")
    };
    let protocol = |name: &str| {
        doc.get("protocol")
            .and_then(|p| p.get(name))
            .map_or_else(|| "unknown".to_string(), Value::to_string)
    };
    let harness_major = doc
        .get("harness")
        .and_then(|h| h.get("version"))
        .and_then(Value::as_str)
        .and_then(|version| version.split('.').next())
        .unwrap_or("unknown");
    let suite = doc.get("suite").and_then(Value::as_str).unwrap_or("");
    let fixtures: Vec<&Value> = doc
        .get("fixtures")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .collect();
    let cell = row.and_then(|row| row.get("cell"));
    let wanted = cell
        .and_then(|cell| cell.get("cell").or_else(|| cell.get("fixture")))
        .and_then(Value::as_str)
        .or_else(|| {
            row.and_then(|row| row.get("metric"))
                .and_then(Value::as_str)
                .and_then(|metric| metric.split('/').next())
        });
    let digest_of = |fixture: &Value| {
        fixture
            .get("digest")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string()
    };
    let chosen = fixtures.iter().find(|fixture| {
        let id = fixture.get("id").and_then(Value::as_str).unwrap_or("");
        let local = id.strip_prefix(&format!("{suite}/")).unwrap_or(id);
        Some(local) == wanted
    });
    let fixture_digest = match chosen {
        Some(fixture) => digest_of(fixture),
        None => {
            let mut all: Vec<String> = fixtures.iter().map(|f| digest_of(f)).collect();
            all.sort();
            all.join(",")
        }
    };
    Point {
        value,
        quiet: !samples.is_empty() && samples.iter().all(calm),
        era: [
            text("hostName").to_string(),
            text("arch").to_string(),
            text("cpuModel").to_string(),
            harness_major.to_string(),
            protocol("warmups"),
            protocol("runs"),
            protocol("statistic"),
            fixture_digest,
        ]
        .join("|"),
    }
}

pub fn compare_runs(
    rules: &Rules,
    metrics: &[Metric],
    base: &Value,
    head: &Value,
) -> Vec<(String, Verdict)> {
    let (before, after) = (series(base), series(head));
    let keys: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    keys.into_iter()
        .filter_map(|key| {
            let (base_row, head_row) = (before.get(key).copied(), after.get(key).copied());
            let name = base_row
                .or(head_row)?
                .get("metric")?
                .as_str()?
                .rsplit('/')
                .next()?;
            let metric = metrics.iter().find(|metric| metric.name == name)?;
            let verdict = verdict(
                rules,
                metric,
                &run_point(base, base_row),
                &run_point(head, head_row),
            );
            Some((key.clone(), verdict))
        })
        .collect()
}
