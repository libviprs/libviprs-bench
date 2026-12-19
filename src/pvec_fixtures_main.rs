use std::path::PathBuf;
use std::process::ExitCode;

use libviprs_bench::pvec_fixtures::{damaged, dash_phase, manifest_json, pattern_hatch, text_runs};

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let out = match argv.as_slice() {
        [] => PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("pvec"),
        [flag, dir] if flag == "--out" => PathBuf::from(dir),
        _ => {
            eprintln!("pvec-fixtures [--out <dir>]");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = std::fs::create_dir_all(&out) {
        eprintln!("pvec-fixtures: cannot make {}: {e}", out.display());
        return ExitCode::FAILURE;
    }
    let fixtures = [
        ("dash-phase", dash_phase()),
        ("text-runs", text_runs()),
        ("pattern-hatch", pattern_hatch()),
        ("damaged", damaged()),
    ];
    for (name, bytes) in fixtures {
        let written = std::fs::write(out.join(format!("{name}.pvec")), &bytes).and_then(|()| {
            std::fs::write(
                out.join(format!("{name}.manifest.json")),
                manifest_json(name, &bytes),
            )
        });
        if let Err(e) = written {
            eprintln!("pvec-fixtures: cannot write {name}: {e}");
            return ExitCode::FAILURE;
        }
        println!("{name}: {} bytes", bytes.len());
    }
    ExitCode::SUCCESS
}
