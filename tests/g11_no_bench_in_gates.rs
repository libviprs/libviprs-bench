use std::path::{Path, PathBuf};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn files_under(dir: &Path, keep: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "node_modules" && name != "upstream" && name != "target" {
                files_under(&path, keep, out);
            }
        } else if keep(&path) {
            out.push(path);
        }
    }
}

fn entry_points_that_start_timed_work() -> Vec<PathBuf> {
    let mut found = Vec::new();
    let is_gate = |p: &Path| {
        let name = p.file_name().unwrap().to_string_lossy().to_lowercase();
        name.contains("gate") || name.contains("hook") || name.starts_with("pre-")
    };
    files_under(&root().join("tools"), &is_gate, &mut found);
    files_under(&root().join(".githooks"), &|_| true, &mut found);
    files_under(&root().join("hooks"), &|_| true, &mut found);
    files_under(
        &root().join(".github/workflows"),
        &|p| matches!(p.extension().and_then(|e| e.to_str()), Some("yml" | "yaml")),
        &mut found,
    );
    found.sort();
    found
}

fn active_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

#[test]
fn no_hook_gate_script_or_workflow_calls_a_timed_entry_point() {
    let timed = [
        "cargo bench",
        "run-bench.sh",
        "hyperfine",
        "bench-queue.sh",
        "--bin report",
        "--bin scalability",
        "--bin storage ",
        "--bin engines",
        "--bin format",
        "--bin pmtiles-writer",
        "--bin pvec-sink",
        "the_cold_split_accounts_for_the_whole_combined_row",
        "the_write_split_accounts_for_the_whole_generate_row",
    ];
    let mut offenders = Vec::new();
    for path in entry_points_that_start_timed_work() {
        for line in active_lines(&path) {
            for needle in timed {
                if line.contains(needle) {
                    offenders.push(format!("{}: {line}", path.display()));
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "timed entry points in gates: {offenders:#?}"
    );
}

#[test]
fn an_ignored_run_in_a_workflow_names_a_count_test_and_has_no_schedule() {
    let counted = ["the_brink_cell_sits_under_the_root_cutoff_and_the_leaf_cell_over_it"];
    let mut offenders = Vec::new();
    for path in entry_points_that_start_timed_work() {
        let lines = active_lines(&path);
        let runs_ignored = lines.iter().any(|l| l.contains("--ignored"));
        if !runs_ignored {
            continue;
        }
        if lines
            .iter()
            .any(|l| l.starts_with("schedule:") || l.contains("cron:"))
        {
            offenders.push(format!(
                "{} runs ignored tests on a schedule",
                path.display()
            ));
        }
        for line in lines.iter().filter(|l| l.contains("--ignored")) {
            if !counted.iter().any(|name| line.contains(name)) {
                offenders.push(format!("{}: {line}", path.display()));
            }
        }
    }
    assert!(offenders.is_empty(), "measured workflow: {offenders:#?}");
}
