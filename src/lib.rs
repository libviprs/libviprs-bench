//! Shared utilities for libviprs benchmarks.
//!
//! Provides test raster generation, metric collection, and reporting
//! infrastructure used by both criterion benchmarks and standalone
//! profiling binaries.

use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use libviprs::streaming::BudgetPolicy;
use libviprs::{
    CollectingObserver, EngineBuilder, EngineConfig, EngineEvent, EngineKind, FsSink, Layout,
    PixelFormat, PyramidPlan, PyramidPlanner, Raster, RasterStripSource, TileFormat,
};
use serde::{Deserialize, Serialize};

pub mod cross_version_store;
pub mod emulation;
/// Monolithic against streaming against mapreduce, with repetitions and an
/// archivable document (issue #75).
pub mod engines;
pub mod family;
pub mod flame;
pub mod format;
/// How to read `git status` run twice, shared with `build.rs` by `include!`.
pub mod git_trap;
pub mod harness;
pub mod pin_check;
pub mod provenance;
#[cfg(feature = "pvec")]
pub mod pvec_fixtures;
/// SHA-256 over `sha2`, shared with `build.rs` by `include!`.
pub mod sha256;
/// PMTiles against a directory tree, with repetitions (issue #65).
pub mod storage;
pub mod version_id;
pub mod version_matrix;

/// Current on-disk schema version for [`BenchmarkSnapshot`] /
/// [`RunMetrics`]. Bump whenever a field is renamed or its meaning
/// changes so [`load_history`] can migrate older files forward. History
/// written before this field existed deserializes as `0` (via
/// `#[serde(default)]`) and is normalized on load.
///
/// Schema 3 added [`BenchmarkSnapshot::family`] (issue #64). Every snapshot
/// written before it was a libvips comparison run, because that was the only
/// run this crate could produce, so the migration stamps those
/// [`LEGACY_SNAPSHOT_FAMILY`] rather than leaving them unlabelled — an
/// unlabelled snapshot is exactly what lets two families' histories merge by
/// accident.
pub const CURRENT_SCHEMA_VERSION: u32 = 3;

/// The family every pre-schema-3 snapshot is migrated to. History written
/// before families existed came out of the one benchmark this crate had, which
/// was the libvips comparison.
pub const LEGACY_SNAPSHOT_FAMILY: &str = "vips";

/// The single tile codec used on **both** sides of the cross-engine
/// comparison. The libviprs engines encode their tiles in this format via
/// [`FsSink`], and libvips `dzsave` is invoked with the matching `--suffix`,
/// so the codec is never a hidden variable between the two engines (issue
/// #153). Keep [`BENCH_TILE_FORMAT`] and [`BENCH_TILE_SUFFIX`] in lockstep.
pub const BENCH_TILE_FORMAT: TileFormat = TileFormat::Png;
/// dzsave `--suffix` (and file extension) matching [`BENCH_TILE_FORMAT`].
pub const BENCH_TILE_SUFFIX: &str = ".png";

/// A tile format and the suffix its files are written under, as one value.
///
/// [`BENCH_TILE_FORMAT`] and [`BENCH_TILE_SUFFIX`] stay what the engines and vips
/// families share, on purpose (#153): changing them moves the PNG baseline both
/// sides are compared against. The `format` family has to write a pyramid in some
/// other codec *beside* that baseline, so the codec is a parameter of the writer
/// and [`TileCodec::BENCH`] is the default value of it (#124).
///
/// The suffix is derived from the format's own extension rather than typed next
/// to it, so a file called `.jpeg` cannot hold PNG bytes by an edit to one half.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileCodec {
    pub format: TileFormat,
    pub suffix: &'static str,
}

impl TileCodec {
    /// The codec the engines and vips families share.
    pub const BENCH: TileCodec = TileCodec {
        format: BENCH_TILE_FORMAT,
        suffix: BENCH_TILE_SUFFIX,
    };
    pub const PNG: TileCodec = TileCodec {
        format: TileFormat::Png,
        suffix: ".png",
    };
    pub const WEBP_LOSSLESS: TileCodec = TileCodec {
        format: TileFormat::Webp,
        suffix: ".webp",
    };

    /// JPEG at `quality` (1 to 100).
    pub fn jpeg(quality: u8) -> TileCodec {
        TileCodec::new(TileFormat::Jpeg { quality })
    }

    /// A codec for any format, with its suffix taken from the format.
    pub fn new(format: TileFormat) -> TileCodec {
        // `&'static str` keeps the type `Copy` and usable in a const.
        let suffix: &'static str = match format {
            TileFormat::Png => ".png",
            TileFormat::Jpeg { .. } => ".jpeg",
            TileFormat::Webp => ".webp",
            // Unencoded tiles are not a codec this crate benchmarks, and
            // `tests/vips_ffi.rs` guards this file against writing them.
            other => panic!("{other:?} is not a benchmarked tile codec"),
        };
        TileCodec { format, suffix }
    }
}

/// The one sentence that says what the measured pipeline does with its tiles.
///
/// The README and the site article disagreed about this: the README said every
/// engine writes PNG tiles to a real on-disk sink, and the benchmark article on
/// libviprs.org said the engines collect tiles in memory and that no tile is
/// ever encoded at all. The code settles it — [`BENCH_TILE_FORMAT`] is
/// [`TileFormat::Png`], every timed libviprs cell runs through an [`FsSink`]
/// rooted in a real temp directory, and both libvips paths (`vips dzsave` and
/// the in-process `vips_dzsave`) are handed the matching
/// [`BENCH_TILE_SUFFIX`] — so the README was right and the article is stale
/// prose from before issue #153 put both sides on the same codec.
///
/// It lives here, once, so the prose has a single source. `tests/encoding_claim.rs`
/// proves the sentence against a real run and then asserts every document this
/// repository ships repeats it verbatim.
///
/// The phrases that CONTRADICT it deliberately do not live here. They are the
/// stale story written out, and `tests/vips_ffi.rs` scans this very file for
/// one of them (an in-RAM sink type by name) as its own structural fairness
/// guard — so spelling them here would fail that guard with a quotation. Two
/// prose guards over one file, and the negative list belongs to the test rather
/// than to the source it reads.
pub const TILE_ENCODING_CLAIM: &str = "every engine writes its tiles as PNG files to a real \
on-disk sink under the same DeepZoom layout, so neither side gets an in-RAM-sink or tile-codec \
advantage";

/// The canonical measurement suite, defined once and shared by every axis so
/// "the identical suite" is a compile-time fact rather than hand-copied
/// literals. The everyday `report` binary and the version-matrix runner's
/// [`version_matrix::MatrixConfig::default`] both consume these, mirroring how
/// they already share [`harness::DEFAULT_ITERS`] / [`harness::DEFAULT_WARMUP`]
/// (issue #19). Changing any of them re-defines the suite for both axes at once.
pub const DEFAULT_SIZES: &[(u32, u32)] = &[(512, 512), (1024, 1024), (2048, 2048), (4096, 4096)];
/// Concurrency levels swept per size (`0` = serial).
pub const DEFAULT_CONCURRENCY: &[usize] = &[0, 4];
/// Parse a `--sizes` value: `WxH,WxH`. Dies with a message naming the bad
/// token, because a sweep that silently drops a size measures something other
/// than what it was asked for.
///
/// Lives here rather than in a binary because both engine sweeps take the flag.
/// `report` has had it since the family lane; `scalability` grew one for #74,
/// where the fact that nothing could drive the publishing binary over a single
/// cell is a large part of why a wrong memory column survived a release.
pub fn parse_sizes(raw: &str) -> Vec<(u32, u32)> {
    raw.split(',')
        .map(|token| {
            let token = token.trim();
            let bad = || {
                eprintln!("--sizes wants WxH pairs, comma separated; got {token:?}");
                std::process::exit(2);
            };
            let Some((w, h)) = token.split_once('x') else {
                bad()
            };
            match (w.trim().parse::<u32>(), h.trim().parse::<u32>()) {
                (Ok(w), Ok(h)) if w > 0 && h > 0 => (w, h),
                _ => bad(),
            }
        })
        .collect()
}

/// Parse a `--concurrency` value: comma-separated thread budgets (`0` =
/// serial). The [`parse_sizes`] sibling, and here for the same reason.
pub fn parse_concurrency(raw: &str) -> Vec<usize> {
    raw.split(',')
        .map(|token| {
            token.trim().parse::<usize>().unwrap_or_else(|_| {
                eprintln!(
                    "--concurrency wants non-negative integers, comma separated; got {token:?}"
                );
                std::process::exit(2);
            })
        })
        .collect()
}

/// Tile edge in pixels for the measured pyramids.
pub const BENCH_TILE_SIZE: u32 = 256;
/// Streaming engine memory budget, in bytes (1 MB).
pub const BENCH_STREAMING_BUDGET: u64 = 1_000_000;

/// A snapshot of benchmark results for a specific libviprs version.
///
/// Stored in `report/<family>/benchmark_history.json` so that performance can be
/// tracked across releases. Each run appends one entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkSnapshot {
    /// On-disk schema version. `0` for files written before this field
    /// existed; [`load_history`] migrates those to [`CURRENT_SCHEMA_VERSION`]
    /// in memory (normalizing legacy run labels and mapping the old
    /// `peak_memory_bytes` field onto `tracked_memory_bytes`).
    #[serde(default)]
    pub schema_version: u32,
    /// The benchmark [`family`](crate::family::Family) this snapshot came out
    /// of, by name: `engines`, `storage` or `vips`.
    ///
    /// Load-bearing, not decorative. Two families measure different engine sets
    /// on the same sizes, so an unlabelled snapshot appended to another
    /// family's history produces a trend line that silently compares three
    /// engines against four. [`push_snapshot`] refuses that append, and it can
    /// only do so because the label is here. Pre-schema-3 history deserializes
    /// empty and [`migrate_snapshot`] stamps it [`LEGACY_SNAPSHOT_FAMILY`].
    #[serde(default)]
    pub family: String,
    /// Environment fingerprint under which this snapshot was measured:
    /// libvips version, host CPU/OS/arch, container flag, rustc, and the
    /// bench build profile. Deltas across snapshots with *different*
    /// fingerprints are not apples-to-apples; `cross_version` flags them.
    /// Defaults to an "unknown" fingerprint for pre-provenance history.
    #[serde(default)]
    pub provenance: provenance::Provenance,
    /// Version of the *measured* `libviprs` core crate, captured at
    /// build time from `../libviprs/Cargo.toml`. This is the engine the
    /// numbers describe, not this harness's own `CARGO_PKG_VERSION`
    /// (the two drift, e.g. bench 0.3.0 while core is 0.3.1).
    pub version: String,
    /// Short git SHA of the measured core crate's checkout, or
    /// `"unknown"` when git could not resolve it at build time. Defaults
    /// to empty for history files written before this field existed.
    #[serde(default)]
    pub git_sha: String,
    /// ISO 8601 timestamp of the run.
    pub timestamp: String,
    /// Tile size used.
    pub tile_size: u32,
    /// Requested streaming/mapreduce budget FLOOR (the report's configured
    /// [`BENCH_STREAMING_BUDGET`]), not the budget any single run actually used.
    /// The effective budget is sized up per canvas width by
    /// [`streaming_budget_for`] (issue #38), so cross-size rows are NOT under one
    /// identical budget; each run's effective figure lives in
    /// [`RunMetrics::memory_budget_bytes`].
    pub memory_budget_bytes: u64,
    /// Individual run metrics.
    pub runs: Vec<RunMetrics>,
}

/// What one run's pyramid was observed to be on disk.
///
/// Four counters over the real sink directory, taken with the same walk the
/// `storage` family uses ([`storage::occupancy`]) so a tile tree costs the same
/// number whichever family counted it. Not a measurement of speed and never
/// charted as one: these are the exact columns, and the `engines` document
/// carries them as invariants whose verdict is equality.
///
/// A file counts one entry and so does a directory, because the cost the entry
/// count exists to show is namespace pressure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtefactFacts {
    /// Sum of file sizes under the pyramid root.
    pub output_bytes: u64,
    /// Files plus directories, the root included.
    pub filesystem_entries: u64,
    /// Directories alone, the root included.
    pub directories: u64,
    /// Sum of `st_blocks * 512`, which is what the tree really takes off the
    /// filesystem rather than what its files add up to.
    pub allocated_bytes: u64,
}

