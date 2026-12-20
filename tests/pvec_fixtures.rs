#![cfg(feature = "pvec")]

use std::collections::BTreeSet;
use std::path::PathBuf;

use libviprs_bench::pvec_fixtures::{damaged, dash_phase, manifest_json, pattern_hatch, text_runs};
use libviprs_bench::sha256::sha256_hex;
use pvec_container::directory::BlockKind;
use pvec_container::reader::{BlockId, ContainerReader, ReaderConfig};
use pvec_container::source::MemorySource;
use pvec_facade::components::{
    FillPaintStream, HatchStream, ItemKind, LineStyleStream, PaintOrderStream, Stream, TextStream,
};
use pvec_facade::unstable::Aabb;
use pvec_facade::{Curve, PvecError, PvecReader};
use serde_json::Value;

const NAMES: [&str; 4] = ["dash-phase", "text-runs", "pattern-hatch", "damaged"];

fn generate(name: &str) -> Option<Vec<u8>> {
    match name {
        "dash-phase" => Some(dash_phase()),
        "text-runs" => Some(text_runs()),
        "pattern-hatch" => Some(pattern_hatch()),
        "damaged" => Some(damaged()),
        _ => None,
    }
}

fn refusals(bytes: &[u8]) -> Vec<(u32, String)> {
    let reader = container(bytes.to_vec());
    let mut refused = Vec::new();
    for (i, entry) in reader.entries().iter().enumerate() {
        match reader.read_block(BlockId(i as u32)) {
            Err(e) => refused.push((i as u32, e.rule())),
            Ok(block) if entry.block_kind() == Some(BlockKind::Hot) => {
                if let Err(e) = block.hot() {
                    refused.push((i as u32, e.rule()));
                }
            }
            Ok(_) if entry.block_kind() == Some(BlockKind::Components) => {
                if let Err(e) =
                    PvecReader::open(bytes.to_vec()).and_then(|r| r.streams().map(drop))
                {
                    refused.push((
                        i as u32,
                        match e {
                            PvecError::Read { rule } => rule,
                            other => other.to_string(),
                        },
                    ));
                }
            }
            Ok(_) => {}
        }
    }
    refused
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn committed(name: &str) -> Vec<u8> {
    let path = root().join("fixtures/pvec").join(format!("{name}.pvec"));
    std::fs::read(&path)
        .unwrap_or_else(|e| panic!("#221: {} is not committed: {e}", path.display()))
}

fn committed_manifest(name: &str) -> String {
    let path = root()
        .join("fixtures/pvec")
        .join(format!("{name}.manifest.json"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("#221: {} is not committed: {e}", path.display()))
}

fn pinned_rev() -> String {
    let manifest = std::fs::read_to_string(root().join("Cargo.toml")).unwrap();
    let line = manifest
        .lines()
        .find(|l| l.starts_with("pvec-facade = "))
        .unwrap();
    let after = line.split("rev = \"").nth(1).unwrap();
    after.split('"').next().unwrap().to_string()
}

fn open(name: &str) -> PvecReader {
    PvecReader::open(committed(name)).unwrap_or_else(|e| panic!("#221: {name} does not open: {e}"))
}

fn stream_of(reader: &PvecReader, capability: pvec_facade::CapabilityId) -> Option<Stream> {
    reader
        .streams()
        .unwrap()
        .0
        .into_iter()
        .find(|s| s.capability == capability)
}

fn cells_meeting(reader: &PvecReader, curve: &Curve) -> usize {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    let Curve::Polyline(p) = curve else {
        panic!("#221: the fixtures hold polylines only")
    };
    for v in p.vertices() {
        lo = [lo[0].min(v.x), lo[1].min(v.y)];
        hi = [hi[0].max(v.x), hi[1].max(v.y)];
    }
    let dir = reader
        .spatial_directory()
        .unwrap()
        .expect("#221: an indexed file");
    dir.query(&Aabb::new(lo, hi).unwrap()).count()
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn issue_221_each_committed_fixture_is_what_the_generator_writes_at_the_pinned_rev() {
    for name in NAMES {
        let bytes =
            generate(name).unwrap_or_else(|| panic!("#221: the generator writes no {name}"));
        assert!(
            !bytes.is_empty(),
            "#221: the generator wrote nothing for {name}"
        );
        assert_eq!(
            committed(name),
            bytes,
            "#221: {name} drifted from its generator"
        );
        assert_eq!(
            committed_manifest(name),
            manifest_json(name, &bytes),
            "#221: {name} manifest drifted"
        );
    }
}

#[test]
fn issue_221_provenance_names_the_pinned_rev_and_every_sha256() {
    let provenance = std::fs::read_to_string(root().join("fixtures/PROVENANCE.md")).unwrap();
    let rev = pinned_rev();
    assert!(
        provenance.contains(&rev),
        "#221: PROVENANCE.md does not name pvec rev {rev}"
    );
    for name in NAMES {
        let bytes = committed(name);
        let sha = sha256_hex(&bytes);
        assert!(
            provenance.contains(&format!("{name}.pvec")),
            "#221: PROVENANCE.md omits {name}.pvec"
        );
        assert!(
            provenance.contains(&sha),
            "#221: PROVENANCE.md omits the sha256 of {name}"
        );
        let manifest = json(&committed_manifest(name));
        assert_eq!(manifest["pvecRev"], rev.as_str(), "{name}");
        assert_eq!(manifest["sha256"], sha.as_str(), "{name}");
        assert_eq!(manifest["bytes"], bytes.len(), "{name}");
    }
}

#[test]
fn issue_221_each_fixture_stays_under_two_megabytes_and_the_four_under_six() {
    let sizes: Vec<usize> = NAMES.iter().map(|n| committed(n).len()).collect();
    assert!(
        sizes.iter().all(|s| *s > 0 && *s < 2 * 1024 * 1024),
        "{sizes:?}"
    );
    assert!(sizes.iter().sum::<usize>() < 6 * 1024 * 1024, "{sizes:?}");
}

#[test]
fn issue_221_dash_phase_has_dashed_corners_in_two_phases_and_a_line_across_a_block_boundary() {
    let reader = open("dash-phase");
    let styles = LineStyleStream::decode(
        &stream_of(&reader, LineStyleStream::CAPABILITY)
            .expect("#221: line styles")
            .payload,
    )
    .unwrap();
    let phases: BTreeSet<u64> = styles.styles.iter().map(|s| s.phase.to_bits()).collect();
    assert_eq!(phases.len(), 2, "#221: two phases");
    assert!(
        styles
            .styles
            .iter()
            .all(|s| !s.dashes.is_empty() && s.phase >= 0.0)
    );
    let entities = reader.entities().unwrap();
    let by_id = |id| {
        entities
            .iter()
            .find(|(e, _)| *e == id)
            .map(|(_, c)| c)
            .unwrap()
    };
    let mut corners = 0;
    let mut crossing = 0;
    for (entity, style) in &styles.assignments {
        let curve = by_id(*entity);
        let Curve::Polyline(p) = curve else {
            panic!("#221: dashed entities are polylines")
        };
        assert!((*style as usize) < styles.styles.len());
        if p.vertices().len() >= 3 {
            corners += 1;
        }
        if cells_meeting(&reader, curve) >= 2 {
            crossing += 1;
        }
    }
    assert!(
        corners >= 100,
        "#221: dashed polylines with corners, got {corners}"
    );
    assert!(
        crossing >= 1,
        "#221: one dashed line crosses a block boundary"
    );
    let manifest = json(&committed_manifest("dash-phase"));
    assert_eq!(
        manifest["primitives"]["dashedPolylines"],
        styles.assignments.len()
    );
    let edges: usize = styles
        .assignments
        .iter()
        .map(|(entity, _)| match by_id(*entity) {
            Curve::Polyline(p) => p.vertices().len() - 1,
            _ => 0,
        })
        .sum();
    assert_eq!(manifest["primitives"]["polylineEdges"], edges);
    assert!(manifest["primitives"].get("dashSegments").is_none());
    assert_eq!(manifest["entities"]["polyline"], entities.len());
    let across = &manifest["primitives"]["acrossBlocks"];
    assert!(across["cellsMet"].as_u64().unwrap() >= 2);
    assert!(across["extent"].as_f64().unwrap() >= 900.0);
    assert!(
        styles
            .assignments
            .iter()
            .any(|(e, _)| e.index() as u64 == across["entity"].as_u64().unwrap())
    );
}

#[test]
fn issue_221_text_runs_has_two_thousand_texts_in_two_orientations_and_three_heights_over_several_blocks()
 {
    let reader = open("text-runs");
    let texts = TextStream::decode(
        &stream_of(&reader, TextStream::CAPABILITY)
            .expect("#221: texts")
            .payload,
    )
    .unwrap();
    assert_eq!(texts.records.len(), 2000);
    let rotations: BTreeSet<u64> = texts.records.iter().map(|t| t.rotation.to_bits()).collect();
    let heights: BTreeSet<u64> = texts.records.iter().map(|t| t.height.to_bits()).collect();
    assert_eq!(rotations.len(), 2, "#221: two orientations");
    assert_eq!(heights.len(), 3, "#221: three heights");
    let mut per_anchor = std::collections::BTreeMap::new();
    for t in &texts.records {
        *per_anchor.entry(t.entity.index()).or_insert(0u32) += 1;
    }
    assert!(
        per_anchor.values().any(|n| *n >= 2),
        "#221: anchors that carry runs"
    );
    assert!(
        per_anchor.values().any(|n| *n == 1),
        "#221: anchors that carry one text"
    );
    let entities = reader.entities().unwrap();
    let known: BTreeSet<u32> = entities.iter().map(|(e, _)| e.index()).collect();
    assert!(
        per_anchor.keys().all(|a| known.contains(a)),
        "#221: every anchor is an entity"
    );
    assert!(
        reader.spatial_directory().unwrap().unwrap().cells() >= 3,
        "#221: several blocks"
    );
    let order = PaintOrderStream::decode(
        &stream_of(&reader, PaintOrderStream::CAPABILITY)
            .expect("#221: a paint order")
            .payload,
    )
    .unwrap();
    assert!(order.runs.iter().any(|r| r.kind == ItemKind::Text));
    assert!(order.runs.iter().any(|r| r.kind == ItemKind::Stroke));
    let text_items: u32 = order
        .runs
        .iter()
        .filter(|r| r.kind == ItemKind::Text)
        .map(|r| r.count)
        .sum();
    assert_eq!(text_items, 2000, "#221: every text is painted once");
    order
        .validate(|e| known.contains(&e.index()), 0, 0, 2000)
        .unwrap();
    let manifest = json(&committed_manifest("text-runs"));
    assert_eq!(manifest["primitives"]["texts"], 2000);
}

#[test]
fn issue_221_pattern_hatch_has_angled_patterns_and_a_tiled_fill_over_three_blocks() {
    let reader = open("pattern-hatch");
    let hatches = HatchStream::decode(
        &stream_of(&reader, HatchStream::CAPABILITY)
            .expect("#221: hatches")
            .payload,
    )
    .unwrap();
    let angles: BTreeSet<u64> = hatches
        .records
        .iter()
        .filter_map(|h| match &h.fill {
            pvec_facade::components::Fill::Pattern { angle, .. } => Some(angle.to_bits()),
            _ => None,
        })
        .collect();
    assert!(
        angles.len() >= 3,
        "#221: angled pattern hatches, got {} angles",
        angles.len()
    );
    let paints = FillPaintStream::decode(
        &stream_of(&reader, FillPaintStream::CAPABILITY)
            .expect("#221: fill paint")
            .payload,
    )
    .unwrap();
    assert!(
        !paints.tilings.is_empty() && !paints.assignments.is_empty(),
        "#221: a tiled fill"
    );
    paints.validate(hatches.records.len() as u32).unwrap();
    let entities = reader.entities().unwrap();
    let known: BTreeSet<u32> = entities.iter().map(|(e, _)| e.index()).collect();
    assert!(
        hatches
            .records
            .iter()
            .flat_map(|h| &h.boundary)
            .all(|b| known.contains(&b.index()))
    );
    assert!(
        reader.spatial_directory().unwrap().unwrap().cells() >= 3,
        "#221: three blocks"
    );
    let manifest = json(&committed_manifest("pattern-hatch"));
    assert_eq!(manifest["primitives"]["hatches"], hatches.records.len());
}

fn container(bytes: Vec<u8>) -> ContainerReader<MemorySource<Vec<u8>>> {
    ContainerReader::open(MemorySource::new(bytes), ReaderConfig::default())
        .expect("#221: the damaged file opens")
}

#[test]
fn issue_221_damaged_refuses_exactly_the_three_named_blocks_and_reads_every_other() {
    let bytes = committed("damaged");
    let manifest = json(&committed_manifest("damaged"));
    let named: Vec<(u32, String)> = manifest["refused"]
        .as_array()
        .expect("#221: the manifest names the refused blocks")
        .iter()
        .map(|r| {
            (
                r["block"].as_u64().unwrap() as u32,
                r["rule"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        named.len(),
        3,
        "#221: one truncated hot block, one checksum, one cut in a record"
    );
    let found = refusals(&bytes);
    let blocks = |v: &[(u32, String)]| v.iter().map(|(b, _)| *b).collect::<Vec<_>>();
    assert_eq!(
        blocks(&found),
        blocks(&named),
        "#221: the reader refuses exactly the named blocks"
    );
    assert_eq!(found, named, "#221: each block is refused with the rule the manifest names");
    let causes: Vec<(&str, &str)> = manifest["refused"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["rule"].as_str().unwrap(), r["cause"].as_str().unwrap()))
        .collect();
    assert!(
        causes
            .iter()
            .any(|(rule, cause)| *rule == "CODEC-01" && cause.contains("more to write than")),
        "#221: the CODEC-01 cause says what CODEC-01 refuses, got {causes:?}"
    );
    let reader = container(bytes.clone());
    let kinds: Vec<Option<BlockKind>> = reader.entries().iter().map(|e| e.block_kind()).collect();
    let refused: BTreeSet<u32> = named.iter().map(|(b, _)| *b).collect();
    let hot_refused = named
        .iter()
        .filter(|(b, _)| kinds[*b as usize] == Some(BlockKind::Hot))
        .count();
    assert_eq!(hot_refused, 2);
    assert_eq!(
        named
            .iter()
            .filter(|(b, _)| kinds[*b as usize] == Some(BlockKind::Components))
            .count(),
        1
    );
    let rules: BTreeSet<&str> = named.iter().map(|(_, r)| r.as_str()).collect();
    assert_eq!(
        rules.len(),
        3,
        "#221: three different errors, got {rules:?}"
    );
    for (i, kind) in kinds.iter().enumerate() {
        let id = BlockId(i as u32);
        if refused.contains(&(i as u32)) {
            continue;
        }
        let block = reader
            .read_block(id)
            .unwrap_or_else(|e| panic!("#221: block {i} was refused: {e:?}"));
        if *kind == Some(BlockKind::Hot) {
            block
                .hot()
                .unwrap_or_else(|e| panic!("#221: hot block {i} was refused: {e:?}"));
        }
    }
}

#[test]
fn issue_221_damaged_is_a_copy_of_pattern_hatch_with_the_same_blocks() {
    let source = container(committed("pattern-hatch"));
    let damaged = container(committed("damaged"));
    assert_eq!(source.entries().len(), damaged.entries().len());
    assert_ne!(committed("pattern-hatch"), committed("damaged"));
    let manifest = json(&committed_manifest("damaged"));
    assert_eq!(manifest["source"], "pattern-hatch");
    assert_eq!(manifest["blocks"], damaged.entries().len());
}
