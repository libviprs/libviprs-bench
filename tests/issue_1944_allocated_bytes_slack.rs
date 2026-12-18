use libviprs_bench::storage::agreed;
use libviprs_bench::storage::scenarios::{Invariants, RepFacts};

const BLOCK: u64 = 4096;

fn archive_rep(output_bytes: u64, allocated_bytes: u64) -> RepFacts {
    RepFacts {
        invariants: Invariants {
            output_bytes: Some(output_bytes),
            allocated_bytes: Some(allocated_bytes),
            filesystem_entries: Some(1),
            directories: Some(0),
            tiles_produced: Some(12000),
            artefact_digest: Some("aa".to_string()),
            ..Invariants::default()
        },
        scratch: None,
    }
}

fn tree_rep(allocated_bytes: u64) -> RepFacts {
    RepFacts {
        invariants: Invariants {
            output_bytes: Some(5_300_000),
            allocated_bytes: Some(allocated_bytes),
            filesystem_entries: Some(1459),
            directories: Some(86),
            tiles_produced: Some(12000),
            artefact_digest: Some("bb".to_string()),
            ..Invariants::default()
        },
        scratch: None,
    }
}

#[test]
fn issue_1944_one_extra_extent_block_in_one_rep_of_an_archive_is_agreement() {
    let mut reps = vec![archive_rep(5_300_000, 5_304_320); 6];
    reps.push(archive_rep(5_300_000, 5_308_416));
    let (invariants, disagreements) = agreed(&reps);
    assert!(disagreements.is_empty(), "{disagreements:?}");
    assert_eq!(invariants.allocated_bytes, Some(5_304_320));
}

#[test]
fn issue_1944_the_published_allocation_is_the_smallest_one_seen() {
    let reps = [
        archive_rep(5_300_000, 5_304_320 + 2 * BLOCK),
        archive_rep(5_300_000, 5_304_320),
        archive_rep(5_300_000, 5_304_320 + BLOCK),
    ];
    let (invariants, disagreements) = agreed(&reps);
    assert!(disagreements.is_empty(), "{disagreements:?}");
    assert_eq!(invariants.allocated_bytes, Some(5_304_320));
}

#[test]
fn issue_1944_four_blocks_of_slack_agree_and_five_are_refused() {
    let base = 5_304_320;
    let within = [archive_rep(5_300_000, base), archive_rep(5_300_000, base + 4 * BLOCK)];
    let (invariants, disagreements) = agreed(&within);
    assert!(disagreements.is_empty(), "{disagreements:?}");
    assert_eq!(invariants.allocated_bytes, Some(base));

    let beyond = [archive_rep(5_300_000, base), archive_rep(5_300_000, base + 5 * BLOCK)];
    let (invariants, disagreements) = agreed(&beyond);
    assert_eq!(disagreements, vec!["allocated_bytes differs between reps".to_string()]);
    assert_eq!(invariants.allocated_bytes, None);
}

#[test]
fn issue_1944_a_real_size_difference_in_an_archive_is_still_refused() {
    let reps = [archive_rep(5_300_000, 5_304_320), archive_rep(5_400_000, 5_406_720)];
    let (_, disagreements) = agreed(&reps);
    assert!(
        disagreements.iter().any(|d| d == "output_bytes differs between reps"),
        "{disagreements:?}"
    );
    assert!(
        disagreements.iter().any(|d| d == "allocated_bytes differs between reps"),
        "{disagreements:?}"
    );
}

#[test]
fn issue_1944_a_megabyte_of_extra_allocation_is_still_refused() {
    let reps = [archive_rep(5_300_000, 5_304_320), archive_rep(5_300_000, 5_304_320 + (1 << 20))];
    let (_, disagreements) = agreed(&reps);
    assert_eq!(disagreements, vec!["allocated_bytes differs between reps".to_string()]);
}

#[test]
fn issue_1944_a_directory_tree_keeps_the_exact_rule() {
    let reps = [tree_rep(5_304_320), tree_rep(5_304_320 + BLOCK)];
    let (invariants, disagreements) = agreed(&reps);
    assert_eq!(disagreements, vec!["allocated_bytes differs between reps".to_string()]);
    assert_eq!(invariants.allocated_bytes, None);
}

#[test]
fn issue_1944_identical_allocations_still_agree_exactly() {
    let reps = [archive_rep(5_300_000, 5_304_320), archive_rep(5_300_000, 5_304_320)];
    let (invariants, disagreements) = agreed(&reps);
    assert!(disagreements.is_empty());
    assert_eq!(invariants.allocated_bytes, Some(5_304_320));
}
