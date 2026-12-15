use std::path::{Path, PathBuf};
use std::process::ExitCode;

use libviprs_bench::family::Family;
use libviprs_bench::provenance::Provenance;
use libviprs_bench::storage::archive::{self, ArchiveError};
use libviprs_bench::storage::integrity;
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
        Some("check") => check(&document.expect("parsed with the mode")),
        Some("archive") => do_archive(&document.expect("parsed with the mode"), root.as_deref()),
        Some("verify") => verify(&document.expect("parsed with the mode")),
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
         storage-aggregate --list [<suite>] [--root <archive>]\n\
         storage-aggregate --provenance [--scratch <dir>]\n\
         \n\
         --scratch defaults to the storage family's own scratch root, {}, which\n\
         is where a sweep writes. Naming a different directory previews a\n\
         different filesystem, which is the whole point of the flag and also the\n\
         way to get an answer about a run nobody is going to make.\n\
         \n\
         Exit 0 admissible or verified, 1 refused, 2 bad invocation.",
        Family::Storage.scratch_root_path().display()
    );
}

fn read_document(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map_err(|err| format!("{} could not be read: {err}", path.display()))
}

fn check(path: &Path) -> Result<u8, String> {
    let text = read_document(path)?;
    let refusals =
        archive::admit_text(&text).map_err(|err| format!("{}: {err}", path.display()))?;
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
        archive::archive_run_text(&text, root.unwrap_or(Path::new(archive::ARCHIVE_ROOT)))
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
