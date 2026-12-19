use std::path::{Path, PathBuf};
use std::process::ExitCode;

use libviprs_bench::family::Family;
use libviprs_bench::provenance::Provenance;
use libviprs_bench::storage::archive::{self, ArchiveError};
use libviprs_bench::storage::integrity;
use libviprs_bench::storage::verdict::{Metric, Verdict, armed_lines};
use serde_json::{Value, json};

const OK: u8 = 0;
const REFUSED: u8 = 1;
const USAGE: u8 = 2;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("storage-aggregate: {message}");
            ExitCode::from(USAGE)
        }
    }
}

fn run(args: &[String]) -> Result<u8, String> {
    let mut mode: Option<&str> = None;
    let mut document: Option<PathBuf> = None;
    let mut suite: Option<String> = None;
    let mut root: Option<PathBuf> = None;
    let mut scratch = Family::Storage.scratch_root();
    let mut runs: Vec<PathBuf> = Vec::new();
    let mut inventory = PathBuf::from("bench/suites.json");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--check" | "--archive" | "--verify" => {
                if mode.is_some() {
                    return Err(
                        "give exactly one of --check, --archive, --verify, --provenance"
                            .to_string(),
                    );
                }
                mode = Some(match args[i].as_str() {
                    "--check" => "check",
                    "--archive" => "archive",
                    _ => "verify",
                });
                i += 1;
                document =
                    Some(PathBuf::from(args.get(i).ok_or_else(|| {
                        format!("{} needs a document path", args[i - 1])
                    })?));
            }
            "--compare" => {
                if mode.is_some() {
                    return Err("give exactly one mode".to_string());
                }
                mode = Some("compare");
                for _ in 0..2 {
                    i += 1;
                    runs.push(PathBuf::from(
                        args.get(i)
                            .ok_or("--compare needs a base and a head document")?,
                    ));
                }
            }
            "--armed" => {
                if mode.is_some() {
                    return Err("give exactly one mode".to_string());
                }
                mode = Some("armed");
                i += 1;
                suite = Some(args.get(i).ok_or("--armed needs a suite")?.clone());
            }
            "--inventory" => {
                i += 1;
                inventory = PathBuf::from(args.get(i).ok_or("--inventory needs a file")?);
            }
            "--list" => {
                if mode.is_some() {
                    return Err("give exactly one mode".to_string());
                }
                mode = Some("list");
                if let Some(name) = args.get(i + 1).filter(|next| !next.starts_with("--")) {
                    suite = Some(name.clone());
                    i += 1;
                }
            }
            "--provenance" => {
                if mode.is_some() {
                    return Err("give exactly one mode".to_string());
                }
                mode = Some("provenance");
            }
            "--root" => {
                i += 1;
                root = Some(PathBuf::from(
                    args.get(i).ok_or("--root needs a directory")?,
                ));
            }
            "--scratch" => {
                i += 1;
                scratch = PathBuf::from(args.get(i).ok_or("--scratch needs a directory")?);
            }
            "-h" | "--help" => {
                print_usage();
                return Ok(OK);
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
        i += 1;
    }

    match mode {
        Some("provenance") => provenance(&scratch),
        Some("list") => list(root.as_deref(), suite.as_deref()),
        Some("check") => check(&document.expect("parsed with the mode"), root.as_deref()),
        Some("archive") => do_archive(&document.expect("parsed with the mode"), root.as_deref()),
        Some("verify") => verify(&document.expect("parsed with the mode")),
        Some("compare") => compare(&runs[0], &runs[1], root.as_deref(), &inventory),
        Some("armed") => armed(
            suite.as_deref().expect("parsed with the mode"),
            root.as_deref(),
            &inventory,
        ),
        _ => {
            print_usage();
            Err("no mode given".to_string())
        }
    }
}

