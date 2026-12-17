use std::fs;
use std::path::Path;
use std::process::Command;

fn read(path: &str) -> String {
    fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).expect(path)
}

#[test]
fn issue_178_ci_declares_a_full_libviprs_rev_and_both_jobs_fetch_it() {
    let ci = read(".github/workflows/ci.yml");
    let rev = ci
        .lines()
        .find_map(|line| line.trim().strip_prefix("LIBVIPRS_REV:"))
        .map(str::trim)
        .expect("ci.yml declares LIBVIPRS_REV");
    assert_eq!(rev.len(), 40, "LIBVIPRS_REV is a full commit sha: {rev}");
    assert!(rev.chars().all(|c| c.is_ascii_hexdigit()), "{rev}");
    let fetches = ci
        .matches("fetch -q --depth 1 https://github.com/libviprs/libviprs.git \"$LIBVIPRS_REV\"")
        .count();
    assert_eq!(
        fetches, 2,
        "both jobs fetch the pinned rev, found {fetches}"
    );
}

#[test]
fn issue_178_ci_does_not_follow_a_branch_of_libviprs() {
    let ci = read(".github/workflows/ci.yml");
    assert!(
        !ci.contains("--branch"),
        "ci.yml still clones a libviprs branch"
    );
    assert!(
        !ci.contains("GITHUB_HEAD_REF"),
        "ci.yml still picks libviprs by the PR branch name"
    );
}

#[test]
fn issue_178_the_sibling_is_the_core_this_crate_stamps_and_locks() {
    let sibling = Path::new(env!("CARGO_MANIFEST_DIR")).join("../libviprs");
    if !sibling.exists() {
        return;
    }
    let head = Command::new("git")
        .args(["-C", sibling.to_str().unwrap(), "rev-parse", "HEAD"])
        .output()
        .expect("git runs");
    let head = String::from_utf8(head.stdout).unwrap();
    let head = head.trim();
    let stamped = env!("LIBVIPRS_CORE_GIT_SHA");
    assert!(
        head.starts_with(stamped),
        "stamped sha {stamped} is not the sibling HEAD {head}"
    );
    let manifest = fs::read_to_string(sibling.join("Cargo.toml")).unwrap();
    let version = manifest
        .lines()
        .find_map(|line| line.strip_prefix("version = \""))
        .and_then(|rest| rest.split('"').next())
        .expect("sibling has a version");
    let lock = read("Cargo.lock");
    let entry = format!("name = \"libviprs\"\nversion = \"{version}\"");
    assert!(
        lock.contains(&entry),
        "Cargo.lock does not lock libviprs {version}"
    );
}
