use std::path::Path;
use std::time::{Duration, Instant};

use super::super::cells::{Backend, Profile};
use super::super::document::read_reps;
use super::counting::{CountingFactory, Request};
use super::{
    Direction, Invariants, Isolation, MetricSpec, ReaderFactory, RepFacts, Scenario,
    ScenarioContext, ScenarioRun, Series, Skip, TileReader, Unit, Warmup,
};
use libviprs::planner::TileCoord;
use libviprs::pmtiles::directory::deserialize_entries;
use libviprs::pmtiles::header::HEADER_BYTES;
use libviprs::pmtiles::reader::MAX_DIRECTORY_BYTES;
use libviprs::pmtiles::{FileRangeReader, Header, RangeReader};

pub const COLD_PHASES: [&str; 6] = [
    "open_file",
    "open_header",
    "open_root_fetch",
    "open_root_inflate",
    "open_root_decode",
    "open_lookup",
];

pub const RECONCILIATION_ALLOWANCE_PCT: f64 = 25.0;

pub const MIN_RECONCILABLE_ROOT_ENTRIES: u64 = 1_000;

#[derive(Debug, Clone)]
pub struct OpenObservation {
    pub requests: Vec<Request>,
    pub root_entries: u64,
    pub tile_data_offset: u64,
    pub tile_data_length: u64,
}

impl OpenObservation {
    pub fn request_count(&self) -> u64 {
        self.requests.len() as u64
    }

    pub fn bytes(&self) -> u64 {
        self.requests.iter().map(|r| r.len as u64).sum()
    }

    pub fn tile_section_requests(&self) -> Vec<Request> {
        let end = self.tile_data_offset + self.tile_data_length;
        self.requests
            .iter()
            .copied()
            .filter(|r| r.offset < end && r.end() > self.tile_data_offset)
            .collect()
    }
}

pub fn observe(readers: &CountingFactory) -> Result<OpenObservation, String> {
    let reader = readers.fresh_counting()?;
    let (offset, length) = reader.tile_data_range();
    Ok(OpenObservation {
        requests: reader.open_requests().to_vec(),
        root_entries: reader.root_entries(),
        tile_data_offset: offset,
        tile_data_length: length,
    })
}

pub fn observe_with_lookup(
    readers: &CountingFactory,
    coord: TileCoord,
) -> Result<(OpenObservation, Vec<Request>), String> {
    let reader = readers.fresh_counting()?;
    let (offset, length) = reader.tile_data_range();
    let observation = OpenObservation {
        requests: reader.open_requests().to_vec(),
        root_entries: reader.root_entries(),
        tile_data_offset: offset,
        tile_data_length: length,
    };
    let (looked, lookup) = reader.counted(|r| r.tile(coord));
    looked?;
    Ok((observation, lookup))
}

#[derive(Debug, Clone, Copy)]
pub struct SplitSample {
    pub phases: [Duration; 6],
}

impl SplitSample {
    pub fn total(&self) -> Duration {
        self.phases.iter().copied().sum()
    }
}

#[derive(Debug, Clone)]
pub struct SplitPass {
    pub samples: Vec<SplitSample>,
    pub combined: Vec<Duration>,
    pub root_entries: u64,
}

impl SplitPass {
    pub fn by_phase(&self) -> Vec<Vec<Duration>> {
        (0..COLD_PHASES.len())
            .map(|index| self.samples.iter().map(|s| s.phases[index]).collect())
            .collect()
    }

    pub fn totals(&self) -> Vec<Duration> {
        self.samples.iter().map(SplitSample::total).collect()
    }
}

pub fn split_pass(
    archive: &Path,
    readers: &dyn ReaderFactory,
    coords: &[TileCoord],
    root_entries: u64,
) -> Result<SplitPass, String> {
    let mut samples = Vec::with_capacity(coords.len());
    let mut combined = Vec::with_capacity(coords.len());

    for coord in coords {
        let at = Instant::now();
        let source = FileRangeReader::open(archive)
            .map_err(|e| format!("the archive does not open: {e}"))?;
        std::hint::black_box(
            source
                .size()
                .map_err(|e| format!("the archive has no size: {e}"))?,
        );
        let open = at.elapsed();

        let at = Instant::now();
        let header = Header::decode(
            &source
                .read_range(0, HEADER_BYTES)
                .map_err(|e| format!("the header cannot be read: {e}"))?,
        )
        .map_err(|e| format!("the header does not decode: {e}"))?;
        let header_time = at.elapsed();

        let at = Instant::now();
        let raw = source
            .read_range(
                header.root_offset,
                usize::try_from(header.root_length)
                    .map_err(|_| "the root length does not fit a usize".to_string())?,
            )
            .map_err(|e| format!("the root cannot be read: {e}"))?;
        let fetch = at.elapsed();

        let at = Instant::now();
        let plain = header
            .internal_compression
            .decompress(&raw, MAX_DIRECTORY_BYTES)
            .map_err(|e| format!("the root does not inflate: {e}"))?;
        let inflate = at.elapsed();

        let at = Instant::now();
        let entries = std::hint::black_box(
            deserialize_entries(&plain).map_err(|e| format!("the root does not decode: {e}"))?,
        );
        let decode = at.elapsed();
        if entries.is_empty() {
            return Err("a root of no entries is not a root".to_string());
        }

        let reader = readers.fresh()?;
        let at = Instant::now();
        std::hint::black_box(reader.tile(*coord)?);
        let lookup = at.elapsed();

        samples.push(SplitSample {
            phases: [open, header_time, fetch, inflate, decode, lookup],
        });

        let at = Instant::now();
        let whole = readers.fresh()?;
        std::hint::black_box(whole.tile(*coord)?);
        combined.push(at.elapsed());
    }

    Ok(SplitPass {
        samples,
        combined,
        root_entries,
    })
}

