use std::fs;

fn read(path: &str) -> String {
    fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).expect(path)
}

fn declared_version(manifest: &str, key: &str) -> Option<String> {
    let line = manifest
        .lines()
        .find(|l| l.trim_start().starts_with(&format!("{key} =")))?;
    let after = line.split("version = \"").nth(1)?;
    Some(after.split('"').next()?.trim_start_matches('=').to_string())
}

#[test]
fn ci_checks_the_pvec_feature() {
    let ci = read(".github/workflows/ci.yml");
    assert!(
        ci.contains("cargo check --lib --bins --features pvec"),
        "no ci.yml cell builds --features pvec"
    );
}

#[test]
fn the_pvec_cell_runs_in_the_check_job() {
    let ci = read(".github/workflows/ci.yml");
    let check_job = ci
        .split("\n  test:")
        .next()
        .expect("check job");
    assert!(
        check_job.contains("cargo check --lib --bins --features pvec"),
        "the pvec cell is not in the check job"
    );
}

#[test]
fn bench_and_libviprs_link_one_pvec() {
    let manifest = read("Cargo.toml");
    let lock = read("Cargo.lock");
    assert!(
        !manifest.contains("github.com/libviprs/pvec"),
        "Cargo.toml still pins pvec by git, libviprs uses the registry crates"
    );
    assert!(
        !lock.contains("source = \"git+https://github.com/libviprs/pvec"),
        "Cargo.lock carries a git copy of pvec beside the registry one"
    );
}

#[test]
fn the_pvec_versions_are_the_ones_libviprs_declares() {
    let Ok(libviprs) = fs::read_to_string(format!(
        "{}/../libviprs/Cargo.toml",
        env!("CARGO_MANIFEST_DIR")
    )) else {
        return;
    };
    let manifest = read("Cargo.toml");
    for (ours, theirs) in [("pvec-facade", "pvec-facade"), ("pvec-geometry", "pvec-geometry")] {
        let want = declared_version(&libviprs, theirs).expect(theirs);
        assert_eq!(
            declared_version(&manifest, ours).as_deref(),
            Some(want.as_str()),
            "{ours} is not the version libviprs builds against"
        );
    }
}

#[test]
fn pvec_lock_143_names_the_version_the_manifest_declares() {
    let manifest = read("Cargo.toml");
    let test = read("tests/pvec_lock_143.rs");
    let named = test
        .lines()
        .find_map(|l| {
            l.strip_prefix("const PVEC_VERSION: &str = \"")
                .and_then(|v| v.strip_suffix("\";"))
        })
        .expect("tests/pvec_lock_143.rs has no PVEC_VERSION");
    assert_eq!(
        declared_version(&manifest, "pvec-facade").as_deref(),
        Some(named)
    );
    assert_eq!(
        declared_version(&manifest, "pvec-geometry").as_deref(),
        Some(named)
    );
}
