use std::fs;

fn read(path: &str) -> String {
    fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).expect(path)
}

#[test]
fn issue_181_storage_measured_fetches_the_pinned_libviprs_rev() {
    let ci = read(".github/workflows/ci.yml");
    let rev = ci
        .lines()
        .find_map(|line| line.trim().strip_prefix("LIBVIPRS_REV:"))
        .map(str::trim)
        .expect("ci.yml declares LIBVIPRS_REV");
    let workflow = read(".github/workflows/storage-measured.yml");
    let declared = workflow
        .lines()
        .find_map(|line| line.trim().strip_prefix("LIBVIPRS_REV:"))
        .map(str::trim)
        .expect("storage-measured.yml declares LIBVIPRS_REV");
    assert_eq!(
        declared, rev,
        "storage-measured.yml pins a different libviprs rev than ci.yml"
    );
    assert!(
        workflow.contains(
            "fetch -q --depth 1 https://github.com/libviprs/libviprs.git \"$LIBVIPRS_REV\""
        ),
        "storage-measured.yml does not fetch the pinned rev"
    );
    assert!(workflow.contains("checkout -q --detach FETCH_HEAD"));
}

#[test]
fn issue_181_storage_measured_does_not_follow_a_branch_of_libviprs() {
    let workflow = read(".github/workflows/storage-measured.yml");
    assert!(
        !workflow.contains("--branch"),
        "still clones a libviprs branch"
    );
    assert!(
        !workflow.contains("GITHUB_HEAD_REF"),
        "still picks libviprs by the PR branch name"
    );
    assert!(
        !workflow.contains("git clone"),
        "still clones libviprs instead of fetching the rev"
    );
}

#[test]
fn issue_181_the_scenario_sources_carry_no_stale_reader_comments() {
    for path in [
        "src/storage/scenarios/counting.rs",
        "src/storage/scenarios/open.rs",
        "src/storage/scenarios/requests.rs",
    ] {
        let source = read(path);
        assert!(
            !source.contains("Reader::try_new"),
            "{path} still names Reader::try_new"
        );
        let comments: Vec<&str> = source
            .lines()
            .filter(|line| line.trim_start().starts_with("//"))
            .collect();
        assert!(
            comments.is_empty(),
            "{path} still holds comments: {comments:?}"
        );
    }
}

#[test]
fn issue_181_readme_and_dockerfile_do_not_call_pvec_a_git_dependency() {
    for path in ["README.md", "Dockerfile"] {
        let text = read(path);
        assert!(
            !text.contains("git dependency"),
            "{path} still says git dependency"
        );
    }
    let readme = read("README.md");
    assert!(
        !readme.contains("the libviprs branch with the same name"),
        "README still says the hook builds a libviprs branch"
    );
}