/// Metrics collected from a single benchmark run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunMetrics {
    /// Human-readable label for this run.
    pub label: String,
    /// Image dimensions.
    pub width: u32,
    pub height: u32,
    /// Engine used.
    pub engine: String,
    /// How the libvips number was obtained: `"ffi"` (in-process
    /// `vips_dzsave`) or `"cli"` (`vips dzsave` child). Empty for the
    /// libviprs engines (always in-process). Recorded so a libvips row's
    /// measurement path is never a hidden variable. Defaults to empty for
    /// pre-provenance history.
    #[serde(default)]
    pub measurement_path: String,
    /// Wall-clock time for pyramid generation. When [`RunMetrics::stats`]
    /// is present this is the *median* iteration's wall time.
    pub wall_time: Duration,
    /// Peak engine-tracked working set in bytes (raster buffers the engine
    /// accounts for during the run). This is a per-run figure, reset for each
    /// engine, and is available only for the libviprs engines. libvips does
    /// not expose an equivalent internal counter, so it is reported as `0`
    /// there — the two figures are kept in **separate** columns rather than
    /// being compared against each other (issue #153).
    ///
    /// The `peak_memory_bytes` alias lets history files written under the
    /// pre-#153 schema (which used that name for the same quantity)
    /// deserialize unchanged.
    #[serde(alias = "peak_memory_bytes")]
    pub tracked_memory_bytes: u64,
    /// Peak resident set size (RSS) in bytes — the OS-level high-water mark.
    ///
    /// Measured on a single, per-run basis for **every** engine: the suite
    /// runs each (engine, size, concurrency) cell in its own child process
    /// and reads that child's `ru_maxrss` via `wait4` /
    /// `getrusage(RUSAGE_CHILDREN)` in the parent (see [`harness`]). Because
    /// the watermark is scoped to a fresh process per cell, it is a true
    /// per-run peak rather than the monotonic process-wide high-water mark
    /// that the old in-process path reported. `0` means unknown (older
    /// history predating this field).
    #[serde(default)]
    pub peak_rss_bytes: u64,
    /// Multi-iteration statistics for this cell (median/min/IQR/CI over
    /// at least 7 timed iterations after a discarded warm-up). `None` for a
    /// single-shot measurement (e.g. a child `--single` cell, or legacy
    /// history predating the statistics rework).
    #[serde(default)]
    pub stats: Option<RunStats>,
    /// PNG tiles produced per pyramid level, ordered by level directory
    /// name. Drives the cross-engine output-equivalence gate (equal level
    /// count + per-level grid). Empty for legacy history.
    #[serde(default)]
    pub per_level_tiles: Vec<u64>,
    /// What the run's on-disk pyramid was OBSERVED to be, walked from the real
    /// sink directory after the timed section and before the directory is
    /// reclaimed.
    ///
    /// The `engines` family's document publishes these as invariants with
    /// equality verdicts rather than as timings, which is what they are: three
    /// engines writing the same plan through the same PNG codec produce the same
    /// bytes, and a run where they do not is a defect rather than a delta
    /// (libviprs-bench #75). `None` where nothing walked it, which is every
    /// libvips path (the CLI and FFI runs write through `dzsave` into a
    /// directory this crate does not own) and all legacy history.
    ///
    /// Untimed: [`RunMetrics::wall_time`] is taken before the walk, so adding
    /// this cost nothing to the number it sits beside.
    #[serde(default)]
    pub artefact: Option<ArtefactFacts>,
    /// Minimum PSNR (dB) of **this engine's own** mid-pyramid tiles against the
    /// libvips `dzsave` reference, from the pixel-level output-equivalence
    /// spot-check ([`harness::spot_check_tile_psnr`]). Each libviprs engine
    /// builds its *own* candidate pyramid at *this row's concurrency* and is
    /// scored against the shared per-size reference — the figure is never
    /// borrowed from another engine or configuration.
    ///
    /// The pixel-level companion to [`RunMetrics::per_level_tiles`]: the grid
    /// check proves the tiles have the right *geometry*, this proves they carry
    /// the right *pixels*, so a fast-but-visually-wrong engine is flagged
    /// (loud stderr WARNING + a `[FAIL]` line in the report) rather than
    /// passing on tile count alone. Advisory, not fatal — a sub-threshold score
    /// does not abort the run.
    ///
    /// Only the *minimum* PSNR is persisted here; the mean PSNR, min SSIM and
    /// compared-tile count from the richer [`harness::TileFidelityCheck`] are
    /// logged to stderr but intentionally not serialized. `None` when libvips
    /// was unavailable, for the libvips row itself, when the pyramid had no
    /// comparable multi-tile mid level (a tiny image), and for legacy history
    /// predating this field.
    #[serde(default)]
    pub equivalence_psnr_db: Option<f64>,
    /// Total tiles produced.
    pub tiles_produced: u64,
    /// Levels processed.
    pub levels_processed: u32,
    /// Tiles skipped (blank).
    pub tiles_skipped: u64,
    /// Number of strips (streaming/mapreduce only, 0 for monolithic).
    pub strips: u32,
    /// Number of batches (mapreduce only, 0 for others).
    pub batches: u32,
    /// In-flight strips per batch (mapreduce only, 0 for others).
    pub inflight_strips: u32,
    /// Concurrency level used.
    pub concurrency: usize,
    /// EFFECTIVE memory budget the engine actually ran with, in bytes
    /// (streaming/mapreduce only, 0 for monolithic). This is the per-run figure
    /// after [`streaming_budget_for`] raised the requested floor to admit the
    /// worst-case tile-aligned strip at this canvas width (issue #38), so it is
    /// size-dependent and generally exceeds the report's flat floor (the
    /// [`BenchmarkSnapshot`] `memory_budget_bytes`).
    pub memory_budget_bytes: u64,
}

/// Multi-iteration statistics for one benchmark cell.
///
/// Populated by [`harness::measure_cell`], which runs each cell in a fresh
/// child process >= 7 times (after >= 1 discarded warm-up), interleaving
/// engine order within a size. Both wall time and per-run child RSS are
/// summarized so charts can draw error bars and `cross_version` can gate
/// regression calls on confidence-interval overlap rather than raw
/// single-sample deltas.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunStats {
    /// Number of timed iterations (excludes the discarded warm-up).
    pub n: u32,
    /// Wall time, milliseconds.
    pub wall_ms_median: f64,
    pub wall_ms_min: f64,
    /// Interquartile range (p75 − p25) of wall time, ms.
    pub wall_ms_iqr: f64,
    /// Half-width of the 95% CI of the mean wall time, ms (`1.96·σ/√n`).
    pub wall_ms_ci95: f64,
    /// Peak child RSS, MB.
    pub rss_mb_median: f64,
    pub rss_mb_min: f64,
    pub rss_mb_iqr: f64,
    pub rss_mb_ci95: f64,
}

impl RunStats {
    /// Summarize paired (wall_ms, rss_mb) samples. `samples` must be
    /// non-empty.
    pub fn from_samples(samples: &[(f64, f64)]) -> RunStats {
        let mut wall: Vec<f64> = samples.iter().map(|s| s.0).collect();
        let mut rss: Vec<f64> = samples.iter().map(|s| s.1).collect();
        wall.sort_by(|a, b| a.partial_cmp(b).unwrap());
        rss.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let (wm, wmin, wiqr, wci) = Self::summ(&wall);
        let (rm, rmin, riqr, rci) = Self::summ(&rss);
        RunStats {
            n: samples.len() as u32,
            wall_ms_median: wm,
            wall_ms_min: wmin,
            wall_ms_iqr: wiqr,
            wall_ms_ci95: wci,
            rss_mb_median: rm,
            rss_mb_min: rmin,
            rss_mb_iqr: riqr,
            rss_mb_ci95: rci,
        }
    }

    /// Returns (median, min, iqr, ci95_halfwidth) for a *sorted* slice.
    fn summ(sorted: &[f64]) -> (f64, f64, f64, f64) {
        let n = sorted.len();
        if n == 0 {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let pct = |p: f64| -> f64 {
            if n == 1 {
                return sorted[0];
            }
            let rank = p * (n - 1) as f64;
            let lo = rank.floor() as usize;
            let hi = rank.ceil() as usize;
            let frac = rank - lo as f64;
            sorted[lo] * (1.0 - frac) + sorted[hi] * frac
        };
        let median = pct(0.5);
        let min = sorted[0];
        let iqr = pct(0.75) - pct(0.25);
        let mean = sorted.iter().sum::<f64>() / n as f64;
        let var = if n > 1 {
            sorted.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64
        } else {
            0.0
        };
        let ci95 = 1.96 * var.sqrt() / (n as f64).sqrt();
        (median, min, iqr, ci95)
    }
}

impl RunMetrics {
    /// Peak engine-tracked working set in MB (libviprs engines; `0` for
    /// libvips). A per-run, engine-internal figure — not comparable against
    /// [`RunMetrics::peak_rss_mb`], which is why the two are surfaced as
    /// separate, labelled columns.
    pub fn tracked_memory_mb(&self) -> f64 {
        self.tracked_memory_bytes as f64 / (1024.0 * 1024.0)
    }

    /// Peak process/child RSS in MB. This is the memory basis that is
    /// directly comparable across engines and drives the cross-engine
    /// efficiency and resource-cost metrics below.
    ///
    /// Every driver that publishes gets there the same way: one cell per
    /// child process, `ru_maxrss` read off that child with `wait4`. `report`
    /// has done it since #157 and the `scalability` sweep since #74. The
    /// caveat is what happens if something measures a cell WITHOUT that
    /// isolation: `ru_maxrss` is a monotonic, process-wide high-water mark, so
    /// the figure is then the largest allocation the process has ever made
    /// rather than this run's peak, and every engine sharing the process
    /// reports the same number. That is how #74 published one figure for three
    /// engines in twenty of twenty groups.
    pub fn peak_rss_mb(&self) -> f64 {
        self.peak_rss_bytes as f64 / (1024.0 * 1024.0)
    }

    pub fn wall_time_ms(&self) -> f64 {
        self.wall_time.as_secs_f64() * 1000.0
    }

    pub fn tiles_per_second(&self) -> f64 {
        if self.wall_time.as_secs_f64() > 0.0 {
            self.tiles_produced as f64 / self.wall_time.as_secs_f64()
        } else {
            0.0
        }
    }

    /// Memory-normalised throughput on the common RSS basis: tiles per second
    /// per MB of peak RSS.
    ///
    /// Uses peak RSS — not the engine-tracked working set — so the figure
    /// means the same thing for libviprs and libvips. Comparing the libviprs
    /// engine-tracked bytes against the libvips process RSS is what made the
    /// old "Nx more memory-efficient" headline apples-to-oranges (issue
    /// #153); both sides now share the RSS basis. Returns `0` when RSS is
    /// unavailable.
    pub fn tiles_per_second_per_mb(&self) -> f64 {
        let mb = self.peak_rss_mb();
        if mb > 0.0 {
            self.tiles_per_second() / mb
        } else {
            0.0
        }
    }