fn print_usage() {
    eprintln!(
        "storage-aggregate --check <document.json>\n\
         storage-aggregate --archive <document.json> [--root <dir>]\n\
         storage-aggregate --verify <document.json>\n\
         storage-aggregate --compare <base.json> <head.json> [--root <archive>] [--inventory <suites.json>]\n\
         storage-aggregate --armed <suite> [--root <archive>] [--inventory <suites.json>]\n\
         storage-aggregate --list [<suite>] [--root <archive>]\n\
         storage-aggregate --provenance [--scratch <dir>]\n\
         \n\
         --scratch defaults to the storage family's own scratch root, {}, which\n\
         is where a sweep writes. Naming a different directory previews a\n\
         different filesystem, which is the whole point of the flag and also the\n\
         way to get an answer about a run nobody is going to make.\n\
         \n\
         Exit 0 admissible or verified, 1 refused or a metric regressed, 2 bad invocation.",
        Family::Storage.scratch_root_path().display()
    );
}

fn read_document(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map_err(|err| format!("{} could not be read: {err}", path.display()))
}

fn check(path: &Path, root: Option<&Path>) -> Result<u8, String> {
    let text = read_document(path)?;
    let value =
        integrity::parse_document(&text).map_err(|err| format!("{}: {err}", path.display()))?;
    let hosts_dir = if archive::is_bench_run(&value) {
        let suite = value
            .get("suite")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown");
        archive::suite_dir(root.unwrap_or(Path::new(archive::ARCHIVE_ROOT)), suite)
    } else {
        root.map(Path::to_path_buf)
            .unwrap_or_else(|| archive::dir_for_document(&value))
    };
    let hosts =
        archive::time_hosts(&hosts_dir).map_err(|err| format!("{}: {err}", path.display()))?;
    let refusals = archive::admit_text_with(&text, &hosts)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    if refusals.is_empty() {
        println!("{}: admissible", path.display());
        return Ok(OK);
    }
    eprintln!("{}: refused for {} reasons", path.display(), refusals.len());
    for refusal in &refusals {
        eprintln!("  {refusal}");
    }
    Ok(REFUSED)
}

fn list(root: Option<&Path>, suite: Option<&str>) -> Result<u8, String> {
    let root = root.unwrap_or(Path::new(archive::ARCHIVE_ROOT));
    match suite {
        None => {
            for row in archive::list_suites(root).map_err(|err| err.to_string())? {
                println!(
                    "{}\t{}\t{}",
                    row["suite"].as_str().unwrap_or(""),
                    row["runs"],
                    row["latest"].as_str().unwrap_or("-")
                );
            }
        }
        Some(suite) => {
            let rows = archive::read_index(&archive::suite_dir(root, suite))
                .map_err(|err| err.to_string())?;
            for row in rows {
                println!(
                    "{}\t{}",
                    row["runId"].as_str().unwrap_or(""),
                    row["startedAt"].as_str().unwrap_or("-")
                );
            }
        }
    }
    Ok(OK)
}

fn do_archive(path: &Path, root: Option<&Path>) -> Result<u8, String> {
    let text = read_document(path)?;
    let value =
        integrity::parse_document(&text).map_err(|err| format!("{}: {err}", path.display()))?;
    let archived = if archive::is_bench_run(&value) {
        let archive_root = root.unwrap_or(Path::new(archive::ARCHIVE_ROOT));
        archive::archive_run_text(&text, archive_root)
    } else {
        let root = root
            .map(Path::to_path_buf)
            .unwrap_or_else(|| archive::dir_for_document(&value));
        archive::archive_text(&text, &root)
    };
    match archived {
        Ok(entry) if entry.written => {
            println!(
                "archived {} as {} ({})",
                path.display(),
                entry.run_id,
                entry.document_digest
            );
            Ok(OK)
        }
        Ok(entry) => {
            println!(
                "{} is already archived as {}, and its digest still matches, so nothing \
                 changed",
                path.display(),
                entry.run_id
            );
            Ok(OK)
        }
        Err(ArchiveError::Refused(refusals)) => {
            eprintln!(
                "{}: refused for {} reasons, and nothing was written",
                path.display(),
                refusals.len()
            );
            for refusal in &refusals {
                eprintln!("  {refusal}");
            }
            if archive::is_bench_run(&value) {
                let archive_root = root.unwrap_or(Path::new(archive::ARCHIVE_ROOT));
                match archive::record_refusal(&value, archive_root, &refusals) {
                    Ok(Some(path)) => eprintln!("  recorded in {}", path.display()),
                    Ok(None) => eprintln!("  not recorded: the run id could not be derived"),
                    Err(err) => eprintln!("  not recorded: {err}"),
                }
            }
            Ok(REFUSED)
        }
        Err(other) => {
            eprintln!("{}: {other}", path.display());
            Ok(REFUSED)
        }
    }
}

