use std::fs;

const PVEC_VERSION: &str = "0.1.0";

fn read(path: &str) -> String {
    fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).expect(path)
}

#[test]
fn lock_names_the_registry_pvec_crates_for_every_pvec_crate_the_manifest_declares() {
    let manifest = read("Cargo.toml");
    let lock = read("Cargo.lock");
    let registry = "registry+https://github.com/rust-lang/crates.io-index";
    for name in ["pvec-facade", "pvec-geometry"] {
        assert!(
            manifest.contains(&format!("version = \"={PVEC_VERSION}\"")),
            "Cargo.toml no longer pins {PVEC_VERSION}"
        );
        let stanza =
            format!("name = \"{name}\"\nversion = \"{PVEC_VERSION}\"\nsource = \"{registry}\"");
        assert!(
            lock.contains(&stanza),
            "Cargo.lock has no stanza for {name} at {PVEC_VERSION}"
        );
    }
}

#[test]
fn lock_carries_the_version_of_the_library_it_measures() {
    let Ok(lib) = fs::read_to_string(format!(
        "{}/../libviprs/Cargo.toml",
        env!("CARGO_MANIFEST_DIR")
    )) else {
        return;
    };
    let version = lib
        .lines()
        .find_map(|l| {
            l.strip_prefix("version = \"")
                .and_then(|v| v.strip_suffix('"'))
        })
        .expect("libviprs version");
    let lock = read("Cargo.lock");
    assert!(
        lock.contains(&format!("name = \"libviprs\"\nversion = \"{version}\"")),
        "Cargo.lock is stale against libviprs {version}, so --locked would rewrite it"
    );
}

#[test]
fn pvec_stage_needs_no_token_because_every_git_dependency_is_public() {
    let dockerfile = read("Dockerfile");
    let readme = read("README.md");
    let stage = dockerfile
        .split("AS pvec")
        .nth(1)
        .and_then(|s| s.split("\nFROM ").next())
        .expect("pvec stage");
    for forbidden in [
        "type=secret",
        "gh_token",
        "GIT_CONFIG",
        "CARGO_NET_GIT_FETCH_WITH_CLI",
        "x-access-token",
        "ARG GH_TOKEN",
        "ENV GH_TOKEN",
        "ARG GITHUB_TOKEN",
        "ENV GITHUB_TOKEN",
        ".netrc",
        ".git-credentials",
    ] {
        assert!(
            !stage.contains(forbidden),
            "pvec stage still carries {forbidden}"
        );
    }
    for document in [&dockerfile, &readme] {
        assert!(
            !document.contains("--secret id=gh_token"),
            "a build command still passes a secret"
        );
    }
    assert!(stage.contains("cargo fetch --locked"));
}
