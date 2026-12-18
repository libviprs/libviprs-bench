use serde_json::Value;
use std::path::Path;

const FINAL_COMMITS: [&str; 2] = [
    "545cb7b406c7c8920dd5058c08e0d5e5a75493e3",
    "bddb557cc7d2b010546aa46e9928eab9c686e2e7",
];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &str) -> Option<Value> {
    let text = std::fs::read_to_string(root().join(path)).ok()?;
    Some(serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path} does not parse: {e}")))
}

fn suite_ids() -> Vec<String> {
    read("bench/suites.json").expect("bench/suites.json is missing")["suites"]
        .as_array()
        .expect("suites is an array")
        .iter()
        .map(|s| s["id"].as_str().expect("a suite id").to_string())
        .collect()
}

fn runs_at_the_final_commits(id: &str) -> usize {
    let dir = id
        .strip_prefix("bench.")
        .map_or_else(|| id.replace('.', "-"), str::to_string);
    let Some(Value::Array(rows)) = read(&format!("archive/{dir}/index.json")) else {
        return 0;
    };
    rows.iter()
        .filter(|row| {
            let run_id = row["runId"].as_str().unwrap_or_default();
            FINAL_COMMITS.iter().any(|commit| run_id.contains(commit))
        })
        .count()
}

fn not_taken() -> Vec<(String, String)> {
    let Some(doc) = read("bench/not-taken.json") else {
        return Vec::new();
    };
    doc["suites"]
        .as_array()
        .expect("suites is an array")
        .iter()
        .map(|s| {
            (
                s["id"].as_str().expect("an id").to_string(),
                s["reason"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

#[test]
fn every_suite_has_an_archived_run_at_the_final_commits_or_a_reason_it_was_not_taken() {
    let not_taken = not_taken();
    let uncovered: Vec<String> = suite_ids()
        .into_iter()
        .filter(|id| runs_at_the_final_commits(id) == 0 && !not_taken.iter().any(|(n, _)| n == id))
        .collect();
    assert!(
        uncovered.is_empty(),
        "no archived run at the final commits and no not-taken line: {uncovered:?}"
    );
}

#[test]
fn the_not_taken_list_names_inventory_suites_with_a_reason_and_no_archived_run() {
    let ids = suite_ids();
    for (id, reason) in not_taken() {
        assert!(ids.contains(&id), "{id} is not a suite of the inventory");
        assert!(reason.len() >= 20, "{id} has no real reason: {reason:?}");
        assert_eq!(
            runs_at_the_final_commits(&id),
            0,
            "{id} has an archived run at the final commits and is also listed as not taken"
        );
    }
}