pub fn reconciliation_is_meaningful(root_entries: u64) -> Result<(), String> {
    if root_entries >= MIN_RECONCILABLE_ROOT_ENTRIES {
        return Ok(());
    }
    Err(format!(
        "a root of {root_entries} entries is under the {MIN_RECONCILABLE_ROOT_ENTRIES} this check \
         needs: the whole open there is a few microseconds, per-iteration overhead is a fifth of \
         it, and the split drifts -24% on arm64 and -34% on x86_64 with nothing wrong with it"
    ))
}

pub fn drift_pct(split_us: f64, combined_us: f64) -> f64 {
    (split_us - combined_us) / combined_us * 100.0
}

pub fn reconciles(split_us: f64, combined_us: f64) -> bool {
    drift_pct(split_us, combined_us).abs() <= RECONCILIATION_ALLOWANCE_PCT
}

pub struct Open;

pub const OPEN_US: MetricSpec = MetricSpec {
    name: "p50",
    unit: Unit::Microseconds,
    direction: Direction::LowerIsBetter,
};

impl Scenario for Open {
    fn name(&self) -> String {
        "open".to_string()
    }

    fn isolation(&self) -> Isolation {
        Isolation::ProcessPerRep
    }

    fn warmup(&self) -> Option<Warmup> {
        None
    }

    fn reps(&self, profile: Profile) -> u32 {
        read_reps(profile)
    }

    fn primary(&self) -> MetricSpec {
        OPEN_US
    }

    fn run(&self, ctx: &ScenarioContext<'_>, reps: u32) -> Result<ScenarioRun, Skip> {
        let mut samples = Vec::new();
        let mut facts = Vec::new();
        for _ in 0..reps.max(1) {
            let at = Instant::now();
            let reader = ctx.readers.fresh().map_err(Skip::failed)?;
            let micros = at.elapsed().as_secs_f64() * 1e6;
            std::hint::black_box(&reader);
            samples.push(micros);

            let mut invariants = Invariants::default();
            if ctx.backend == Backend::PmTiles
                && let Some(archive) = ctx.artefact
            {
                let counting = CountingFactory::new(archive);
                let seen = observe(&counting).map_err(Skip::failed)?;
                invariants.requests = Some(seen.request_count());
                invariants.request_bytes = Some(seen.bytes());
                invariants.root_entries = Some(seen.root_entries);
                if !seen.tile_section_requests().is_empty() {
                    return Err(Skip::failed(format!(
                        "the open fetched {} range(s) from the tile data section, so it is not an \
                         index-only open",
                        seen.tile_section_requests().len()
                    )));
                }
            }
            facts.push(RepFacts {
                invariants,
                scratch: None,
            });
        }

        Ok(ScenarioRun {
            series: vec![Series {
                metric: OPEN_US,
                samples,
            }],
            reps: facts,
            discarded_warmup: Vec::new(),
            peak_rss_bytes: None,
            heap_peak_bytes: None,
        })
    }
}

pub struct FirstLookup;

impl Scenario for FirstLookup {
    fn name(&self) -> String {
        "first_lookup".to_string()
    }

    fn isolation(&self) -> Isolation {
        Isolation::ProcessPerRep
    }

    fn warmup(&self) -> Option<Warmup> {
        None
    }

    fn reps(&self, profile: Profile) -> u32 {
        read_reps(profile)
    }

    fn primary(&self) -> MetricSpec {
        OPEN_US
    }

    fn run(&self, ctx: &ScenarioContext<'_>, reps: u32) -> Result<ScenarioRun, Skip> {
        let Some(coord) = ctx.coords.root_addressed else {
            return Err(Skip::skipped("the cell has no root-addressed coordinate"));
        };
        let mut samples = Vec::new();
        for _ in 0..reps.max(1) {
            let at = Instant::now();
            let reader = ctx.readers.fresh().map_err(Skip::failed)?;
            let tile = reader.tile(coord).map_err(Skip::failed)?;
            samples.push(at.elapsed().as_secs_f64() * 1e6);
            std::hint::black_box(tile);
        }
        Ok(ScenarioRun {
            series: vec![Series {
                metric: OPEN_US,
                samples,
            }],
            reps: vec![RepFacts::default(); reps.max(1) as usize],
            discarded_warmup: Vec::new(),
            peak_rss_bytes: None,
            heap_peak_bytes: None,
        })
    }
}