    /// Resource cost: RSS-MB-seconds per tile.
    ///
    /// Lower is better. Measures the total resource-time consumed per tile on
    /// the common RSS basis, penalising both high memory and long wall time.
    /// Useful for comparing engines in environments where memory and CPU time
    /// are both billed (containers, serverless).
    pub fn resource_cost_per_tile(&self) -> f64 {
        let mb = self.peak_rss_mb();
        let secs = self.wall_time.as_secs_f64();
        if self.tiles_produced > 0 {
            (mb * secs) / self.tiles_produced as f64
        } else {
            0.0
        }
    }
}

/// Generate a synthetic gradient raster for benchmarking.
///
/// Deterministic, and **periodic with a period of 256 pixels on both axes**,
/// which is a known defect rather than a design choice.
///
/// The comment here used to claim a "prime-weighted RGB pattern to avoid
/// compression-friendly uniformity". It is not one: all three channels are
/// `% 256`, and a `% 256` before a cast to `u8` is a no-op, so the pattern is
/// `(x, y, x * 7 + y * 13)` truncated to a byte and it repeats every 256
/// pixels on each axis. At a tile size that is a whole number of periods,
/// 256 itself included, every tile of a pyramid level is byte-identical.
///
/// What that costs depends on what is reading it. The `engines` family tiles
/// this raster, so each of its levels is one repeated tile; measured on the
/// `storage` family's archives, a 2048x2048 canvas at a 256 pixel tile plans 93
/// tiles and its PMTiles root holds 12 entries, one per level, because the
/// writer's run-length encoding collapses each level to a single entry.
///
/// The code is deliberately left alone: changing this source moves every number
/// the `engines` family has ever published, and that is a decision with a
/// migration attached rather than a comment fix. The `storage` family does not
/// use it. It uses `storage::raster`, which ports the engine's own
/// `(x % 251, y % 241, (x * 7 + y * 13) % 239)` verbatim, three primes, none of
/// them a factor of any tile size a sweep uses.
pub fn gradient_raster(w: u32, h: u32) -> Raster {
    let bpp = PixelFormat::Rgb8.bytes_per_pixel();
    let mut data = vec![0u8; w as usize * h as usize * bpp];
    for y in 0..h {
        for x in 0..w {
            let off = (y as usize * w as usize + x as usize) * bpp;
            data[off] = (x % 256) as u8;
            data[off + 1] = (y % 256) as u8;
            data[off + 2] = ((x * 7 + y * 13) % 256) as u8;
        }
    }
    Raster::new(w, h, PixelFormat::Rgb8, data).unwrap()
}

/// A libviprs engine's temp tile-output directory that reclaims itself on drop.
///
/// Leak-freedom (issue #46) is enforced by the type, not by hand: every
/// `bench_*` path that fails after creating its output dir — whether the engine
/// returns `Err` (surfaced via `?`), the function returns early, OR the engine
/// unwinds — drops this guard, and the drop removes the directory. This
/// subsumes the earlier per-function `remove_dir_all` hand-placed just before
/// each `?`, which covered only the returned-`Err` channel and would have leaked
/// on an unwind.
struct TempOutDir(std::path::PathBuf);

impl TempOutDir {
    /// The directory path. Engines root their `pyramid/` tiles under it, and the
    /// success path counts those tiles (via [`per_level_png_tiles`]) while the
    /// guard is still alive.
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempOutDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Create a fresh, unique temp directory for a libviprs engine's on-disk tile
/// output, returned as a self-reclaiming [`TempOutDir`] guard. Both the libviprs
/// engines and libvips `dzsave` write their tiles as real files under
/// `TMPDIR/libviprs-bench/…`, so neither side gets an in-RAM sink advantage
/// (issue #153). The directory is removed when the returned guard drops.
/// The directory under `$TMPDIR` every engine's tile sink is rooted in.
///
/// Public and named, because the `engines` family has to record which
/// filesystem its tiles were written to, and a provenance block that probed
/// some other directory would describe a benchmark nobody ran: overlayfs, a
/// virtiofs bind mount and a real ext4 are three different measurements.
pub fn engine_sink_root() -> std::path::PathBuf {
    std::env::temp_dir().join("libviprs-bench")
}

fn fs_sink_dir(label: &str) -> TempOutDir {
    let dir = engine_sink_root().join(format!("engine_{}_{label}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // A writable `$TMPDIR` is a precondition for running any benchmark at all,
    // so this is an accepted environmental panic — the right loud failure if the
    // temp root is unwritable. The label is unique per cell and cells run
    // serially, so there is no same-process collision to guard against.
    std::fs::create_dir_all(&dir).unwrap();
    TempOutDir(dir)
}

/// One voice for every fail-soft "engine fault → skip this cell/point" warning
/// across the drivers — the child harness, the in-process [`comparison_suite`],
/// and the `scalability` sweep — so the sites can't drift in wording. `context`
/// names the engine and the cell/point (e.g. `"cell 4096x4096_c0_stream"` or
/// `"scalability mapreduce 4096x4096"`). The issue reference stays in the code
/// comments, not in this operator-facing line (issue #46 review).
pub fn warn_engine_skip(context: &str, err: &libviprs::EngineError) {
    eprintln!("{context} failed, skipping: {err}");
}

/// Degrade a fail-soft engine cell to a skipped row: on a genuine engine fault
/// (the strict `BudgetPolicy::Error` the streaming / mapreduce engines run
/// under, a sink IO error, the entry-time plan/source dimension guard, …) record
/// no metrics and warn via [`warn_engine_skip`], so a driver drops just that one
/// cell instead of aborting the whole engine series (issue #46). Shared by the
/// child harness ([`harness::run_single_cell`]) and [`comparison_suite`].
pub(crate) fn skip_on_engine_fault(
    label: &str,
    res: Result<RunMetrics, libviprs::EngineError>,
) -> Option<RunMetrics> {
    match res {
        Ok(m) => Some(m),
        Err(e) => {
            warn_engine_skip(&format!("cell {label}"), &e);
            None
        }
    }
}

/// Build the on-disk PNG sink used by every libviprs engine, rooted under a
/// fresh temp directory. Mirrors the libvips `dzsave` output: real files, same
/// [`BENCH_TILE_FORMAT`] codec, DeepZoom layout.
///
/// `pub`, not `pub(crate)`, because `src/scalability.rs` is a binary and so a
/// separate crate: `pub(crate)` cannot reach it. That matters more than it
/// looks. `tests/encoding_claim.rs` drives this function, but the scalability
/// sweep built its own sink three times with a hardcoded `TileFormat::Png`
/// outside [`BENCH_TILE_FORMAT`], so changing one of those literals left the
/// encoding test green while the sweep behind the published tables wrote
/// unencoded tiles. One sink, one constant, one thing to change.
pub fn engine_fs_sink(out_dir: &std::path::Path, plan: &PyramidPlan) -> FsSink {
    engine_fs_sink_as(out_dir, plan, TileCodec::BENCH)
}

/// [`engine_fs_sink`] for a codec other than the shared one (#124).
pub fn engine_fs_sink_as(
    out_dir: &std::path::Path,
    plan: &PyramidPlan,
    codec: TileCodec,
) -> FsSink {
    FsSink::new(out_dir.join("pyramid"), plan.clone()).with_format(codec.format)
}

/// Walk a written pyramid and record what it really is on disk.
///
/// [`storage::occupancy`] does the walking, which is the whole point: the
/// `storage` family's directory backend and an `engines` run write the same
/// kind of tree, so a byte total and an entry count mean the same thing in both
/// documents rather than being two walks that agree today.
///
/// `None` when the path cannot be walked at all, and never a zero-filled
/// record: zero entries is a *better* number than the one a real tree costs, so
/// a broken measurement must not publish a win on a column the comparison is
/// about.
pub fn artefact_facts(tiles_dir: &std::path::Path) -> Option<ArtefactFacts> {
    let (output_bytes, filesystem_entries, directories, allocated_bytes) =
        storage::occupancy(tiles_dir)?;
    Some(ArtefactFacts {
        output_bytes,
        filesystem_entries,
        directories,
        allocated_bytes,
    })
}

/// Run the monolithic engine and collect metrics, or return the engine error.
///
/// Symmetric with [`bench_streaming`] / [`bench_mapreduce`]: returns `Err`
/// (propagating the engine's [`EngineError`](libviprs::EngineError) via `?`)
/// rather than panicking on an engine fault. The monolithic engine has no
/// budget policy, but it can still fail on a sink IO error or the entry-time
/// plan/source dimension guard, so hardening it symmetrically means one
/// unmeasurable cell degrades to a skipped row instead of aborting the whole
/// report/sweep, and its self-reclaiming [`TempOutDir`] never leaks a directory
/// under `$TMPDIR` (issue #46).
pub fn bench_monolithic(
    src: &Raster,
    plan: &PyramidPlan,
    concurrency: usize,
    label: &str,
) -> Result<RunMetrics, libviprs::EngineError> {
    let out_dir = fs_sink_dir(label);
    let sink = engine_fs_sink(out_dir.path(), plan);
    let observer = Arc::new(CollectingObserver::new());
    let config = EngineConfig::default().with_concurrency(concurrency);

    let start = Instant::now();
    let run_result = EngineBuilder::new(src, plan.clone(), &sink)
        .with_engine(EngineKind::Monolithic)
        .with_config(config)
        .with_observer_arc(observer.clone())
        .run();
    let wall_time = start.elapsed();
    let peak_rss_bytes = get_peak_rss();
    // On a fault `?` returns here and `out_dir` drops, reclaiming the temp dir;
    // the success-path tile count below runs while the guard is still alive.
    let result = run_result?;
    let per_level_tiles = per_level_png_tiles(&out_dir.path().join("pyramid"));
    let artefact = artefact_facts(&out_dir.path().join("pyramid"));

    Ok(RunMetrics {
        label: label.to_string(),
        width: src.width(),
        height: src.height(),
        engine: "monolithic".to_string(),
        measurement_path: String::new(),
        wall_time,
        tracked_memory_bytes: result.peak_memory_bytes,
        peak_rss_bytes,
        stats: None,
        per_level_tiles,
        artefact,
        equivalence_psnr_db: None,
        tiles_produced: result.tiles_produced,
        levels_processed: result.levels_processed,
        tiles_skipped: result.tiles_skipped,
        strips: 0,
        batches: 0,
        inflight_strips: 0,
        concurrency,
        memory_budget_bytes: 0,
    })
}

/// Size a streaming / mapreduce memory budget so the worst-case tile-aligned
/// strip always fits under the strict [`BudgetPolicy::Error`] these engines run
/// with — sized from the SAME input the engines' pre-flight gates on:
/// `canvas_width × 2·tile_size × bpp`.
///
/// The streaming and mapreduce engines reject a run up front with
/// `BudgetExceeded` when even one minimum aligned strip (`2 × tile_size` rows at
/// canvas width) cannot fit the budget (`libviprs::streaming` /
/// `streaming_mapreduce`), so a flat budget that is fine for small canvases (the
/// report's [`BENCH_STREAMING_BUDGET`]) starves every image from 1024 px up.
/// `floor` is a lower bound, raised only when a wider canvas needs more.
///
/// Pass the plan's [`canvas_width`](PyramidPlan::canvas_width), NOT the source
/// width: the engines gate on the canvas, and for a centred/padded plan the
/// canvas is wider than the image (`canvas_width = top_cols × tile_size`), so
/// sizing from the source width would under-budget the exact strip the engine
/// checks (issue #38 review). This is the single sizing helper shared by every
/// streaming-family bench path — the raster [`bench_streaming`] /
/// [`bench_mapreduce`], the candidate builder [`write_libviprs_pyramid`], the
/// pdfium `bench_streaming_pdf`, and the `scalability` / `flamegraph` binaries.
///
/// The `2×` over the single-strip pre-flight minimum is a fixed benchmark
/// margin: it clears the strict pre-flight gate (the only enforced
/// `BudgetExceeded` source for raster streaming) with 100% slack. It is
/// deliberately NOT the full per-level working-set estimate
/// ([`PyramidPlan::estimate_streaming_peak_memory`](libviprs::PyramidPlan)),
/// which is strictly larger (the lower levels plus the 10% margin are unfunded);
/// under this budget `compute_strip_height` returns `None` and the engine runs
/// at its minimum aligned strip (`2·tile_size`) — the true-streaming regime this
/// benchmark exists to characterize.
///
/// Saturating arithmetic keeps the helper total and panic-free. No constructible
/// [`PyramidPlan`] reaches magnitudes that would overflow (the planner's
/// `checked_canvas_bounds` rejects them), so the saturation is purely defensive.
///
/// **On the duplicated admission formula (issue #47).** The un-doubled minimum
/// this helper computes (`canvas_width × 2·tile_size × bpp`) is *exactly* the
/// streaming / mapreduce engines' pre-flight `worst_case_strip_bytes` — the
/// quantity each engine gates admission on before `BudgetExceeded`. The core
/// computes it inline and identically in BOTH engines' gates
/// (`streaming::worst_case_strip_bytes` at the streaming pre-flight and its
/// twin in `streaming_mapreduce`) but does **not** expose it as a public
/// function, so there is no core primitive to adopt today.
///
/// Adopting one was declined for this bench as out of proportion to the
/// coupling — but NOT because it would change the sized value (it would not: a
/// core accessor returning `worst_case_strip_bytes` would leave this helper's
/// `floor.max(2×)` policy, and thus the sized budget, byte-for-byte unchanged).
/// The real reasons are narrower: (1) exposing it is a change to the core
/// crate, out of scope for a bench-only PR; and (2) the natural core signature
/// is `(&PyramidPlan, PixelFormat)`, whereas this helper is deliberately *raw*
/// `(canvas_width, tile_size, bpp)` so the plan-less call sites (the
/// `scalability` chart annotations) and the saturating-overflow guard can use
/// it — adopting a plan-based core fn would force recoupling to a `&PyramidPlan`
/// no real plan could exercise. Instead the coupling is pinned to the engines'
/// ACTUAL admission behaviour by a test
/// (`tests/budget_hardening.rs::streaming_budget_min_strip_agrees_with_core_preflight`),
/// which drives BOTH engines: each must reject one byte below this minimum (with
/// `BudgetExceeded` specifically) and admit at it — so a drift in EITHER of the
/// core's two independent gate copies turns the pin red.
#[must_use]
pub fn streaming_budget_for(floor: u64, canvas_width: u32, tile_size: u32, bpp: u32) -> u64 {
    let min_strip_bytes = (canvas_width as u64)
        .saturating_mul(2u64.saturating_mul(tile_size as u64))
        .saturating_mul(bpp as u64);
    floor.max(min_strip_bytes.saturating_mul(2))
}

/// Run the streaming engine and collect metrics, or return the engine error.
///
/// Returns `Err` — propagating the engine's own
/// [`EngineError`](libviprs::EngineError) via `?` — rather than panicking when
/// the run fails, so a single unmeasurable cell degrades to a skipped row
/// instead of aborting the whole report/sweep (issue #46). The temp output dir
/// is a self-reclaiming [`TempOutDir`], so a post-creation fault — returned OR
/// unwound — never leaks a directory under `$TMPDIR`.
///
/// `budget_floor_bytes` is a *floor*, not the effective budget: it is sized up
/// per canvas by [`streaming_budget_for`] so the strict [`BudgetPolicy::Error`]
/// never trips on a large canvas (issue #38), and that sized value — not the
/// floor — is what the engine runs with and what
/// [`RunMetrics::memory_budget_bytes`] reports.
///
/// Every returned `EngineError` variant is handled the same by the drivers —
/// logged and skipped — unlike the PDF sibling [`bench_streaming_pdf`], which
/// splits an environmental skip from a must-surface regression. That asymmetry
/// is deliberate: in the real gradient drivers the plan is always built from the
/// source's own dimensions (so `PlanSourceMismatch` is unreachable) and the
/// budget is pre-sized to clear pre-flight (so `BudgetExceeded` cannot trip),
/// leaving only genuinely environmental faults (a sink IO error) that are
/// legitimately skippable — so, unlike the PDF path, there is no distinct
/// always-skip case to separate out (issue #22 review, issue #46).
pub fn bench_streaming(
    src: &Raster,
    plan: &PyramidPlan,
    concurrency: usize,
    budget_floor_bytes: u64,
    label: &str,
) -> Result<RunMetrics, libviprs::EngineError> {
    // Size the budget UP from the floor to admit the worst-case tile-aligned
    // strip so the strict `BudgetPolicy::Error` never trips on a large canvas;
    // the flat report floor alone starves every image from 1024 px up (issue
    // #38). Size from `plan.canvas_width` — the exact width the engine's
    // pre-flight gates on.
    let budget = streaming_budget_for(
        budget_floor_bytes,
        plan.canvas_width,
        plan.tile_size,
        src.format().bytes_per_pixel() as u32,
    );
    let out_dir = fs_sink_dir(label);
    let sink = engine_fs_sink(out_dir.path(), plan);
    let observer = Arc::new(CollectingObserver::new());
    let engine_config = EngineConfig::default().with_concurrency(concurrency);
    let strip_src = RasterStripSource::new(src);
    let start = Instant::now();
    let run_result = EngineBuilder::new(strip_src, plan.clone(), &sink)
        .with_engine(EngineKind::Streaming)
        .with_config(engine_config)
        .with_memory_budget(budget)
        .with_budget_policy(BudgetPolicy::Error)
        .with_observer_arc(observer.clone())
        .run();
    let wall_time = start.elapsed();
    let peak_rss_bytes = get_peak_rss();
    // On a fault `?` returns here and `out_dir` drops, reclaiming the temp dir;
    // the success-path tile count below runs while the guard is still alive.
    let result = run_result?;
    let per_level_tiles = per_level_png_tiles(&out_dir.path().join("pyramid"));
    let artefact = artefact_facts(&out_dir.path().join("pyramid"));

    let strips = observer
        .events()
        .iter()
        .filter(|e| matches!(e, EngineEvent::StripRendered { .. }))
        .count() as u32;

    Ok(RunMetrics {
        label: label.to_string(),
        width: src.width(),
        height: src.height(),
        engine: "streaming".to_string(),
        measurement_path: String::new(),
        wall_time,
        tracked_memory_bytes: result.peak_memory_bytes,
        peak_rss_bytes,
        stats: None,
        per_level_tiles,
        artefact,
        equivalence_psnr_db: None,
        tiles_produced: result.tiles_produced,
        levels_processed: result.levels_processed,
        tiles_skipped: result.tiles_skipped,
        strips,
        batches: 0,
        inflight_strips: 0,
        concurrency,
        memory_budget_bytes: budget,
    })
}

/// Run the MapReduce engine and collect metrics, or return the engine error.
///
/// The MapReduce counterpart to [`bench_streaming`]: returns `Err` (propagating
/// the engine's [`EngineError`](libviprs::EngineError) via `?`) rather than
/// panicking on an engine fault, and its self-reclaiming [`TempOutDir`] never
/// leaks a directory under `$TMPDIR` on any exit — returned or unwound — so a
/// failed cell degrades to a skipped row (issue #46). Like [`bench_streaming`],
/// `budget_floor_bytes` is a *floor* that [`streaming_budget_for`] sizes up per
/// canvas; the sized value is what the engine runs with (and what the
/// strip-height / in-flight accounting below is computed against).
pub fn bench_mapreduce(
    src: &Raster,
    plan: &PyramidPlan,
    tile_concurrency: usize,
    budget_floor_bytes: u64,
    label: &str,
) -> Result<RunMetrics, libviprs::EngineError> {
    // Size the budget UP from the floor to admit the worst-case tile-aligned
    // strip so the strict `BudgetPolicy::Error` never trips on a large canvas;
    // the flat report floor alone starves every image from 1024 px up (issue
    // #38). Size from `plan.canvas_width` — the exact width the engine's
    // pre-flight gates on. The sized budget is what the engine runs with, so the
    // strip-height and in-flight accounting below is computed against it too.
    let budget = streaming_budget_for(
        budget_floor_bytes,
        plan.canvas_width,
        plan.tile_size,
        src.format().bytes_per_pixel() as u32,
    );
    let out_dir = fs_sink_dir(label);
    let sink = engine_fs_sink(out_dir.path(), plan);
    let observer = Arc::new(CollectingObserver::new());
    let buffer_size = 64usize;
    let engine_config = EngineConfig::default()
        .with_concurrency(tile_concurrency)
        .with_buffer_size(buffer_size)
        .with_blank_tile_strategy(libviprs::BlankTileStrategy::Emit);
    let strip_src = RasterStripSource::new(src);
    let start = Instant::now();
    let run_result = EngineBuilder::new(strip_src, plan.clone(), &sink)
        .with_engine(EngineKind::MapReduce)
        .with_config(engine_config)
        .with_memory_budget(budget)
        .with_budget_policy(BudgetPolicy::Error)
        .with_observer_arc(observer.clone())
        .run();
    let wall_time = start.elapsed();
    let peak_rss_bytes = get_peak_rss();
    // On a fault `?` returns here and `out_dir` drops, reclaiming the temp dir;
    // the success-path tile count below runs while the guard is still alive.
    let result = run_result?;
    let per_level_tiles = per_level_png_tiles(&out_dir.path().join("pyramid"));
    let artefact = artefact_facts(&out_dir.path().join("pyramid"));

    let events = observer.events();
    let strips = events
        .iter()
        .filter(|e| matches!(e, EngineEvent::StripRendered { .. }))
        .count() as u32;
    let batches = events
        .iter()
        .filter(|e| matches!(e, EngineEvent::BatchStarted { .. }))
        .count() as u32;
    let strip_height =
        libviprs::compute_strip_height(plan, src.format(), budget).unwrap_or(2 * plan.tile_size);
    // Mirror the engine's own channel-backlog charge so the reported
    // in-flight strip count matches what the MapReduce engine actually
    // budgets for (libviprs `streaming_mapreduce`): the parallel emitter
    // holds up to `buffer_size + concurrency` decoded tiles in its bounded
    // channel. Zero when running single-threaded (`tile_concurrency == 0`).
    let channel_bytes = if tile_concurrency > 0 {
        let tile_bytes =
            plan.tile_size as u64 * plan.tile_size as u64 * src.format().bytes_per_pixel() as u64;
        (buffer_size as u64 + tile_concurrency as u64) * tile_bytes
    } else {
        0
    };
    let inflight = libviprs::streaming_mapreduce::compute_inflight_strips(
        plan,
        src.format(),
        strip_height,
        channel_bytes,
        budget,
    );

    Ok(RunMetrics {
        label: label.to_string(),
        width: src.width(),
        height: src.height(),
        engine: "mapreduce".to_string(),
        measurement_path: String::new(),
        wall_time,
        tracked_memory_bytes: result.peak_memory_bytes,
        peak_rss_bytes,
        stats: None,
        per_level_tiles,
        artefact,
        equivalence_psnr_db: None,
        tiles_produced: result.tiles_produced,
        levels_processed: result.levels_processed,
        tiles_skipped: result.tiles_skipped,
        strips,
        batches,
        inflight_strips: inflight,
        concurrency: tile_concurrency,
        memory_budget_bytes: budget,
    })
}

/// Failure modes of [`bench_streaming_pdf`], split so a benchmark driver can
/// skip the one environment-dependent case while still surfacing genuine
/// regressions (issue #22 review).
///
/// A single stringly-typed error would collapse "libpdfium isn't installed on
/// this machine" (a legitimate skip) together with "the planner or engine
/// regressed" (a real bug the benchmark exists to catch) into one opaque value,
/// so a driver that skips on *any* error would silently drop a regression from
/// the deliverable. Keeping them apart lets the driver skip only
/// [`SourceUnavailable`](Self::SourceUnavailable) and propagate the rest.
#[cfg(feature = "pdfium")]
#[derive(Debug)]
pub enum PdfBenchError {
    /// The pdfium source could not be constructed. The overwhelmingly common
    /// cause is that `libpdfium` is unavailable or ABI-incompatible on this
    /// machine — a *runtime/environment* condition, not a code regression — so
    /// a driver legitimately SKIPS the real-content cell rather than aborting
    /// the whole sweep.
    SourceUnavailable(libviprs::PdfError),
    /// Pyramid planning failed for the rendered page — a genuine regression the
    /// benchmark must surface, never skip.
    Plan(libviprs::PlannerError),
    /// The streaming engine run failed — a genuine regression the benchmark
    /// must surface, never skip.
    Engine(libviprs::EngineError),
}

#[cfg(feature = "pdfium")]
impl std::fmt::Display for PdfBenchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SourceUnavailable(e) => write!(f, "pdfium source unavailable (skippable): {e}"),
            Self::Plan(e) => write!(f, "pyramid planner failed: {e}"),
            Self::Engine(e) => write!(f, "streaming engine run failed: {e}"),
        }
    }
}

#[cfg(feature = "pdfium")]
impl std::error::Error for PdfBenchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::SourceUnavailable(e) => Some(e),
            Self::Plan(e) => Some(e),
            Self::Engine(e) => Some(e),
        }
    }
}