fn verify(path: &Path) -> Result<u8, String> {
    let text = read_document(path)?;
    let report = integrity::verify_text(&text).map_err(|err| err.to_string())?;
    for line in report.lines() {
        if report.ok() {
            println!("{line}");
        } else {
            eprintln!("{line}");
        }
    }
    if !report.unchanged.is_empty() && !report.ok() {
        eprintln!(
            "  the {} block(s) did not move, so this is a change to the numbers rather than \
             to the environment they were measured in",
            report.unchanged.join(" and ")
        );
    }
    Ok(if report.ok() { OK } else { REFUSED })
}

fn suite_metrics(inventory: &Path, suite: &str) -> Result<Vec<Metric>, String> {
    let value: Value = serde_json::from_str(&read_document(inventory)?)
        .map_err(|err| format!("{} does not parse: {err}", inventory.display()))?;
    let entry = value["suites"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["id"] == suite)
        .ok_or_else(|| format!("{suite} is not in {}", inventory.display()))?;
    serde_json::from_value(entry["metrics"].clone())
        .map_err(|err| format!("the metrics of {suite} do not parse: {err}"))
}

fn compare(base: &Path, head: &Path, root: Option<&Path>, inventory: &Path) -> Result<u8, String> {
    let read = |path: &Path| -> Result<Value, String> {
        serde_json::from_str(&read_document(path)?)
            .map_err(|err| format!("{} does not parse: {err}", path.display()))
    };
    let (base, head) = (read(base)?, read(head)?);
    let suite = head["suite"].as_str().unwrap_or("unknown");
    if base["suite"].as_str() != Some(suite) {
        return Err(format!("the two runs are not of the same suite, {suite}"));
    }
    let rules = archive::read_rules(root.unwrap_or(Path::new(archive::ARCHIVE_ROOT)), suite)
        .map_err(|err| err.to_string())?;
    let verdicts = archive::compare_runs(&rules, &suite_metrics(inventory, suite)?, &base, &head);
    for (metric, verdict) in &verdicts {
        println!(
            "{metric}\t{}",
            serde_json::to_value(verdict)
                .map_err(|e| e.to_string())?
                .as_str()
                .unwrap_or("")
        );
    }
    Ok(if verdicts.iter().any(|(_, v)| *v == Verdict::Regressed) {
        REFUSED
    } else {
        OK
    })
}

fn armed(suite: &str, root: Option<&Path>, inventory: &Path) -> Result<u8, String> {
    let rules = archive::read_rules(root.unwrap_or(Path::new(archive::ARCHIVE_ROOT)), suite)
        .map_err(|err| err.to_string())?;
    let word = |armed: bool| if armed { "armed" } else { "unarmed" };
    for metric in suite_metrics(inventory, suite)? {
        let lines = armed_lines(&rules, &metric);
        println!(
            "{}\t5%:{}\t15%:{}",
            metric.name,
            word(lines.regression),
            word(lines.gain)
        );
    }
    Ok(OK)
}

fn provenance(scratch: &Path) -> Result<u8, String> {
    std::fs::create_dir_all(scratch)
        .map_err(|err| format!("{} could not be created: {err}", scratch.display()))?;
    let provenance = Provenance::capture_for_document(scratch);
    let warnings = provenance.document_provenance_warnings();
    let block = provenance.to_document_block(
        &json!({
            "argv": std::env::args().collect::<Vec<_>>(),
            "command": "provenance",
            "cwd": std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default(),
            "env": Value::Null,
            "resolved": Value::Null,
        }),
        false,
    );
    println!(
        "{}",
        serde_json::to_string_pretty(&block).map_err(|err| err.to_string())?
    );
    for warning in &warnings {
        eprintln!("{warning}");
    }
    for warning in provenance.measurement_condition_warnings() {
        eprintln!("{warning}");
    }
    Ok(if warnings.is_empty() { OK } else { REFUSED })
}
