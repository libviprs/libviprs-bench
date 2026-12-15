use serde::{Deserialize, Serialize};

use super::cells::{Backend, Cell, Profile, SEED};
use super::scenarios::{Invariants, Isolation, MetricSpec, Outcome, Warmup};
use super::stats::{self, Summary};

pub const SCHEMA_VERSION: u32 = 2;

pub const FAMILY: &str = "libviprs-storage";

pub const RUNNER: &str = "libviprs-storage";

pub const DOCUMENT_FIELDS: [&str; 15] = [
    "schemaVersion",
    "family",
    "runner",
    "profile",
    "startedAt",
    "finishedAt",
    "runId",
    "startingLoad",
    "measurement",
    "provenance",
    "cells",
    "invariants",
    "modelled",
    "replicate",
    "integrity",
];

pub const CELL_FIELDS: [&str; 35] = [
    "backend",
    "scale",
    "source",
    "cell",
    "scenario",
    "metric",
    "key",
    "unit",
    "direction",
    "isolation",
    "oversubscribed",
    "warmup",
    "discardedWarmup",
    "reps",
    "minReps",
    "outcome",
    "reason",
    "samples",
    "median",
    "min",
    "max",
    "iqr",
    "cov",
    "ci95",
    "ciHalfWidthPct",
    "p95OfSamples",
    "tail",
    "timerSaturated",
    "steadyState",
    "confidence",
    "lowConfidenceReasons",
    "machineLoad",
    "invariants",
    "attested",
    "dirty",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Reps(pub std::collections::BTreeMap<String, u32>);

impl Reps {
    pub fn of(pairs: &[(&str, u32)]) -> Reps {
        Reps(
            pairs
                .iter()
                .map(|(kind, n)| ((*kind).to_string(), *n))
                .collect(),
        )
    }

    pub fn get(&self, kind: &str) -> Option<u32> {
        self.0.get(kind).copied()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntervalSpec {
    pub statistic: String,
    pub method: String,
    pub level: f64,
    pub resamples: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Measurement {
    pub unit: String,
    pub isolation: String,
    pub reps: Reps,
    #[serde(rename = "minReps")]
    pub min_reps: Reps,
    pub seed: String,
    pub clock: String,
    #[serde(rename = "timerTickNs")]
    pub timer_tick_ns: Option<f64>,
    #[serde(rename = "timerCallNs")]
    pub timer_call_ns: Option<f64>,
    #[serde(rename = "minTicksPerSample")]
    pub min_ticks_per_sample: f64,
    pub warmup: Option<WarmupBlock>,
    pub interval: IntervalSpec,
    #[serde(rename = "tieBandPct")]
    pub tie_band_pct: f64,
    #[serde(rename = "covLowConfidence")]
    pub cov_low_confidence: f64,
    #[serde(rename = "freshProcessPerCell")]
    pub fresh_process_per_cell: bool,
    #[serde(rename = "pageCache")]
    pub page_cache: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeasurementSpec {
    pub unit: &'static str,
    pub isolation: &'static str,
    pub reps: Reps,
    pub min_reps: Reps,
    pub seed: u64,
    pub warmup: Option<Warmup>,
    pub page_cache: &'static str,
}

impl Measurement {
    pub fn probed_from(spec: MeasurementSpec) -> Measurement {
        let probe = stats::probe_timer();
        Measurement {
            unit: spec.unit.to_string(),
            isolation: spec.isolation.to_string(),
            reps: spec.reps,
            min_reps: spec.min_reps,
            seed: format!("{:#018x}", spec.seed),
            clock: "std::time::Instant".to_string(),
            timer_tick_ns: Some(probe.tick_ns),
            timer_call_ns: Some(probe.call_ns),
            min_ticks_per_sample: stats::MIN_TICKS_PER_SAMPLE,
            warmup: spec.warmup.map(WarmupBlock::from),
            interval: IntervalSpec {
                statistic: "median".to_string(),
                method: "percentile-bootstrap".to_string(),
                level: stats::BOOTSTRAP_LEVEL,
                resamples: stats::BOOTSTRAP_RESAMPLES,
            },
            tie_band_pct: 3.0,
            cov_low_confidence: stats::COV_LOW_CONFIDENCE,
            fresh_process_per_cell: true,
            page_cache: spec.page_cache.to_string(),
        }
    }

    pub fn probed(profile: Profile) -> Measurement {
        let reps = Reps::of(&[
            ("generate", generate_reps(profile)),
            ("read", read_reps(profile)),
        ]);
        Measurement::probed_from(MeasurementSpec {
            unit: "fresh-process-per-cell",
            isolation: "subprocess-per-cell",
            min_reps: reps.clone(),
            reps,
            seed: SEED,
            warmup: Some(Warmup::ONE_DISCARDED_PASS),
            page_cache: "warm-unknown",
        })
    }
}

pub fn generate_reps(profile: Profile) -> u32 {
    match profile {
        Profile::Ci => 3,
        Profile::Full | Profile::Xl => 7,
    }
}

pub fn read_reps(profile: Profile) -> u32 {
    match profile {
        Profile::Ci => 3,
        Profile::Full | Profile::Xl => 20,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarmupBlock {
    pub policy: String,
    pub passes: u32,
}

impl From<Warmup> for WarmupBlock {
    fn from(w: Warmup) -> WarmupBlock {
        WarmupBlock {
            policy: w.policy.to_string(),
            passes: w.passes,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MachineLoad {
    pub cores: Option<usize>,
    #[serde(rename = "loadAvg1m")]
    pub load_avg_1m: Option<f64>,
    #[serde(rename = "contentionPerCore")]
    pub contention_per_core: Option<f64>,
    pub quiet: Option<bool>,
}

impl MachineLoad {
    pub fn sample() -> MachineLoad {
        let cores = std::thread::available_parallelism().map(|n| n.get()).ok();
        let load = crate::provenance::load_average().map(|la| la.one_min);
        let contention = match (load, cores) {
            (Some(l), Some(c)) if c > 0 => Some(l / c as f64),
            _ => None,
        };
        MachineLoad {
            cores,
            load_avg_1m: load,
            contention_per_core: contention,
            quiet: contention.map(|c| c < 1.0),
        }
    }

    pub fn unknown() -> MachineLoad {
        MachineLoad {
            cores: None,
            load_avg_1m: None,
            contention_per_core: None,
            quiet: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TailBlock {
    pub statistic: String,
    pub value: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InvariantBlock {
    #[serde(rename = "outputBytes")]
    pub output_bytes: Option<u64>,
    #[serde(rename = "allocatedBytes")]
    pub allocated_bytes: Option<u64>,
    #[serde(rename = "filesystemEntries")]
    pub filesystem_entries: Option<u64>,
    pub directories: Option<u64>,
    #[serde(rename = "tilesProduced")]
    pub tiles_produced: Option<u64>,
    #[serde(rename = "artefactDigest")]
    pub artefact_digest: Option<String>,
    #[serde(rename = "rootEntries")]
    pub root_entries: Option<u64>,
    pub leaves: Option<u64>,
    pub requests: Option<u64>,
    #[serde(rename = "requestBytes")]
    pub request_bytes: Option<u64>,
    #[serde(rename = "peakRssMb")]
    pub peak_rss_mb: Option<f64>,
    #[serde(rename = "heapPeakBytes")]
    pub heap_peak_bytes: Option<u64>,
}

impl From<&Invariants> for InvariantBlock {
    fn from(i: &Invariants) -> InvariantBlock {
        InvariantBlock {
            output_bytes: i.output_bytes,
            allocated_bytes: i.allocated_bytes,
            filesystem_entries: i.filesystem_entries,
            directories: i.directories,
            tiles_produced: i.tiles_produced,
            artefact_digest: i.artefact_digest.clone(),
            root_entries: i.root_entries,
            leaves: i.leaves,
            requests: i.requests,
            request_bytes: i.request_bytes,
            peak_rss_mb: None,
            heap_peak_bytes: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocumentCell {
    pub backend: String,
    pub scale: u32,
    pub source: String,
    pub cell: String,
    pub scenario: String,
    pub metric: String,
    pub key: String,
    pub unit: String,
    pub direction: String,
    pub isolation: String,
    pub oversubscribed: Option<bool>,
    pub warmup: Option<WarmupBlock>,
    #[serde(rename = "discardedWarmup")]
    pub discarded_warmup: Vec<f64>,
    pub reps: u32,
    #[serde(rename = "minReps")]
    pub min_reps: u32,
    pub outcome: String,
    pub reason: Option<String>,
    pub samples: Vec<f64>,
    pub median: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub iqr: Option<f64>,
    pub cov: Option<f64>,
    pub ci95: Option<[f64; 2]>,
    #[serde(rename = "ciHalfWidthPct")]
    pub ci_half_width_pct: Option<f64>,
    #[serde(rename = "p95OfSamples")]
    pub p95_of_samples: Option<f64>,
    pub tail: Option<TailBlock>,
    #[serde(rename = "timerSaturated")]
    pub timer_saturated: Option<bool>,
    #[serde(rename = "steadyState")]
    pub steady_state: Option<String>,
    pub confidence: String,
    #[serde(rename = "lowConfidenceReasons")]
    pub low_confidence_reasons: Vec<String>,
    #[serde(rename = "machineLoad")]
    pub machine_load: MachineLoad,
    pub invariants: InvariantBlock,
    pub attested: Option<bool>,
    pub dirty: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellLabels {
    pub backend: String,
    pub scale: u32,
    pub source: String,
    pub cell: String,
}

impl CellLabels {
    pub fn storage(backend: Backend, cell: Cell) -> CellLabels {
        CellLabels {
            backend: backend.as_str().to_string(),
            scale: cell.declared_tiles,
            source: cell.source.as_str().to_string(),
            cell: cell.spec(),
        }
    }
}

pub struct CellReport<'a> {
    pub labels: CellLabels,
    pub scenario: &'a str,
    pub metric: MetricSpec,
    pub isolation: Isolation,
    pub oversubscribed: Option<bool>,
    pub warmup: Option<Warmup>,
    pub discarded_warmup: Vec<f64>,
    pub reps_declared: u32,
    pub min_reps: u32,
    pub samples: Vec<f64>,
    pub outcome: Outcome,
    pub reason: Option<String>,
    pub invariants: InvariantBlock,
    pub machine_load: MachineLoad,
    pub timer: Option<stats::TimerProbe>,
}

impl DocumentCell {
    pub fn from_report(report: CellReport<'_>) -> DocumentCell {
        let summary: Option<Summary> = stats::summarise(&report.samples, SEED);
        let mut reasons: Vec<String> = Vec::new();
        if (report.samples.len() as u32) < report.min_reps {
            reasons.push(format!(
                "fewer than minReps: {} of {}",
                report.samples.len(),
                report.min_reps
            ));
        }
        if let Some(cov) = summary.as_ref().and_then(|s| s.cov)
            && cov > stats::COV_LOW_CONFIDENCE
        {
            reasons.push(format!("cov {cov:.3} above {}", stats::COV_LOW_CONFIDENCE));
        }
        if report.machine_load.quiet != Some(true) {
            reasons.push(match report.machine_load.quiet {
                Some(false) => "machine not quiet".to_string(),
                _ => "machine load unknown".to_string(),
            });
        }
        let timer_saturated = match (summary.as_ref(), report.timer, report.metric.unit) {
            (Some(s), Some(probe), super::scenarios::Unit::Microseconds) => {
                Some(stats::timer_saturated(s.median * 1000.0, probe))
            }
            (Some(s), Some(probe), super::scenarios::Unit::Milliseconds) => {
                Some(stats::timer_saturated(s.median * 1_000_000.0, probe))
            }
            _ => None,
        };
        if timer_saturated == Some(true) {
            reasons.push("timer saturated".to_string());
        }
        let confidence = if reasons.is_empty() { "high" } else { "low" };

        DocumentCell {
            backend: report.labels.backend,
            scale: report.labels.scale,
            source: report.labels.source,
            cell: report.labels.cell,
            scenario: report.scenario.to_string(),
            metric: report.metric.name.to_string(),
            key: format!("{}.{}", report.scenario, report.metric.name),
            unit: report.metric.unit.as_str().to_string(),
            direction: report.metric.direction.as_str().to_string(),
            isolation: report.isolation.as_str().to_string(),
            oversubscribed: report.oversubscribed,
            warmup: report.warmup.map(WarmupBlock::from),
            discarded_warmup: report.discarded_warmup,
            reps: report.reps_declared,
            min_reps: report.min_reps,
            outcome: report.outcome.as_str().to_string(),
            reason: report.reason,
            median: summary.as_ref().map(|s| s.median),
            min: summary.as_ref().map(|s| s.min),
            max: summary.as_ref().map(|s| s.max),
            iqr: summary.as_ref().map(|s| s.iqr),
            cov: summary.as_ref().and_then(|s| s.cov),
            ci95: summary.as_ref().map(|s| [s.ci95.0, s.ci95.1]),
            ci_half_width_pct: summary.as_ref().and_then(|s| s.ci_half_width_pct),
            p95_of_samples: summary.as_ref().map(|s| s.p95_of_samples),
            tail: summary.as_ref().map(|s| TailBlock {
                statistic: s.tail.kind.as_str().to_string(),
                value: s.tail.value,
            }),
            timer_saturated,
            steady_state: None,
            confidence: confidence.to_string(),
            low_confidence_reasons: reasons,
            machine_load: report.machine_load,
            invariants: report.invariants,
            samples: report.samples,
            attested: None,
            dirty: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InvariantEntry {
    pub library: String,
    pub scale: u32,
    pub source: String,
    pub name: String,
    pub value: serde_json::Value,
    pub unit: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Observed,
    Declared,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Observed => "observed",
            Origin::Declared => "declared",
        }
    }

    pub fn is_declared(self) -> bool {
        matches!(self, Origin::Declared)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelledEntry {
    pub library: String,
    pub scale: u32,
    pub name: String,
    pub value: f64,
    pub unit: String,
    pub model: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplicateEstimator {
    pub method: String,
    pub reps: u32,
    pub coverage: f64,
    pub multiplier: f64,
    #[serde(rename = "droppedMetrics")]
    pub dropped_metrics: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Replicate {
    pub cell: String,
    #[serde(rename = "replicateReps")]
    pub replicate_reps: u32,
    #[serde(default)]
    pub estimator: Option<ReplicateEstimator>,
    #[serde(rename = "spreadPct")]
    pub spread_pct: serde_json::Value,
    #[serde(rename = "driftPct", default)]
    pub drift_pct: serde_json::Value,
    #[serde(rename = "residualPct", default)]
    pub residual_pct: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    pub family: String,
    pub runner: String,
    pub profile: String,
    #[serde(rename = "startedAt")]
    pub started_at: String,
    #[serde(rename = "finishedAt")]
    pub finished_at: Option<String>,
    #[serde(rename = "runId")]
    pub run_id: Option<String>,
    #[serde(rename = "startingLoad")]
    pub starting_load: Option<MachineLoad>,
    pub measurement: Measurement,
    pub provenance: Option<serde_json::Value>,
    pub cells: Vec<DocumentCell>,
    pub invariants: Vec<InvariantEntry>,
    pub modelled: Vec<ModelledEntry>,
    pub replicate: Option<Replicate>,
    pub integrity: Option<serde_json::Value>,
}

impl Document {
    pub fn new_for(
        family: &str,
        runner: &str,
        profile: &str,
        started_at: String,
        measurement: Measurement,
    ) -> Document {
        Document {
            schema_version: SCHEMA_VERSION,
            family: family.to_string(),
            runner: runner.to_string(),
            profile: profile.to_string(),
            started_at,
            finished_at: None,
            run_id: None,
            starting_load: None,
            measurement,
            provenance: None,
            cells: Vec::new(),
            invariants: Vec::new(),
            modelled: Vec::new(),
            replicate: None,
            integrity: None,
        }
    }

    pub fn new(profile: Profile, started_at: String) -> Document {
        Document::new_for(
            FAMILY,
            RUNNER,
            profile.label(),
            started_at,
            Measurement::probed(profile),
        )
    }

    pub fn stamp_dirty_from_provenance(&mut self) {
        let Some(provenance) = self.provenance.as_ref() else {
            return;
        };
        let flag = |path: &[&str]| -> bool {
            let mut cursor = provenance;
            for key in path {
                match cursor.get(key) {
                    Some(next) => cursor = next,
                    None => return false,
                }
            }
            cursor.as_bool() == Some(true)
        };
        if !(flag(&["dirty"]) || flag(&["library", "dirty"])) {
            return;
        }
        for cell in &mut self.cells {
            cell.dirty = Some(true);
        }
    }

    pub fn stamp_run_id(&mut self) {
        let Ok(value) = serde_json::to_value(&*self) else {
            return;
        };
        self.run_id = crate::storage::archive::run_id(&value).ok();
    }

    pub fn push(&mut self, cell: DocumentCell) {
        self.cells.push(cell);
    }

    pub fn rebuild_invariant_table(&mut self) {
        let mut out: Vec<InvariantEntry> = Vec::new();
        let mut seen: Vec<(String, u32, String, String)> = Vec::new();
        for cell in &self.cells {
            let inv = &cell.invariants;
            let mut push = |name: &str, value: Option<serde_json::Value>, unit: &str| {
                let Some(value) = value else { return };
                let key = (
                    cell.backend.clone(),
                    cell.scale,
                    cell.source.clone(),
                    name.to_string(),
                );
                if seen.contains(&key) {
                    return;
                }
                seen.push(key);
                out.push(InvariantEntry {
                    library: cell.backend.clone(),
                    scale: cell.scale,
                    source: cell.source.clone(),
                    name: name.to_string(),
                    value,
                    unit: unit.to_string(),
                });
            };
            push("output_bytes", inv.output_bytes.map(Into::into), Unit_BYTES);
            push(
                "allocated_bytes",
                inv.allocated_bytes.map(Into::into),
                Unit_BYTES,
            );
            push(
                "filesystem_entries",
                inv.filesystem_entries.map(Into::into),
                Unit_COUNT,
            );
            push("directories", inv.directories.map(Into::into), Unit_COUNT);
            push(
                "tiles_produced",
                inv.tiles_produced.map(Into::into),
                Unit_COUNT,
            );
            push(
                "artefact_digest",
                inv.artefact_digest.clone().map(serde_json::Value::String),
                "sha256",
            );
            push("root_entries", inv.root_entries.map(Into::into), Unit_COUNT);
            push("leaves", inv.leaves.map(Into::into), Unit_COUNT);
            push("requests", inv.requests.map(Into::into), Unit_COUNT);
            push(
                "request_bytes",
                inv.request_bytes.map(Into::into),
                Unit_BYTES,
            );
        }
        self.invariants = out;
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("the document serialises")
    }
}

#[allow(non_upper_case_globals)]
const Unit_BYTES: &str = "bytes";
#[allow(non_upper_case_globals)]
const Unit_COUNT: &str = "count";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeState {
    pub commit: String,
    pub dirty: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchToolchain {
    pub rustc: String,
    pub cargo: String,
    #[serde(rename = "buildProfile")]
    pub build_profile: String,
    #[serde(rename = "buildFlags")]
    pub build_flags: String,
    pub rustflags: String,
    #[serde(rename = "debugAssertions")]
    pub debug_assertions: bool,
    pub features: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchProvenance {
    #[serde(rename = "hostName")]
    pub host_name: String,
    pub os: String,
    pub arch: String,
    #[serde(rename = "cpuModel")]
    pub cpu_model: String,
    pub ncpu: u32,
    pub kernel: String,
    #[serde(rename = "containerLimits")]
    pub container_limits: serde_json::Value,
    pub emulated: bool,
    pub commit: String,
    pub dirty: bool,
    #[serde(rename = "allowDirty")]
    pub allow_dirty: bool,
    pub library: Option<TreeState>,
    pub pvec: Option<TreeState>,
    pub node: BenchToolchain,
    #[serde(rename = "lockfileHash")]
    pub lockfile_hash: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadSample {
    pub at: Option<String>,
    #[serde(flatten)]
    pub load: MachineLoad,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadSamples {
    pub before: LoadSample,
    pub during: Vec<LoadSample>,
    pub after: LoadSample,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchHarness {
    pub name: String,
    pub version: String,
    pub commit: String,
    pub driver: String,
    #[serde(rename = "queueJob")]
    pub queue_job: Option<String>,
    pub ticket: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchFixture {
    pub id: String,
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchProtocol {
    pub warmups: u32,
    pub runs: u32,
    pub statistic: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchRow {
    pub metric: String,
    pub kind: String,
    pub value: f64,
    pub unit: String,
    pub host: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub samples: Option<Vec<f64>>,
    pub unstable: Option<bool>,
    pub cell: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchRun {
    pub schema: String,
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    pub family: String,
    pub suite: String,
    pub role: String,
    #[serde(rename = "startedAt")]
    pub started_at: String,
    #[serde(rename = "finishedAt")]
    pub finished_at: Option<String>,
    pub provenance: BenchProvenance,
    pub load: LoadSamples,
    pub harness: BenchHarness,
    pub fixtures: Vec<BenchFixture>,
    #[serde(rename = "corpusLockDigest")]
    pub corpus_lock_digest: Option<String>,
    pub protocol: BenchProtocol,
    pub rows: Vec<BenchRow>,
}