/// Rasterize a PDF page straight into a DeepZoom pyramid via the streaming
/// engine — the real-content counterpart to the synthetic [`gradient_raster`]
/// streaming workload (issues #30 / #31).
///
/// Sources strips from a [`PdfiumStripSource`](libviprs::PdfiumStripSource) in
/// [`Streaming`](libviprs::PdfiumRenderMode::Streaming) mode, so the full page
/// is never materialised: the engine's *tracked* working set
/// ([`RunMetrics::tracked_memory_bytes`]) stays bounded by the strip in flight,
/// exactly the regime a rasterized full-page blueprint exercises. That bounded
/// figure is the engine's own accounting — the process
/// [`peak_rss_bytes`](RunMetrics::peak_rss_bytes) captured alongside it is a
/// monotonic, process-wide high-water mark (see [`RunMetrics::peak_rss_mb`]), so
/// in a driver that runs several engines in one process it does NOT isolate this
/// workload's strip-bounded footprint. The page is
/// rendered at `dpi`; the resulting raster dimensions (reported back in
/// [`RunMetrics::width`] / [`height`](RunMetrics::height)) grow with `dpi`,
/// which is how the scalability sweep drives one committed fixture to
/// progressively larger sizes. The run is tagged with the `"streaming-pdf"`
/// engine so it charts as a series distinct from the four gradient engines.
///
/// The DeepZoom plan is derived from the source's rendered dimensions, and the
/// budget is raised if necessary so the worst-case tile-aligned strip
/// (`width × 2·tile_size × bpp`, RGBA here) always fits under the strict
/// [`BudgetPolicy::Error`] — pdfium's 4-bpp strips are wider than the 3-bpp
/// gradient at the same width.
///
/// Returns a *typed* [`PdfBenchError`] — unlike the raster [`bench_streaming`]'s
/// single opaque [`EngineError`](libviprs::EngineError) — so a driver can tell
/// the ONE legitimately-skippable case — [`PdfBenchError::SourceUnavailable`],
/// e.g. a missing or ABI-mismatched `libpdfium` — apart from a genuine
/// planner/engine regression ([`PdfBenchError::Plan`] / [`PdfBenchError::Engine`])
/// that it must surface rather than silently drop from the deliverable. The
/// raster path needs no such split because its only reachable fault in the real
/// drivers is environmental (see [`bench_streaming`]) (issue #22 review).
///
/// Like the raster paths, `budget_floor_bytes` is a *floor* that
/// [`streaming_budget_for`] sizes up per canvas.
#[cfg(feature = "pdfium")]
#[allow(clippy::too_many_arguments)]
pub fn bench_streaming_pdf(
    pdf_path: &std::path::Path,
    page: usize,
    dpi: u32,
    tile_size: u32,
    concurrency: usize,
    budget_floor_bytes: u64,
    label: &str,
) -> Result<RunMetrics, PdfBenchError> {
    use libviprs::{PdfiumStripSource, StripSource};

    let source = PdfiumStripSource::new_streaming(pdf_path, page, dpi)
        .map_err(PdfBenchError::SourceUnavailable)?;
    let width = source.width();
    let height = source.height();

    let planner = PyramidPlanner::new(width, height, tile_size, 0, Layout::DeepZoom)
        .map_err(PdfBenchError::Plan)?;
    let plan = planner.plan();

    // Admit the worst-case tile-aligned strip so `BudgetPolicy::Error` never
    // trips on the wide RGBA pdfium strips (4-bpp here, wider than the 3-bpp
    // gradient at the same width). Shared with the raster `bench_streaming` /
    // `bench_mapreduce` path via `streaming_budget_for` (saturating), sized from
    // `plan.canvas_width` — the width the engine's pre-flight gates on.
    let budget = streaming_budget_for(
        budget_floor_bytes,
        plan.canvas_width,
        plan.tile_size,
        source.format().bytes_per_pixel() as u32,
    );

    let out_dir = fs_sink_dir(label);
    let sink = engine_fs_sink(out_dir.path(), &plan);
    let observer = Arc::new(CollectingObserver::new());
    let engine_config = EngineConfig::default().with_concurrency(concurrency);

    let start = Instant::now();
    let run_result = EngineBuilder::new(source, plan.clone(), &sink)
        .with_engine(EngineKind::Streaming)
        .with_config(engine_config)
        .with_memory_budget(budget)
        .with_budget_policy(BudgetPolicy::Error)
        .with_observer_arc(observer.clone())
        .run();
    let wall_time = start.elapsed();
    let peak_rss_bytes = get_peak_rss();
    // On a fault `?` returns here and `out_dir` drops, reclaiming the temp dir
    // (issue #22 review, issue #46); the success-path tile count below runs
    // while the guard is still alive.
    let result = run_result.map_err(PdfBenchError::Engine)?;
    let per_level_tiles = per_level_png_tiles(&out_dir.path().join("pyramid"));
    let artefact = artefact_facts(&out_dir.path().join("pyramid"));

    let strips = observer
        .events()
        .iter()
        .filter(|e| matches!(e, EngineEvent::StripRendered { .. }))
        .count() as u32;

    Ok(RunMetrics {
        label: label.to_string(),
        width,
        height,
        engine: "streaming-pdf".to_string(),
        measurement_path: String::new(),
        wall_time,
        tracked_memory_bytes: result.peak_memory_bytes,
        peak_rss_bytes,
        stats: None,
        per_level_tiles,
        artefact,
        tiles_produced: result.tiles_produced,
        levels_processed: result.levels_processed,
        tiles_skipped: result.tiles_skipped,
        strips,
        batches: 0,
        inflight_strips: 0,
        concurrency,
        memory_budget_bytes: budget,
        equivalence_psnr_db: None,
    })
}

