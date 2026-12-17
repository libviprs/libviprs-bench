use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use libviprs_bench::provenance::OracleMatch;
use libviprs_bench::version_id::{ordered_version_keys, version_key};
use libviprs_bench::{BenchmarkSnapshot, RunMetrics};
use polars::prelude::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--store") {
        let Some(dir) = args.get(1) else {
            eprintln!("--store wants an archive suite directory, such as archive/storage");
            std::process::exit(2);
        };
        let rows = libviprs_bench::cross_version_store::read(Path::new(dir)).unwrap_or_else(|e| {
            eprintln!("error: {e}");
            std::process::exit(1);
        });
        println!(
            "| row | version | commit | arch | wall ms | peak RSS bytes | output bytes | tool version | verdict |"
        );
        println!("|---|---|---|---|---|---|---|---|---|");
        for r in &rows {
            let verdict = if r.verdicts.is_empty() {
                "baseline".to_string()
            } else {
                r.verdicts
                    .iter()
                    .map(|(metric, v)| {
                        let word = serde_json::to_value(v).ok();
                        format!(
                            "{metric} {}",
                            word.as_ref().and_then(|w| w.as_str()).unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            println!(
                "| {} | {} | {} | {} | {:.2} | {:.0} | {:.0} | {} | {} |",
                r.label,
                r.version,
                &r.commit[..r.commit.len().min(8)],
                r.arch,
                r.wall_ms,
                r.peak_rss_bytes,
                r.output_bytes,
                r.tool_version.as_deref().unwrap_or(""),
                verdict
            );
        }
        return;
    }
    let family = parse_family();
    let report_dir = family.report_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("report"));
    let history_path = report_dir.join("benchmark_history.json");

    let history = load_history(&history_path).unwrap_or_else(|e| {
        eprintln!("error: {e}");
        eprintln!();
        eprintln!("Run `cargo run --release --bin report -- --family {family}` against multiple");
        eprintln!("libviprs versions first; each run appends a snapshot to");
        eprintln!("{}.", history_path.display());
        std::process::exit(1);
    });

    if history.is_empty() {
        eprintln!("History file is empty — nothing to compare.");
        std::process::exit(1);
    }

    for snap in &history {
        if let OracleMatch::Mismatch { measured, pinned } = snap.provenance.libvips_oracle_match() {
            eprintln!(
                "WARNING: snapshot {} ({}) measured libvips {}.{} but was pinned \
                 to {}.{} — mismatched oracle (issue #33); its column is not \
                 comparable to pinned-oracle snapshots.",
                snap.version, snap.timestamp, measured.0, measured.1, pinned.0, pinned.1
            );
        }
    }

    let mut df = build_dataframe(&history)
        .unwrap_or_else(|e| panic!("failed to assemble cross-version frame: {e}"));

    df.sort_in_place(
        ["width", "height", "engine", "concurrency", "version_key"],
        SortMultipleOptions::default(),
    )
    .expect("sort failed");

    let csv_path = report_dir.join("cross_version_metrics.csv");
    write_csv(&mut df, &csv_path);

    let versions = ordered_version_keys(&history);
    let md_path = report_dir.join("cross_version_report.md");
    write_markdown_report(&df, &versions, &md_path);

    println!("Cross-version report:");
    println!("  CSV:      {}", csv_path.display());
    println!("  Markdown: {}", md_path.display());
    println!();
    println!("{} snapshots, {} rows total.", history.len(), df.height());
    if history.len() < 2 {
        println!();
        println!("note: only one snapshot in history — re-run `report` on a different");
        println!("      libviprs version to populate version-over-version deltas.");
    }
}

fn load_history(path: &Path) -> Result<Vec<BenchmarkSnapshot>, String> {
    let raw =
        fs::read_to_string(path).map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
    let mut history: Vec<BenchmarkSnapshot> = serde_json::from_str(&raw)
        .map_err(|e| format!("couldn't parse {}: {e}", path.display()))?;
    for snap in &mut history {
        libviprs_bench::migrate_snapshot(snap);
    }
    Ok(history)
}

fn build_dataframe(history: &[BenchmarkSnapshot]) -> PolarsResult<DataFrame> {
    let total: usize = history.iter().map(|s| s.runs.len()).sum();

    let mut version: Vec<String> = Vec::with_capacity(total);
    let mut git_sha: Vec<String> = Vec::with_capacity(total);
    let mut version_key_col: Vec<String> = Vec::with_capacity(total);
    let mut fingerprint: Vec<String> = Vec::with_capacity(total);
    let mut wall_ci95: Vec<f64> = Vec::with_capacity(total);
    let mut rss_ci95: Vec<f64> = Vec::with_capacity(total);
    let mut timestamp: Vec<String> = Vec::with_capacity(total);
    let mut snapshot_tile_size: Vec<u32> = Vec::with_capacity(total);
    let mut snapshot_memory_budget: Vec<u64> = Vec::with_capacity(total);
    let mut label: Vec<String> = Vec::with_capacity(total);
    let mut width: Vec<u32> = Vec::with_capacity(total);
    let mut height: Vec<u32> = Vec::with_capacity(total);
    let mut megapixels: Vec<f64> = Vec::with_capacity(total);
    let mut engine: Vec<String> = Vec::with_capacity(total);
    let mut concurrency: Vec<u32> = Vec::with_capacity(total);
    let mut wall_time_ms: Vec<f64> = Vec::with_capacity(total);
    let mut tracked_memory_mb: Vec<f64> = Vec::with_capacity(total);
    let mut peak_rss_mb: Vec<f64> = Vec::with_capacity(total);
    let mut tiles_produced: Vec<u64> = Vec::with_capacity(total);
    let mut tiles_per_second: Vec<f64> = Vec::with_capacity(total);
    let mut tiles_per_second_per_mb: Vec<f64> = Vec::with_capacity(total);

    for snap in history {
        let fp = snap.provenance.fingerprint();
        let vkey = version_key(&snap.version, &snap.git_sha);
        for run in &snap.runs {
            version.push(snap.version.clone());
            git_sha.push(snap.git_sha.clone());
            version_key_col.push(vkey.clone());
            fingerprint.push(fp.clone());
            wall_ci95.push(run.stats.as_ref().map(|s| s.wall_ms_ci95).unwrap_or(0.0));
            rss_ci95.push(run.stats.as_ref().map(|s| s.rss_mb_ci95).unwrap_or(0.0));
            timestamp.push(snap.timestamp.clone());
            snapshot_tile_size.push(snap.tile_size);
            snapshot_memory_budget.push(snap.memory_budget_bytes);
            label.push(run.label.clone());
            width.push(run.width);
            height.push(run.height);
            megapixels.push(run.width as f64 * run.height as f64 / 1_000_000.0);
            engine.push(run.engine.clone());
            concurrency.push(run.concurrency as u32);
            wall_time_ms.push(run.wall_time_ms());
            tracked_memory_mb.push(run.tracked_memory_mb());
            peak_rss_mb.push(run.peak_rss_mb());
            tiles_produced.push(run.tiles_produced);
            tiles_per_second.push(run.tiles_per_second());
            tiles_per_second_per_mb.push(run.tiles_per_second_per_mb());
        }
    }

    df!(
        "version" => version,
        "git_sha" => git_sha,
        "version_key" => version_key_col,
        "fingerprint" => fingerprint,
        "wall_ci95" => wall_ci95,
        "rss_ci95" => rss_ci95,
        "timestamp" => timestamp,
        "snapshot_tile_size" => snapshot_tile_size,
        "snapshot_memory_budget_bytes" => snapshot_memory_budget,
        "label" => label,
        "width" => width,
        "height" => height,
        "megapixels" => megapixels,
        "engine" => engine,
        "concurrency" => concurrency,
        "wall_time_ms" => wall_time_ms,
        "tracked_memory_mb" => tracked_memory_mb,
        "peak_rss_mb" => peak_rss_mb,
        "tiles_produced" => tiles_produced,
        "tiles_per_second" => tiles_per_second,
        "tiles_per_second_per_mb" => tiles_per_second_per_mb,
    )
}

fn write_csv(df: &mut DataFrame, path: &PathBuf) {
    let mut file = fs::File::create(path).expect("open csv");
    CsvWriter::new(&mut file)
        .include_header(true)
        .finish(df)
        .expect("write csv");
}

fn write_markdown_report(df: &DataFrame, versions: &[String], path: &PathBuf) {
    let mut out = String::new();
    out.push_str("# Cross-version benchmark report\n\n");
    out.push_str(
        "Generated by `cross_version` from `benchmark_history.json`. \
         Each cell shows the metric value followed by the percentage \
         delta vs the previous version. Columns are one per \
         `version@short_sha` on record, ordered by (semver, timestamp).\n\n",
    );
    out.push_str(
        "Each metric heading states its unit and its better-direction (higher- or \
         lower-is-better). Delta markers: ✅ moved in the better direction; ⚠️ regressed; \
         ≈ within the combined 95% CI (a statistical tie); `env≠` measured in a different \
         environment (not comparable — see the fingerprint).\n\n",
    );

    let sizes = unique_size_concurrency_combos(df);

    if versions.len() < 2 {
        out.push_str(
            "_Only one version in the history file — version-over-version deltas will be empty._\n\n",
        );
    }

    for (w, h, c) in &sizes {
        let mp = (*w as f64) * (*h as f64) / 1_000_000.0;
        out.push_str(&format!("## {w}×{h} ({mp:.1} MP), concurrency = {c}\n\n",));
        for metric in [
            ("wall_time_ms", "Wall time (ms)", false, "wall_ci95"),
            ("tracked_memory_mb", "Tracked working set (MB)", false, ""),
            ("peak_rss_mb", "Peak RSS (MB)", false, "rss_ci95"),
            ("tiles_per_second", "Throughput (tiles/s)", true, ""),
            (
                "tiles_per_second_per_mb",
                "Efficiency (tiles/s/RSS-MB)",
                true,
                "",
            ),
        ] {
            let (col, title, higher_is_better, ci_col) = metric;
            let direction = if higher_is_better {
                "higher is better"
            } else {
                "lower is better"
            };
            out.push_str(&format!("### {title} — {direction}\n\n"));
            out.push_str(&render_metric_table(
                df,
                *w,
                *h,
                *c,
                col,
                ci_col,
                versions,
                higher_is_better,
            ));
            out.push('\n');
        }
    }

    let mut file = fs::File::create(path).expect("open md");
    file.write_all(out.as_bytes()).expect("write md");
}

fn unique_size_concurrency_combos(df: &DataFrame) -> Vec<(u32, u32, u32)> {
    let lf = df
        .clone()
        .lazy()
        .select([col("width"), col("height"), col("concurrency")])
        .unique(None, UniqueKeepStrategy::Any);
    let frame = lf
        .sort_by_exprs(
            [col("width"), col("height"), col("concurrency")],
            SortMultipleOptions::default(),
        )
        .collect()
        .expect("collect distinct sizes");
    let widths = frame.column("width").unwrap().u32().unwrap();
    let heights = frame.column("height").unwrap().u32().unwrap();
    let concs = frame.column("concurrency").unwrap().u32().unwrap();
    (0..frame.height())
        .filter_map(|i| Some((widths.get(i)?, heights.get(i)?, concs.get(i)?)))
        .collect()
}

fn unique_string_column(df: &DataFrame, name: &str) -> Vec<String> {
    let s = df.column(name).unwrap().unique_stable().expect("unique");
    let chunked = s.str().expect("str column");
    chunked.into_iter().flatten().map(String::from).collect()
}

#[allow(clippy::too_many_arguments)]
fn render_metric_table(
    df: &DataFrame,
    w: u32,
    h: u32,
    c: u32,
    metric_col: &str,
    ci_col: &str,
    versions: &[String],
    higher_is_better: bool,
) -> String {
    let mut cols = vec![
        col("engine"),
        col("version_key"),
        col("fingerprint"),
        col(metric_col),
    ];
    if !ci_col.is_empty() {
        cols.push(col(ci_col));
    }
    let filtered = df
        .clone()
        .lazy()
        .filter(
            col("width")
                .eq(lit(w))
                .and(col("height").eq(lit(h)))
                .and(col("concurrency").eq(lit(c))),
        )
        .select(cols)
        .collect()
        .expect("filter slice");

    let engines = unique_string_column(&filtered, "engine");

    let mut out = String::new();
    out.push_str("| Engine ");
    for v in versions {
        out.push_str(&format!("| {v} "));
    }
    out.push_str("|\n");
    out.push_str("|---");
    for _ in versions {
        out.push_str("|---");
    }
    out.push_str("|\n");

    for engine in &engines {
        out.push_str(&format!("| {engine} "));
        let mut prev: Option<(f64, f64, String)> = None;
        for v in versions {
            let cell = lookup_row(&filtered, engine, v, metric_col, ci_col);
            match cell {
                Some((value, ci, fp)) => {
                    let delta_str = match &prev {
                        Some((p, prev_ci, prev_fp)) if *p != 0.0 => {
                            let d = ((value - p) / p) * 100.0;
                            let sign = if d >= 0.0 { "+" } else { "" };
                            let abs_delta = (value - p).abs();
                            let ci_sum = ci + prev_ci;
                            let arrow = if prev_fp != &fp {
                                " (env≠)"
                            } else if d.abs() < 0.05 {
                                ""
                            } else if ci_sum > 0.0 && abs_delta <= ci_sum {
                                " ≈"
                            } else if (d > 0.0) == higher_is_better {
                                " ✅"
                            } else {
                                " ⚠️"
                            };
                            format!(" ({sign}{d:.1}%{arrow})")
                        }
                        _ => String::new(),
                    };
                    out.push_str(&format!("| {value:.2}{delta_str} "));
                    prev = Some((value, ci, fp));
                }
                None => out.push_str("| — "),
            }
        }
        out.push_str("|\n");
    }
    out
}

fn lookup_row(
    df: &DataFrame,
    engine: &str,
    version_key: &str,
    metric_col: &str,
    ci_col: &str,
) -> Option<(f64, f64, String)> {
    let frame = df
        .clone()
        .lazy()
        .filter(
            col("engine")
                .eq(lit(engine))
                .and(col("version_key").eq(lit(version_key))),
        )
        .collect()
        .ok()?;
    if frame.height() == 0 {
        return None;
    }
    let value = frame.column(metric_col).ok()?.f64().ok()?.get(0)?;
    let ci = if ci_col.is_empty() {
        0.0
    } else {
        frame
            .column(ci_col)
            .ok()
            .and_then(|s| s.f64().ok().and_then(|c| c.get(0)))
            .unwrap_or(0.0)
    };
    let fp = frame
        .column("fingerprint")
        .ok()
        .and_then(|s| s.str().ok().and_then(|c| c.get(0)))
        .unwrap_or("unknown")
        .to_string();
    Some((value, ci, fp))
}

#[allow(dead_code)]
fn _ensure_uses(_: &RunMetrics) {}

fn parse_family() -> libviprs_bench::family::Family {
    let mut args = std::env::args().skip(1);
    let mut family = libviprs_bench::family::DEFAULT_FAMILY;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--family" => {
                let name = args.next().unwrap_or_else(|| {
                    eprintln!("--family wants a family name");
                    std::process::exit(2);
                });
                family = libviprs_bench::family::Family::resolve(&name).unwrap_or_else(|refusal| {
                    eprintln!("{refusal}");
                    std::process::exit(refusal.exit_code());
                });
            }
            other => {
                eprintln!("Unknown argument: {other}");
                eprintln!(
                    "usage: cross_version [--family <engines|storage|vips>] | --store <archive suite dir>"
                );
                std::process::exit(2);
            }
        }
    }
    family
}
