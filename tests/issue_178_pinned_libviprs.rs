#![allow(missing_docs)]

use std::fs;

fn read(path: &str) -> String {
    fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).expect(path)
}

fn pinned_rev() -> String {
    let manifest = read("Cargo.toml");
    let line = manifest
        .lines()
        .find(|line| line.starts_with("libviprs = "))
        .expect("Cargo.toml declares libviprs");
    assert!(
        line.contains("git = \"https://github.com/libviprs/libviprs\""),
        "libviprs is a git dependency, not a sibling path: {line}"
    );
    assert!(!line.contains("path ="), "no sibling path for libviprs: {line}");
    let rev = line
        .split("rev = \"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("libviprs carries a rev");
    assert_eq!(rev.len(), 40, "the rev is a full commit sha: {rev}");
    assert!(rev.chars().all(|c| c.is_ascii_hexdigit()), "{rev}");
    rev.to_string()
}

#[test]
fn issue_178_cargo_toml_pins_libviprs_by_a_full_revision() {
    pinned_rev();
}

#[test]
fn issue_178_cargo_lock_records_the_same_revision() {
    let rev = pinned_rev();
    let lock = read("Cargo.lock");
    let source = format!("git+https://github.com/libviprs/libviprs?rev={rev}#{rev}");
    assert!(lock.contains(&source), "Cargo.lock has no {source}");
}

#[test]
fn issue_178_ci_does_not_clone_libviprs_main_as_a_sibling() {
    let ci = read(".github/workflows/ci.yml");
    assert!(
        !ci.contains("libviprs.git"),
        "ci.yml still clones libviprs, so the code under test moves without a commit here"
    );
}