/// Encode `src` as a lossless RGB8 PNG at `path`, creating parent directories.
///
/// The reusable core behind [`write_temp_png`]; unlike it, this reports IO and
/// encoder failures instead of panicking, so callers on a fail-soft path (the
/// output-equivalence spot-check) can degrade to "no score" rather than
/// aborting. The caller owns `path` and its cleanup.
pub fn write_png_at(src: &Raster, path: &std::path::Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(path)?;
    let w = std::io::BufWriter::new(file);
    let encoder = image::codecs::png::PngEncoder::new(w);
    image::ImageEncoder::write_image(
        encoder,
        src.data(),
        src.width(),
        src.height(),
        image::ColorType::Rgb8.into(),
    )
    .map_err(std::io::Error::other)
}

/// Write a Raster to a temporary PNG file for libvips benchmarking.
///
/// Returns the path to the temp file. The caller is responsible for cleanup.
/// Panics on IO/encoder failure; use [`write_png_at`] where graceful
/// degradation is required.
pub fn write_temp_png(src: &Raster) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("libviprs-bench");
    let path = dir.join(format!("bench_{}x{}.png", src.width(), src.height()));
    write_png_at(src, &path).unwrap();
    path
}

/// Generate a libviprs pyramid from `src` into `dir` with the given `engine`
/// and `concurrency`, returning the tiles root (`dir/pyramid`, holding
/// `{level}/{col}_{row}.png`).
///
/// Parameterized over [`EngineKind`] so the output-equivalence spot-check can
/// validate **each** libviprs engine's own pixels (not just the monolithic
/// engine's) at the concurrency actually benchmarked. `budget_bytes` is the
/// budget FLOOR for the streaming / mapreduce engines (ignored by the monolithic
/// engine); it is sized up per canvas via [`streaming_budget_for`] exactly as
/// the timed `bench_*` paths do, so the candidate is built under the identical
/// budget its timed row ran with. Without that sizing the raw floor (the
/// report's 1 MB) trips `BudgetExceeded` at every size >= 1024 px and the
/// spot-check silently degrades to "no score" (issue #38 review).
///
/// Unlike the `bench_*` functions this does **not** delete its output — the
/// caller owns `dir`. It exists for the pixel-level output-equivalence
/// spot-check ([`harness::spot_check_tile_psnr`]), which needs both engines'
/// tiles on disk at once. Uses the shared [`BENCH_TILE_FORMAT`] codec so the
/// tiles are byte-comparable with the libvips reference. Propagates the
/// engine's `run()` error (as an [`std::io::Error`]) rather than panicking, so
/// a spot-check failure degrades to "no score" instead of aborting the run.
pub fn write_libviprs_pyramid(
    src: &Raster,
    plan: &PyramidPlan,
    engine: EngineKind,
    concurrency: usize,
    budget_floor_bytes: u64,
    dir: &std::path::Path,
) -> std::io::Result<std::path::PathBuf> {
    write_libviprs_pyramid_as(
        src,
        plan,
        engine,
        concurrency,
        budget_floor_bytes,
        dir,
        TileCodec::BENCH,
    )
}

/// [`write_libviprs_pyramid`] in a chosen codec (#124). The unparameterised
/// function delegates here with [`TileCodec::BENCH`], so the engines and vips
/// families keep writing PNG through the same body.
pub fn write_libviprs_pyramid_as(
    src: &Raster,
    plan: &PyramidPlan,
    engine: EngineKind,
    concurrency: usize,
    budget_floor_bytes: u64,
    dir: &std::path::Path,
    codec: TileCodec,
) -> std::io::Result<std::path::PathBuf> {
    std::fs::create_dir_all(dir)?;
    let base = dir.join("pyramid");
    let sink = engine_fs_sink_as(dir, plan, codec);
    let observer = Arc::new(CollectingObserver::new());
    let mut builder = EngineBuilder::new(src, plan.clone(), &sink)
        .with_engine(engine)
        .with_config(EngineConfig::default().with_concurrency(concurrency))
        .with_observer_arc(observer);
    // The streaming / mapreduce engines are budget-driven; bound them exactly
    // as their timed `bench_*` paths do — size the floor up to admit the
    // worst-case tile-aligned strip so the strict `BudgetPolicy::Error` does not
    // trip on a large canvas and silently skip the spot-check (issue #38
    // review). The monolithic engine ignores the budget.
    if matches!(engine, EngineKind::Streaming | EngineKind::MapReduce) {
        let budget = streaming_budget_for(
            budget_floor_bytes,
            plan.canvas_width,
            plan.tile_size,
            src.format().bytes_per_pixel() as u32,
        );
        builder = builder
            .with_memory_budget(budget)
            .with_budget_policy(BudgetPolicy::Error);
    }
    builder
        .run()
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(base)
}

/// Generate a libvips `dzsave` pyramid from a pre-written PNG (`png_path`) into
/// `dir` and return the DeepZoom tiles root (`dir/pyramid_files`). `None` if
/// `vips` fails or is absent.
///
/// Companion to [`write_libviprs_pyramid`] for the output-equivalence
/// spot-check: same tile size, `overlap 0`, and [`BENCH_TILE_SUFFIX`] codec as
/// the timed libvips CLI path, so the two pyramids are directly comparable.
pub fn write_libvips_pyramid(
    png_path: &std::path::Path,
    dir: &std::path::Path,
    tile_size: u32,
) -> Option<std::path::PathBuf> {
    let _ = std::fs::create_dir_all(dir);
    let dz_path = dir.join("pyramid");
    let output = Command::new("vips")
        .arg("dzsave")
        .arg(png_path)
        .arg(&dz_path)
        .args([
            "--tile-size",
            &tile_size.to_string(),
            "--overlap",
            "0",
            "--suffix",
            BENCH_TILE_SUFFIX,
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        eprintln!(
            "vips dzsave failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        return None;
    }
    let files = dir.join("pyramid_files");
    files.is_dir().then_some(files)
}

/// Check whether the `vips` CLI is available on the system.
pub fn vips_available() -> bool {
    Command::new("vips")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Run libvips `dzsave` via the CLI and collect metrics.
///
/// Shells out to `vips dzsave` with the same tile parameters, measures
/// wall time and peak RSS (via `/usr/bin/time` on macOS, or `time -v` on
/// Linux). Counts output tiles by listing the output directory.
///
/// The `png_path` must point to a pre-written PNG file (use [`write_temp_png`]).
/// The concurrency parameter maps to `VIPS_CONCURRENCY`.
pub fn bench_libvips(
    png_path: &std::path::Path,
    width: u32,
    height: u32,
    tile_size: u32,
    concurrency: usize,
    label: &str,
) -> Option<RunMetrics> {
    let out_dir = std::env::temp_dir()
        .join("libviprs-bench")
        .join(format!("vips_{}_{label}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out_dir);
    std::fs::create_dir_all(&out_dir).unwrap();

    let dz_path = out_dir.join("pyramid");

    // Run vips dzsave with /usr/bin/time to capture peak RSS
    let conc_str = concurrency.max(1).to_string();
    let ts_str = tile_size.to_string();

    let start = Instant::now();

    // Try GNU time first (Linux), fall back to BSD time (macOS)
    let output = if cfg!(target_os = "macos") {
        Command::new("/usr/bin/time")
            .args(["-l", "vips", "dzsave"])
            .arg(png_path)
            .arg(&dz_path)
            .args([
                "--tile-size",
                &ts_str,
                "--overlap",
                "0",
                "--suffix",
                BENCH_TILE_SUFFIX,
            ])
            .env("VIPS_CONCURRENCY", &conc_str)
            .output()
    } else {
        Command::new("/usr/bin/time")
            .args(["-v", "vips", "dzsave"])
            .arg(png_path)
            .arg(&dz_path)
            .args([
                "--tile-size",
                &ts_str,
                "--overlap",
                "0",
                "--suffix",
                BENCH_TILE_SUFFIX,
            ])
            .env("VIPS_CONCURRENCY", &conc_str)
            .output()
    };

    let wall_time = start.elapsed();

    let output = match output {
        Ok(o) if o.status.success() => o,
        Ok(o) => {
            eprintln!("vips dzsave failed: {}", String::from_utf8_lossy(&o.stderr));
            let _ = std::fs::remove_dir_all(&out_dir);
            return None;
        }
        Err(e) => {
            eprintln!("failed to run vips: {e}");
            let _ = std::fs::remove_dir_all(&out_dir);
            return None;
        }
    };

    // Parse peak RSS from /usr/bin/time stderr output
    let stderr = String::from_utf8_lossy(&output.stderr);
    let peak_memory_bytes = if cfg!(target_os = "macos") {
        // macOS: "  NNN  peak memory footprint" (bytes)
        // or "  NNN  maximum resident set size" (bytes)
        stderr
            .lines()
            .find_map(|line| {
                let line = line.trim();
                if line.contains("peak memory footprint")
                    || line.contains("maximum resident set size")
                {
                    line.split_whitespace().next()?.parse::<u64>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0)
    } else {
        // Linux: "Maximum resident set size (kbytes): NNN"
        stderr
            .lines()
            .find_map(|line| {
                if line.contains("Maximum resident set size") {
                    line.split(':')
                        .nth(1)?
                        .trim()
                        .parse::<u64>()
                        .ok()
                        .map(|kb| kb * 1024)
                } else {
                    None
                }
            })
            .unwrap_or(0)
    };

    // Count output tiles — PNG only, so the libvips `vips-properties.xml`
    // sidecar does not inflate the count (issue #158).
    let tiles_dir = out_dir.join("pyramid_files");
    let per_level_tiles = if tiles_dir.exists() {
        per_level_png_tiles(&tiles_dir)
    } else {
        Vec::new()
    };
    let tiles_produced: u64 = per_level_tiles.iter().sum();
    let levels_processed = per_level_tiles.len() as u32;

    // Cleanup
    let _ = std::fs::remove_dir_all(&out_dir);

    Some(RunMetrics {
        label: label.to_string(),
        width,
        height,
        engine: "libvips".to_string(),
        measurement_path: "cli".to_string(),
        wall_time,
        // libvips exposes no engine-internal working-set counter, so the
        // tracked column is left at 0 and only the RSS column is populated.
        tracked_memory_bytes: 0,
        peak_rss_bytes: peak_memory_bytes,
        stats: None,
        per_level_tiles,
        // libvips writes through `dzsave` into a directory this crate does not
        // own, so nothing here walked one.
        artefact: None,
        equivalence_psnr_db: None,
        tiles_produced,
        levels_processed,
        tiles_skipped: 0,
        strips: 0,
        batches: 0,
        inflight_strips: 0,
        concurrency,
        memory_budget_bytes: 0,
    })
}

/// RAII wrapper around a no-copy `VipsImage` created from a [`Raster`]'s
/// pixel buffer.
///
/// `vips_image_new_from_memory` does **not** copy: the returned image
/// aliases the raster's bytes. This guard borrows the raster for `'a`, so
/// the image handle cannot outlive the buffer it points into, and it
/// unrefs the image on drop. The borrow is enforced at compile time:
///
/// ```compile_fail
/// use libviprs_bench::{gradient_raster, VipsImageGuard};
/// let guard;
/// {
///     let raster = gradient_raster(8, 8);
///     guard = VipsImageGuard::from_raster(&raster).unwrap();
/// } // `raster` dropped here, but `guard` still borrows it
/// let _ = guard.as_ptr();
/// ```
#[cfg(feature = "libvips")]
pub struct VipsImageGuard<'a> {
    img: *mut libvips_rs::bindings::VipsImage,
    _borrow: std::marker::PhantomData<&'a [u8]>,
}

#[cfg(feature = "libvips")]
impl<'a> VipsImageGuard<'a> {
    /// Wrap `src` as a no-copy `VipsImage`. Returns `None` if libvips
    /// rejects the buffer. The returned guard borrows `src` for `'a`.
    pub fn from_raster(src: &'a Raster) -> Option<Self> {
        let w = src.width() as i32;
        let h = src.height() as i32;
        // RGB8 = 3 bands, RGBA8 = 4 bands, Gray8 = 1 band
        let bands = src.format().bytes_per_pixel() as i32;
        let data = src.data();
        // SAFETY: `data` is borrowed for `'a` and outlives the returned
        // guard, so the aliased buffer stays valid for the image's life;
        // we pass its true byte length and vips reads only within it.
        let img = unsafe {
            libvips_rs::bindings::vips_image_new_from_memory(
                data.as_ptr() as *const std::ffi::c_void,
                data.len() as u64,
                w,
                h,
                bands,
                libvips_rs::bindings::VipsBandFormat_VIPS_FORMAT_UCHAR,
            )
        };
        if img.is_null() {
            eprintln!("vips_image_new_from_memory failed");
            return None;
        }
        Some(Self {
            img,
            _borrow: std::marker::PhantomData,
        })
    }

    /// Raw `VipsImage` pointer, valid for the lifetime of this guard.
    pub fn as_ptr(&self) -> *mut libvips_rs::bindings::VipsImage {
        self.img
    }
}

#[cfg(feature = "libvips")]
impl Drop for VipsImageGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: `img` is a non-null `VipsImage` for which this guard
        // holds exactly one reference, released here.
        unsafe {
            libvips_rs::bindings::g_object_unref(self.img as *mut std::ffi::c_void);
        }
    }
}

/// Run libvips dzsave in-process via FFI bindings (requires `libvips` feature).
///
/// Creates a `VipsImage` from the raw pixel buffer, runs `dzsave` to a temp
/// directory, and measures wall time + counts output tiles. This avoids the
/// process-spawn and PNG decode overhead of the CLI path, giving a fair
/// comparison of the tiling pipelines.
///
/// Falls back to the CLI path when the `libvips` feature is not enabled.
#[cfg(feature = "libvips")]
pub fn bench_libvips_inprocess(
    src: &Raster,
    tile_size: u32,
    concurrency: usize,
    label: &str,
) -> Option<RunMetrics> {
    use libvips_rs::VipsApp;
    use std::ffi::CString;

    // Initialize libvips once. A `OnceLock` gives a sound, process-wide
    // handle without an aliased `static mut` global (see #152).
    static APP: std::sync::OnceLock<VipsApp> = std::sync::OnceLock::new();
    let app = APP.get_or_init(|| VipsApp::new("bench", false).unwrap());
    app.concurrency_set(concurrency.max(1) as i32);

    // Wrap the raster as a no-copy `VipsImage`. The guard borrows `src`,
    // so the image handle cannot outlive the buffer it aliases; it unrefs
    // the image on drop.
    let img_guard = VipsImageGuard::from_raster(src)?;
    let img = img_guard.as_ptr();

    // dzsave to temp directory
    let out_dir = std::env::temp_dir()
        .join("libviprs-bench")
        .join(format!("vips_inproc_{}_{label}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out_dir);
    std::fs::create_dir_all(&out_dir).unwrap();

    let dz_path = out_dir.join("pyramid");
    let dz_path_c = CString::new(dz_path.to_str().unwrap()).unwrap();
    // Same tile codec as the libviprs `FsSink` and the libvips CLI path — the
    // in-process path historically wrote `.raw`, which meant "libvips" rows
    // secretly skipped PNG tile encoding that both other paths paid (issue
    // #153). Encode PNG here too so the codec is identical everywhere.
    let suffix_c = CString::new(BENCH_TILE_SUFFIX).unwrap();
    let tile_size_c = CString::new("tile-size").unwrap();
    let overlap_c = CString::new("overlap").unwrap();
    let suffix_opt_c = CString::new("suffix").unwrap();

    let start = Instant::now();
    let ret = unsafe {
        libvips_rs::bindings::vips_dzsave(
            img,
            dz_path_c.as_ptr(),
            tile_size_c.as_ptr(),
            tile_size as i32,
            overlap_c.as_ptr(),
            0i32,
            suffix_opt_c.as_ptr(),
            suffix_c.as_ptr(),
            std::ptr::null::<std::ffi::c_void>(),
        )
    };
    let wall_time = start.elapsed();

    // `img_guard` unrefs the VipsImage when it drops at the end of scope.

    if ret != 0 {
        eprintln!("vips_dzsave failed (return code {ret})");
        let _ = std::fs::remove_dir_all(&out_dir);
        return None;
    }

    // Count tiles — PNG only (issue #158).
    let tiles_dir = out_dir.join("pyramid_files");
    let per_level_tiles = if tiles_dir.exists() {
        per_level_png_tiles(&tiles_dir)
    } else {
        Vec::new()
    };
    let tiles_produced: u64 = per_level_tiles.iter().sum();
    let levels_processed = per_level_tiles.len() as u32;

    // Measure peak RSS of the current process. This is a process-wide
    // high-water mark (see `RunMetrics::peak_rss_mb`), and libvips exposes no
    // internal working-set counter, so the tracked column stays 0.
    let peak_rss_bytes = get_peak_rss();

    let _ = std::fs::remove_dir_all(&out_dir);

    Some(RunMetrics {
        label: label.to_string(),
        width: src.width(),
        height: src.height(),
        engine: "libvips".to_string(),
        measurement_path: "ffi".to_string(),
        wall_time,
        tracked_memory_bytes: 0,
        peak_rss_bytes,
        stats: None,
        per_level_tiles,
        // Same as the CLI path: no sink of ours to walk.
        artefact: None,
        equivalence_psnr_db: None,
        tiles_produced,
        levels_processed,
        tiles_skipped: 0,
        strips: 0,
        batches: 0,
        inflight_strips: 0,
        concurrency,
        memory_budget_bytes: 0,
    })
}

/// Get current process peak RSS in bytes (`getrusage(RUSAGE_SELF)`).
pub fn get_peak_rss() -> u64 {
    #[cfg(target_os = "macos")]
    {
        use std::mem::MaybeUninit;
        let mut rusage = MaybeUninit::<libc::rusage>::uninit();
        let ret = unsafe { libc::getrusage(libc::RUSAGE_SELF, rusage.as_mut_ptr()) };
        if ret == 0 {
            let rusage = unsafe { rusage.assume_init() };
            // macOS reports ru_maxrss in bytes
            rusage.ru_maxrss as u64
        } else {
            0
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::mem::MaybeUninit;
        let mut rusage = MaybeUninit::<libc::rusage>::uninit();
        let ret = unsafe { libc::getrusage(libc::RUSAGE_SELF, rusage.as_mut_ptr()) };
        if ret == 0 {
            let rusage = unsafe { rusage.assume_init() };
            // Linux reports ru_maxrss in kilobytes
            rusage.ru_maxrss as u64 * 1024
        } else {
            0
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        0
    }
}

/// Recursively count only `*.png` tiles under `dir`.
///
/// The DeepZoom `_files` tree that both libvips `dzsave` and the libviprs
/// [`FsSink`] emit also contains non-tile sidecars — libvips writes a
/// `vips-properties.xml` per output. Counting every file (the old
/// behaviour) inflated the libvips tile count by those sidecars, so the
/// libvips "tiles produced" — and every throughput/efficiency figure
/// derived from it — was overstated (issue #158). Restricting the walk to
/// the actual tile codec ([`BENCH_TILE_SUFFIX`]) puts every engine on the
/// same tile basis.
pub fn count_png_tiles(dir: &std::path::Path) -> u64 {
    let mut count = 0u64;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                count += count_png_tiles(&path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("png") {
                count += 1;
            }
        }
    }
    count
}

/// PNG tiles produced per pyramid level, ordered by numeric level name.
///
/// `tiles_dir` is the DeepZoom `<name>_files` directory. Each immediate
/// subdirectory is one pyramid level (`0`, `1`, `2`, …); the returned vec
/// is the `*.png` tile count of each, sorted by level index. This is the
/// per-level grid the cross-engine output-equivalence gate compares.
pub fn per_level_png_tiles(tiles_dir: &std::path::Path) -> Vec<u64> {
    let mut levels: Vec<(u32, u64)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(tiles_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let idx = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.parse::<u32>().ok())
                    .unwrap_or(u32::MAX);
                levels.push((idx, count_png_tiles(&path)));
            }
        }
    }
    levels.sort_by_key(|(idx, _)| *idx);
    levels.into_iter().map(|(_, c)| c).collect()
}

/// Run the family's engines across a matrix of image sizes and concurrency
/// levels, in-process.
///
/// `streaming_budget_floor_bytes` is the streaming / mapreduce budget *floor*;
/// each cell sizes it up per canvas via [`streaming_budget_for`] (issue #38).
pub fn comparison_suite(
    family: family::Family,
    sizes: &[(u32, u32)],
    concurrency_levels: &[usize],
    tile_size: u32,
    streaming_budget_floor_bytes: u64,
) -> Vec<RunMetrics> {
    let mut results = Vec::new();

    // The family decides whether libvips is measured, not the environment. A
    // libviprs-only family on a box that happens to have `vips` on PATH must
    // measure the same three engines as one on a box that does not (issue #64).
    let has_vips = family.measures_libvips() && vips_available();
    if family.measures_libvips() {
        if has_vips {
            eprintln!("libvips CLI detected — including in benchmarks");
        } else {
            eprintln!("libvips CLI not found — skipping libvips benchmarks");
        }
    }

    for &(w, h) in sizes {
        let src = gradient_raster(w, h);
        let planner = PyramidPlanner::new(w, h, tile_size, 0, Layout::DeepZoom).unwrap();
        let plan = planner.plan();

        // Write temp PNG once per image size for libvips
        let png_path = if has_vips {
            Some(write_temp_png(&src))
        } else {
            None
        };

        for &conc in concurrency_levels {
            let label = format!("{w}x{h}_c{conc}");

            // Fail-soft: an engine fault degrades that one cell to a skipped
            // (warned) row rather than aborting the whole sweep, mirroring the
            // child-process driver, and routed through the shared
            // `skip_on_engine_fault` so every driver logs in one voice (#46).
            let mono_label = format!("{label}_mono");
            if let Some(mono) = skip_on_engine_fault(
                &mono_label,
                bench_monolithic(&src, &plan, conc, &mono_label),
            ) {
                results.push(mono);
            }

            let stream_label = format!("{label}_stream");
            if let Some(stream) = skip_on_engine_fault(
                &stream_label,
                bench_streaming(
                    &src,
                    &plan,
                    conc,
                    streaming_budget_floor_bytes,
                    &stream_label,
                ),
            ) {
                results.push(stream);
            }

            let mr_label = format!("{label}_mr");
            if let Some(mr) = skip_on_engine_fault(
                &mr_label,
                bench_mapreduce(&src, &plan, conc, streaming_budget_floor_bytes, &mr_label),
            ) {
                results.push(mr);
            }

            // libvips: prefer in-process FFI when available, fall back to CLI.
            // `vips_done` is only reassigned under the `libvips` feature.
            #[cfg_attr(not(feature = "libvips"), allow(unused_mut))]
            let mut vips_done = !family.measures_libvips();
            #[cfg(feature = "libvips")]
            if family.measures_libvips()
                && let Some(vips) =
                    bench_libvips_inprocess(&src, tile_size, conc, &format!("{label}_vips"))
            {
                results.push(vips);
                vips_done = true;
            }
            if !vips_done
                && let Some(ref png) = png_path
                && let Some(vips) =
                    bench_libvips(png, w, h, tile_size, conc, &format!("{label}_vips"))
            {
                results.push(vips);
            }
        }

        // Clean up temp PNG
        if let Some(ref png) = png_path {
            let _ = std::fs::remove_file(png);
        }
    }

    results
}

/// Units + direction legend shared by every human-readable comparison table so
/// no metric's unit or better-direction is ever left to a guess (#25). The
/// primary throughput metric is TILES per second — pyramid tiles
/// ([`BENCH_TILE_SIZE`] px), never pixels.
///
/// Deliberately does NOT assert the warm-median measurement policy: that is a
/// property of the CALLER's measurement path, not of the data a renderer sees.
/// [`comparison_table`] appends [`COMPARISON_TABLE_WARM_NOTE`] separately, and
/// only when every row actually carries multi-iteration stats, so a caller that
/// renders single-run or cold metrics never emits a false "warm medians" line
/// (#25 review).
pub const COMPARISON_TABLE_LEGEND: &str = concat!(
    "Units & direction (T = pyramid tiles, never pixels):\n",
    "  Time (ms) / Tracked MB / RSS MB ............ lower is better\n",
    "  T/s        = tiles written per second (throughput) ......... higher is better\n",
    "  T/s/RSS-MB = throughput per peak-RSS MB (memory efficiency)  higher is better\n",
    "  RSS-MB\u{00b7}s/tile = RSS-MB-seconds per tile (resource cost) ..... lower is better\n",
    "Tracked MB is libviprs-internal (0 for libvips); RSS MB is the cross-engine peak.\n",
);

/// The warm-median measurement-policy line, appended after
/// [`COMPARISON_TABLE_LEGEND`] by [`comparison_table`] only when every rendered
/// row carries multi-iteration stats (the warm harness path). Kept separate from
/// the units legend so single-run / cold renders don't claim a warm median they
/// don't have (#25 review).
pub const COMPARISON_TABLE_WARM_NOTE: &str = "Figures are warm medians (warm-ups discarded).\n";

/// Insert ASCII thousands separators into an integer: `349525` → `"349,525"`.
/// Keeps large tile / throughput counts legible in the fixed-width text tables
/// (#25). Named for what it does (format a `u64` with grouping separators)
/// rather than the ambiguous bare `thousands`.
pub fn format_thousands(n: u64) -> String {
    let digits = n.to_string();
    let bytes = digits.as_bytes();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Render the engine comparison table — header, one row per run, and a
/// units/direction legend — as a String.
///
/// Shared by the stdout [`print_comparison_table`] and the committed
/// `report/comparison_table.txt` so the two never drift and both carry the
/// legend that pins every metric's unit and better-direction (#25). Tile and
/// throughput counts read with thousands separators.
pub fn comparison_table(results: &[RunMetrics]) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    // Tiles / T/s are width-11 (not 8): with thousands separators a 7-figure
    // count formats to 9 chars ("1,048,576"), which a width-8 field would not
    // pad but also would not truncate — overflowing and shifting every later
    // column on that row. Width 11 fits grouped values through the millions
    // (#25 review).
    let _ = writeln!(
        out,
        "{:<24} {:<12} {:>10} {:>12} {:>10} {:>11} {:>11} {:>10} {:>12}",
        "Label",
        "Engine",
        "Time (ms)",
        "Tracked MB",
        "RSS MB",
        "Tiles",
        "T/s",
        "T/s/RSS-MB",
        "RSS-MB\u{00b7}s/tile",
    );
    let _ = writeln!(out, "{}", "-".repeat(118));
    for r in results {
        let _ = writeln!(
            out,
            "{:<24} {:<12} {:>10.1} {:>12.2} {:>10.2} {:>11} {:>11} {:>10.1} {:>12.4}",
            r.label,
            r.engine,
            r.wall_time_ms(),
            r.tracked_memory_mb(),
            r.peak_rss_mb(),
            format_thousands(r.tiles_produced),
            format_thousands(r.tiles_per_second().round() as u64),
            r.tiles_per_second_per_mb(),
            r.resource_cost_per_tile(),
        );
    }
    // The unit/direction legend is always valid, so always append it. The
    // warm-median policy line is only true when every row carries
    // multi-iteration stats (the warm harness path), so gate it on
    // all-rows-have-stats — a future single-run/cold caller must not emit a
    // false "warm medians" claim (#25 review).
    out.push_str(COMPARISON_TABLE_LEGEND);
    if results.iter().all(|r| r.stats.is_some()) {
        out.push_str(COMPARISON_TABLE_WARM_NOTE);
    }
    out
}

/// Print the comparison table (with its units/direction legend) to stdout.
pub fn print_comparison_table(results: &[RunMetrics]) {
    print!("{}", comparison_table(results));
}

/// Group results by config key (width × height × concurrency).
///
/// Returns groups in insertion order, each containing all engine runs
/// for that configuration. Works with 3 or 4 engines.
pub fn grouped_results(results: &[RunMetrics]) -> Vec<Vec<&RunMetrics>> {
    let mut map: std::collections::BTreeMap<String, Vec<&RunMetrics>> =
        std::collections::BTreeMap::new();
    for r in results {
        let key = format!("{}x{}_c{}", r.width, r.height, r.concurrency);
        map.entry(key).or_default().push(r);
    }
    map.into_values().collect()
}

/// Load benchmark history from disk.
///
/// A missing file is not an error: there's simply no history yet, so I
/// return an empty vec. A file that exists but fails to parse *is* an
/// error, surfaced to the caller instead of swallowed. The previous
/// `unwrap_or_default()` turned a corrupt file into an empty vec, and
/// the very next [`save_history`] then overwrote the file with only the
/// current run, silently destroying every accumulated snapshot. Callers
/// must treat `Err` as "leave the existing file untouched".
pub fn load_history(path: &std::path::Path) -> Result<Vec<BenchmarkSnapshot>, String> {
    match std::fs::read_to_string(path) {
        Ok(json) => {
            let mut history: Vec<BenchmarkSnapshot> = serde_json::from_str(&json)
                .map_err(|e| format!("couldn't parse benchmark history {}: {e}", path.display()))?;
            for snap in &mut history {
                migrate_snapshot(snap);
            }
            Ok(history)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!(
            "couldn't read benchmark history {}: {e}",
            path.display()
        )),
    }
}

/// Migrate a just-deserialized snapshot forward to
/// [`CURRENT_SCHEMA_VERSION`] in place.
///
/// Older history files (schema 0) used the field name `peak_memory_bytes`
/// for what is now `tracked_memory_bytes` (handled by the serde alias) and
/// had **no** RSS column, so `peak_rss_bytes` defaults to 0 ("unknown").
/// They also wrote run labels space-separated ("1024x1024 c0 monolithic")
/// rather than the current underscore form ("1024x1024_c0_monolithic"),
/// which broke every `starts_with("{w}x{h}_c{c}")` filter in the
/// history/cross-version pipeline. Normalize both here so a single load
/// path serves every file version.
pub fn migrate_snapshot(snap: &mut BenchmarkSnapshot) {
    for run in &mut snap.runs {
        run.label = normalize_run_label(&run.label);
    }
    // Schema 3 (issue #64): a snapshot names its family. Everything written
    // before it came out of the one benchmark this crate had, the libvips
    // comparison, so that is what those snapshots are — leaving the field empty
    // would let `push_snapshot` wave them into any family's history.
    if snap.family.trim().is_empty() {
        snap.family = LEGACY_SNAPSHOT_FAMILY.to_string();
    }
    if snap.schema_version < CURRENT_SCHEMA_VERSION {
        snap.schema_version = CURRENT_SCHEMA_VERSION;
    }
}

/// Append `snapshot` to `history`, refusing to mix families in one file.
///
/// A history file is a time series, and a trend only means anything if every
/// point in it measured the same thing. `engines` measures three engines and
/// `vips` measures four on the identical sizes, so appending one to the other
/// yields a chart where an engine appears and disappears between runs and the
/// executive verdict compares a ratio against a libvips row that is present in
/// half the snapshots. Each family writes into its own
/// [`report_dir`](crate::family::Family::report_dir), so crossing the streams
/// takes a deliberate `--report-dir`, and this is the guard that catches it.
///
/// # Errors
/// Returns a message naming both families when `snapshot` does not belong to
/// the family the existing snapshots do. `history` is left untouched.
pub fn push_snapshot(
    history: &mut Vec<BenchmarkSnapshot>,
    snapshot: BenchmarkSnapshot,
) -> Result<(), String> {
    if snapshot.family.trim().is_empty() {
        return Err(
            "refusing to append a snapshot that names no family: an unlabelled snapshot merges \
             into any family's history and invents a trend across two different engine sets"
                .to_string(),
        );
    }
    if let Some(existing) = history.iter().find(|s| s.family != snapshot.family) {
        return Err(format!(
            "refusing to append a `{}` snapshot to a history of `{}` snapshots: the two families \
             measure different engine sets, so one trend line across both is not a trend. Each \
             family writes under report/<family>/, so point this run at its own history file.",
            snapshot.family, existing.family
        ));
    }
    history.push(snapshot);
    Ok(())
}

/// Normalize a legacy space-separated run label to the current
/// underscore form. `"1024x1024 c0 monolithic"` → `"1024x1024_c0_monolithic"`.
/// Labels already in the current form (no spaces) pass through unchanged.
pub fn normalize_run_label(label: &str) -> String {
    if !label.contains(' ') {
        return label.to_string();
    }
    label.split_whitespace().collect::<Vec<_>>().join("_")
}

/// Version of the *measured* `libviprs` core crate, captured at build
/// time from `../libviprs/Cargo.toml` (see `build.rs`). Falls back to
/// `"unknown"` if the build script could not stamp it.
pub fn core_version() -> &'static str {
    option_env!("LIBVIPRS_CORE_VERSION").unwrap_or("unknown")
}

/// Short git SHA of the measured core crate's checkout, captured at
/// build time. `"unknown"` when git could not resolve it.
pub fn core_git_sha() -> &'static str {
    option_env!("LIBVIPRS_CORE_GIT_SHA").unwrap_or("unknown")
}

/// Persist the full history to `path` atomically.
///
/// The history file is the canonical accumulation of every recorded run, so a
/// partial write must never be able to truncate it: a crash or `ENOSPC` between
/// `open`-for-truncate and the final `write` (what the previous
/// `fs::write(path, …)` did) would leave a mangled file and lose the lot. This
/// serializes to a sibling temp file in the *same directory* and `rename`s it
/// into place — `rename` is atomic on POSIX, so a reader (and a crash) sees
/// either the complete old file or the complete new one, never a torn one.
///
/// # Errors
/// Returns the rendered IO/serialization error if the temp file cannot be
/// written, flushed, or renamed. The destination is left untouched on error, so
/// callers can surface the failure and keep the prior history intact. The
/// version-matrix runner writes this file once per version, so hardening the
/// primitive here protects the tool that exercises it the hardest (issue #19).
pub fn save_history(path: &std::path::Path, history: &[BenchmarkSnapshot]) -> Result<(), String> {
    use std::io::Write as _;

    let json = serde_json::to_string_pretty(history)
        .map_err(|e| format!("couldn't serialize benchmark history: {e}"))?;

    // Temp sibling in the same directory so the final `rename` is a same-filesystem
    // (hence atomic) move rather than a cross-device copy.
    let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let tmp = dir.join(format!(
        ".{}.tmp.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("benchmark_history.json"),
        std::process::id()
    ));

    let mut f = std::fs::File::create(&tmp)
        .map_err(|e| format!("couldn't create temp history {}: {e}", tmp.display()))?;
    f.write_all(json.as_bytes())
        .and_then(|()| f.flush())
        .map_err(|e| format!("couldn't write temp history {}: {e}", tmp.display()))?;
    drop(f);

    std::fs::rename(&tmp, path).map_err(|e| {
        // Best effort: don't leave the temp file lying around on a failed rename.
        let _ = std::fs::remove_file(&tmp);
        format!("couldn't move history into place {}: {e}", path.display())
    })
}

/// Create a `BenchmarkSnapshot` from current run metrics, tagged with the
/// core version/SHA this harness was built against (`build.rs` stamps).
///
/// Takes the [`Provenance`](provenance::Provenance) as a parameter rather than
/// capturing it here, so the caller controls the sampling instant: the dynamic
/// load/thermal axes (#25) must be sampled at a well-defined moment (the
/// `report` binary captures once, before any timed work, and passes that same
/// value here) instead of re-captured fresh after a CPU-saturating run — which
/// would record the tail of the benchmark's own load curve and disagree with the
/// figure the run printed and wrote to `comparison_table.txt` (#25 review).
pub fn create_snapshot(
    family: family::Family,
    provenance: provenance::Provenance,
    runs: Vec<RunMetrics>,
    tile_size: u32,
    memory_budget_bytes: u64,
) -> BenchmarkSnapshot {
    create_snapshot_for(
        family,
        provenance,
        core_version(),
        core_git_sha(),
        runs,
        tile_size,
        memory_budget_bytes,
    )
}

/// Create a `BenchmarkSnapshot` tagged with an *explicit* measured core
/// version + short SHA, rather than this process's compile-time stamps.
///
/// The version-matrix runner ([`version_matrix`]) needs this: it drives a
/// *separately built* harness per tag, so the version/SHA a snapshot should
/// carry is the one it resolved from that tag's worktree, not the version this
/// driver binary was itself compiled against. The environment fingerprint is
/// captured live from the current host/toolchain by the caller and passed in as
/// `provenance` (one capture per run — see [`create_snapshot`]).
pub fn create_snapshot_for(
    family: family::Family,
    provenance: provenance::Provenance,
    version: &str,
    git_sha: &str,
    runs: Vec<RunMetrics>,
    tile_size: u32,
    memory_budget_bytes: u64,
) -> BenchmarkSnapshot {
    BenchmarkSnapshot {
        schema_version: CURRENT_SCHEMA_VERSION,
        family: family.as_str().to_string(),
        provenance,
        version: version.to_string(),
        git_sha: git_sha.to_string(),
        timestamp: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        tile_size,
        memory_budget_bytes,
        runs,
    }
}

/// Build the executive verdict table.
///
/// For each `(w × h, concurrency)` configuration: which engine wins on wall
/// time, peak RSS, and memory efficiency, and every engine's ratio versus
/// libvips **in the same snapshot** (so the comparison is never against a
/// libvips number measured on a different day/machine). A ratio < 1 on wall
/// time / RSS means "faster / leaner than libvips"; > 1 on efficiency means
/// "more tiles/s/MB than libvips".
pub fn executive_verdict(results: &[RunMetrics]) -> String {
    use std::fmt::Write as _;
    let groups = grouped_results(results);
    // A libviprs-only family has no libvips row, so the two ratio columns have
    // nothing to divide by. Printing them full of `-` under a header that
    // promises "ratios vs libvips" reads as a failed comparison rather than a
    // run that was never comparing (issue #64), so the whole libvips apparatus
    // comes off when no row carries it.
    let has_vips_row = results.iter().any(|r| r.engine == "libvips");
    let mut out = String::new();
    out.push_str("=== Executive verdict (per configuration) ===\n");
    out.push_str(
        "T = pyramid tiles (never pixels). wall (ms) & RSS (MB): lower is better. \
         eff = throughput per peak-RSS MB (T/s/RSS-MB): higher is better.\n",
    );
    if has_vips_row {
        out.push_str(
            "Ratios are vs libvips in the SAME snapshot: wall/RSS <1 beats libvips; eff >1 \
             beats libvips.\n",
        );
    } else {
        out.push_str(
            "libviprs engines only: the engines are ranked against each other, with no \
             libvips column to divide by.\n",
        );
    }
    out.push('\n');
    // The efficiency column names its full RSS-MB basis ("eff T/s/RSS-MB"), not
    // the ambiguous "T/s/MB", and is widened to 14 to fit it (#25 review).
    if has_vips_row {
        out.push_str(&format!(
            "{:<16} {:<12} {:>12} {:>12} {:>14} {:>12} {:>12}\n",
            "Config", "Engine", "wall ms", "RSS MB", "eff T/s/RSS-MB", "wall/vips", "RSS/vips",
        ));
        out.push_str(&format!("{}\n", "-".repeat(94)));
    } else {
        out.push_str(&format!(
            "{:<16} {:<12} {:>12} {:>12} {:>14}\n",
            "Config", "Engine", "wall ms", "RSS MB", "eff T/s/RSS-MB",
        ));
        out.push_str(&format!("{}\n", "-".repeat(68)));
    }

    for group in &groups {
        let cfg = format!(
            "{}x{} c{}",
            group[0].width, group[0].height, group[0].concurrency
        );
        let vips = group.iter().find(|r| r.engine == "libvips");
        let vips_wall = vips.map(|v| v.wall_time_ms()).filter(|v| *v > 0.0);
        let vips_rss = vips.map(|v| v.peak_rss_mb()).filter(|v| *v > 0.0);

        // Winners on each axis.
        let win_wall = group
            .iter()
            .min_by(|a, b| a.wall_time_ms().partial_cmp(&b.wall_time_ms()).unwrap())
            .map(|r| r.engine.as_str())
            .unwrap_or("-");
        let win_rss = group
            .iter()
            .filter(|r| r.peak_rss_mb() > 0.0)
            .min_by(|a, b| a.peak_rss_mb().partial_cmp(&b.peak_rss_mb()).unwrap())
            .map(|r| r.engine.as_str())
            .unwrap_or("-");
        let win_eff = group
            .iter()
            .max_by(|a, b| {
                a.tiles_per_second_per_mb()
                    .partial_cmp(&b.tiles_per_second_per_mb())
                    .unwrap()
            })
            .map(|r| r.engine.as_str())
            .unwrap_or("-");

        for (i, r) in group.iter().enumerate() {
            let cfg_col = if i == 0 { cfg.as_str() } else { "" };
            let wall_ratio = vips_wall
                .map(|v| format!("{:.2}", r.wall_time_ms() / v))
                .unwrap_or_else(|| "-".to_string());
            let rss_ratio = match (vips_rss, r.peak_rss_mb() > 0.0) {
                (Some(v), true) => format!("{:.2}", r.peak_rss_mb() / v),
                _ => "-".to_string(),
            };
            if has_vips_row {
                let _ = writeln!(
                    out,
                    "{:<16} {:<12} {:>12.1} {:>12.2} {:>14.1} {:>12} {:>12}",
                    cfg_col,
                    r.engine,
                    r.wall_time_ms(),
                    r.peak_rss_mb(),
                    r.tiles_per_second_per_mb(),
                    wall_ratio,
                    rss_ratio,
                );
            } else {
                let _ = writeln!(
                    out,
                    "{:<16} {:<12} {:>12.1} {:>12.2} {:>14.1}",
                    cfg_col,
                    r.engine,
                    r.wall_time_ms(),
                    r.peak_rss_mb(),
                    r.tiles_per_second_per_mb(),
                );
            }
        }
        let _ = writeln!(
            out,
            "  -> winners: wall={win_wall}  RSS={win_rss}  efficiency={win_eff}",
        );
        out.push('\n');
    }
    out
}

/// Print a summary comparing all engines.
///
/// Shows each engine's memory efficiency and resource cost side-by-side.
pub fn print_savings_summary(results: &[RunMetrics]) {
    let groups = grouped_results(results);

    println!();
    println!(
        "{:<16} {:<12} {:>10} {:>12} {:>10} {:>11} {:>10} {:>12}",
        "Config",
        "Engine",
        "Time (ms)",
        "Tracked MB",
        "RSS MB",
        "T/s",
        "T/s/RSS-MB",
        "RSS-MB\u{00b7}s/tile",
    );
    println!("{}", "-".repeat(99));

    for group in &groups {
        let config = format!(
            "{}x{} c{}",
            group[0].width, group[0].height, group[0].concurrency
        );
        for (i, r) in group.iter().enumerate() {
            let label = if i == 0 { &config } else { "" };
            println!(
                "{:<16} {:<12} {:>10.1} {:>12.2} {:>10.2} {:>11} {:>10.1} {:>12.4}",
                label,
                r.engine,
                r.wall_time_ms(),
                r.tracked_memory_mb(),
                r.peak_rss_mb(),
                format_thousands(r.tiles_per_second().round() as u64),
                r.tiles_per_second_per_mb(),
                r.resource_cost_per_tile(),
            );
        }
        println!();
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    /// A unique scratch path under the OS temp dir, no external crate.
    fn scratch_path(tag: &str) -> std::path::PathBuf {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("libviprs_bench_{tag}_{nanos}.json"))
    }

    #[test]
    fn missing_history_file_is_empty_not_error() {
        let path = scratch_path("missing");
        // Ensure it really does not exist.
        let _ = std::fs::remove_file(&path);
        let loaded = load_history(&path).expect("missing file must be Ok(empty)");
        assert!(loaded.is_empty());
    }

    #[test]
    fn valid_history_round_trips() {
        let path = scratch_path("valid");
        let history = vec![create_snapshot(
            family::DEFAULT_FAMILY,
            provenance::Provenance::default(),
            Vec::new(),
            256,
            1_000_000,
        )];
        save_history(&path, &history).expect("save must succeed");

        let loaded = load_history(&path).expect("valid file must parse");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].version, history[0].version);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn corrupt_history_is_reported_and_left_intact() {
        let path = scratch_path("corrupt");
        // A prior run's accumulated history that happens to be corrupt.
        let corrupt = "[ { \"version\": \"0.3.1\", not-valid-json ]";
        std::fs::write(&path, corrupt).unwrap();

        // load_history must surface the error rather than silently
        // returning an empty vec (which the caller would then persist,
        // wiping the file).
        let result = load_history(&path);
        assert!(
            result.is_err(),
            "corrupt history must be an error, got {result:?}"
        );

        // And critically, load_history does not itself mutate the file:
        // the accumulated (if unreadable) history is preserved on disk
        // for repair instead of being discarded.
        let after = std::fs::read_to_string(&path).unwrap();
        assert_eq!(after, corrupt);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn label_normalization_maps_legacy_form() {
        assert_eq!(
            normalize_run_label("1024x1024 c0 monolithic"),
            "1024x1024_c0_monolithic"
        );
        // Already-current labels pass through unchanged.
        assert_eq!(normalize_run_label("512x512_c4_vips"), "512x512_c4_vips");
        // Collapses runs of whitespace.
        assert_eq!(normalize_run_label("2048x2048  c4  mr"), "2048x2048_c4_mr");
    }

    #[test]
    fn run_stats_summarize_samples() {
        // Wall samples 1..=9 ms, rss constant 10 MB.
        let samples: Vec<(f64, f64)> = (1..=9).map(|i| (i as f64, 10.0)).collect();
        let s = RunStats::from_samples(&samples);
        assert_eq!(s.n, 9);
        assert_eq!(s.wall_ms_median, 5.0);
        assert_eq!(s.wall_ms_min, 1.0);
        assert!((s.wall_ms_iqr - 4.0).abs() < 1e-9, "iqr {}", s.wall_ms_iqr);
        assert!(s.wall_ms_ci95 > 0.0);
        // Constant RSS → zero spread.
        assert_eq!(s.rss_mb_median, 10.0);
        assert_eq!(s.rss_mb_iqr, 0.0);
        assert_eq!(s.rss_mb_ci95, 0.0);
    }

    #[test]
    fn migrate_snapshot_is_idempotent_on_current_labels() {
        let mut snap = create_snapshot(
            family::DEFAULT_FAMILY,
            provenance::Provenance::default(),
            Vec::new(),
            256,
            1_000_000,
        );
        let before = snap.schema_version;
        migrate_snapshot(&mut snap);
        assert_eq!(snap.schema_version, before);
        assert_eq!(snap.schema_version, CURRENT_SCHEMA_VERSION);
    }

    #[test]
    fn snapshot_records_measured_core_version_not_the_harness() {
        // The recorded version must be the measured core crate's version
        // (from build.rs), not this bench harness's own CARGO_PKG_VERSION.
        // A regression to `env!("CARGO_PKG_VERSION")` would fail here
        // whenever core and bench versions differ (the real-world case).
        let snap = create_snapshot(
            family::DEFAULT_FAMILY,
            provenance::Provenance::default(),
            Vec::new(),
            256,
            1_000_000,
        );
        assert_eq!(snap.version, core_version());
        assert_eq!(snap.git_sha, core_git_sha());
        assert!(!snap.version.is_empty());
    }
}

#[cfg(test)]
mod budget_tests {
    use super::*;

    /// From 1024 px up the worst-case tile-aligned strip
    /// (`canvas_width × 2·tile_size × bpp`) exceeds the report's flat 1 MB
    /// budget, so [`streaming_budget_for`] must raise it to admit that strip
    /// (at 2× the single-strip pre-flight minimum) rather than let
    /// `BudgetPolicy::Error` trip.
    #[test]
    fn sized_budget_admits_worst_case_strip_at_large_width() {
        let floor = BENCH_STREAMING_BUDGET; // 1 MB, the report default
        let tile = BENCH_TILE_SIZE; // 256
        let bpp: u32 = 3; // RGB8 gradient
        let width: u32 = 1024;
        let worst_case = width as u64 * 2 * tile as u64 * bpp as u64;
        // Premise: the flat budget really is too small at this width.
        assert!(
            worst_case > floor,
            "test premise: 1024px worst-case strip must exceed the flat budget"
        );
        let budget = streaming_budget_for(floor, width, tile, bpp);
        assert!(
            budget >= worst_case,
            "sized budget {budget} must admit the worst-case strip {worst_case}"
        );
        // Exactly 2× the minimum aligned strip (the fixed pre-flight margin).
        assert_eq!(budget, worst_case * 2);
    }

    /// A small canvas whose worst-case strip already fits keeps the caller's
    /// requested floor — the budget is raised, never lowered.
    #[test]
    fn small_canvas_keeps_requested_floor() {
        let floor = BENCH_STREAMING_BUDGET;
        // 256px RGB8 at tile 256: worst-case = 256·512·3 = 393_216; 2× =
        // 786_432, still under the 1 MB floor.
        let budget = streaming_budget_for(floor, 256, BENCH_TILE_SIZE, 3);
        assert_eq!(budget, floor, "floor must win when the strip already fits");
        assert!(budget >= 256u64 * 2 * BENCH_TILE_SIZE as u64 * 3);
    }

    /// The helper sizes from the CANVAS width it is handed, and the callers hand
    /// it `plan.canvas_width` (not the source width) so it reproduces the input
    /// the engine's pre-flight gates on. A centred plan widens the canvas past a
    /// tile-unaligned source, so sizing from the canvas yields a strictly larger
    /// budget than sizing from the source width would — this pins why the call
    /// sites must pass `plan.canvas_width` (issue #38 review).
    #[test]
    fn budget_tracks_canvas_width_not_source_width() {
        let img_w: u32 = 1000; // deliberately not a multiple of the tile size
        let plan = PyramidPlanner::new(img_w, 1000, BENCH_TILE_SIZE, 0, libviprs::Layout::DeepZoom)
            .expect("plan")
            .with_centre(true)
            .plan();
        assert!(
            plan.canvas_width > img_w,
            "a centred plan pads a tile-unaligned canvas wider than the image \
             ({} vs {img_w})",
            plan.canvas_width
        );
        let floor = BENCH_STREAMING_BUDGET;
        let from_canvas = streaming_budget_for(floor, plan.canvas_width, plan.tile_size, 3);
        let from_source = streaming_budget_for(floor, img_w, plan.tile_size, 3);
        assert!(
            from_canvas >= from_source,
            "canvas-sized budget {from_canvas} must be >= source-sized {from_source}"
        );
        // The canvas-sized budget admits the strip the engine actually checks.
        let engine_gate = plan.canvas_width as u64 * 2 * plan.tile_size as u64 * 3;
        assert!(
            from_canvas >= engine_gate,
            "canvas-sized budget {from_canvas} must admit the engine gate strip \
             {engine_gate}"
        );
    }

    /// Adversarial dimensions saturate the budget large rather than overflowing
    /// to a wrapped-small value. (No constructible [`PyramidPlan`] reaches these
    /// magnitudes — the planner rejects them — so the saturation is purely
    /// defensive, keeping the helper total.)
    #[test]
    fn adversarial_dimensions_saturate_not_wrap() {
        let budget = streaming_budget_for(BENCH_STREAMING_BUDGET, u32::MAX, u32::MAX, 4);
        assert_eq!(
            budget,
            u64::MAX,
            "adversarial size must saturate the budget"
        );
        assert!(
            budget >= BENCH_STREAMING_BUDGET,
            "a saturated budget is never below the requested floor"
        );
    }
}
