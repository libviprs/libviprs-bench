use std::collections::BTreeSet;
use std::f64::consts::{FRAC_PI_2, PI};

use pvec_capabilities::Registry;
use pvec_components::{HatchRecord, TextRecord};
use pvec_container::directory::{BLOCK_ENTRY_FIELDS, BlockKind, ENTRY_LEN, parse_directory};
use pvec_container::integrity::{artifact_digest, block_checksum};
use pvec_container::reader::{BlockId, ContainerReader, ReaderConfig};
use pvec_container::source::MemorySource;
use pvec_container::spec::m;
use pvec_container::{Header, Manifest as ContainerManifest};
use pvec_facade::components::{
    Fill, FillAssignment, FillPaintStream, FillRule, FillSource, HatchStream, ItemKind,
    LineStyleDef, LineStyleStream, PaintOrderStream, PaintRun, StrokeWidth, TextStream, Tiling,
    TilingPrimitive,
};
use pvec_facade::unstable::Aabb;
use pvec_facade::{Bounds2, Curve, EntityId, Manifest, PvecError, PvecReader, PvecWriter};
use pvec_geometry::{Point2, Polyline};
use serde_json::{Value, json};

use crate::sha256::sha256_hex;

fn id(n: u32) -> EntityId {
    EntityId::new(n).expect("the fixture ids are small")
}

fn polyline(points: &[[f64; 2]]) -> Curve {
    let vertices = points.iter().map(|p| Point2 { x: p[0], y: p[1] }).collect();
    Curve::Polyline(
        Polyline::new(vertices).expect("the fixture polylines have two distinct vertices"),
    )
}

fn writer(cell_capacity: u32) -> PvecWriter {
    let manifest = Manifest {
        metres_per_unit: 1.0,
        bounds: Bounds2 {
            min: [0.0, 0.0],
            max: [1000.0, 1000.0],
        },
        capabilities: Vec::new(),
        producer_id: "libviprs-bench-pvec-fixtures".into(),
        producer_version: env!("CARGO_PKG_VERSION").into(),
    };
    PvecWriter::new_indexed(manifest, cell_capacity, None).expect("the indexed writer opens")
}

fn jitter(state: &mut u64, spread: f64) -> f64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    ((z >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 2.0 * spread
}

pub fn dash_phase() -> Vec<u8> {
    let mut w = writer(32);
    let mut seed = 221;
    let mut count = 0;
    for column in 0..16 {
        for row in 0..16 {
            let (x, y) = (
                20.0 + f64::from(column) * 60.0,
                20.0 + f64::from(row) * 60.0,
            );
            let points = [
                [x, y],
                [
                    x + 22.0 + jitter(&mut seed, 3.0),
                    y + 12.0 + jitter(&mut seed, 3.0),
                ],
                [
                    x + 40.0 + jitter(&mut seed, 3.0),
                    y - 6.0 + jitter(&mut seed, 3.0),
                ],
                [
                    x + 46.0 + jitter(&mut seed, 3.0),
                    y + 24.0 + jitter(&mut seed, 3.0),
                ],
                [
                    x + 20.0 + jitter(&mut seed, 3.0),
                    y + 34.0 + jitter(&mut seed, 3.0),
                ],
            ];
            w.push(id(count), &polyline(&points)).unwrap();
            count += 1;
        }
    }
    w.push(
        id(count),
        &polyline(&[[10.0, 500.0], [500.0, 520.0], [990.0, 500.0]]),
    )
    .unwrap();
    let style = |name: &str, phase| LineStyleDef {
        name: name.into(),
        dashes: vec![6.0, 3.0, 1.0, 3.0],
        width: Some(StrokeWidth::Width(0.5)),
        phase,
        visible: true,
    };
    let styles = LineStyleStream {
        styles: vec![style("dash-phase-0", 0.0), style("dash-phase-2.5", 2.5)],
        assignments: (0..=count).map(|n| (id(n), n % 2)).collect(),
    };
    w.components(styles.into_stream(&Registry::v1()).unwrap())
        .unwrap();
    w.finish().unwrap()
}

pub fn text_runs() -> Vec<u8> {
    let mut w = writer(128);
    let mut anchors = Vec::new();
    for n in 0..1250u32 {
        let (x, y) = (
            10.0 + f64::from(n % 50) * 19.6,
            10.0 + f64::from(n / 50) * 39.0,
        );
        w.push(id(n), &polyline(&[[x, y], [x + 12.0, y]])).unwrap();
        anchors.push([x, y]);
    }
    let heights = [2.5, 3.5, 5.0];
    let records = (0..2000u32)
        .map(|t| {
            let anchor = if t < 1000 { t } else { 1000 + (t - 1000) / 4 };
            let [x, y] = anchors[anchor as usize];
            TextRecord {
                entity: id(anchor),
                x,
                y: y + 1.0 + f64::from(t % 4),
                height: heights[(t % 3) as usize],
                rotation: if t % 2 == 0 { 0.0 } else { FRAC_PI_2 },
                text: format!("T{t:04}"),
            }
        })
        .collect();
    let run = |kind, first, count| PaintRun { kind, first, count };
    let order = PaintOrderStream {
        runs: vec![
            run(ItemKind::Stroke, 0, 1000),
            run(ItemKind::Text, 0, 1000),
            run(ItemKind::Stroke, 1000, 250),
            run(ItemKind::Text, 1000, 1000),
        ],
    };
    w.components(TextStream { records }.into_stream(&Registry::v1()).unwrap())
        .unwrap();
    w.components(order.into_stream(&Registry::v1()).unwrap())
        .unwrap();
    w.finish().unwrap()
}

pub fn pattern_hatch() -> Vec<u8> {
    let mut w = writer(8);
    let mut seed = 2067;
    for n in 0..24u32 {
        let (cluster, slot) = (n / 8, n % 8);
        let x = 50.0 + f64::from(cluster) * 350.0 + f64::from(slot % 4) * 70.0;
        let y = 100.0 + f64::from(slot / 4) * 120.0;
        let s = 40.0 + jitter(&mut seed, 6.0);
        let ring = match n % 3 {
            0 => vec![[x, y], [x + s, y], [x + s, y + s], [x, y + s], [x, y]],
            1 => vec![[x, y], [x + s, y], [x + s / 2.0, y + s], [x, y]],
            _ => vec![
                [x + s / 2.0, y],
                [x + s, y + s / 3.0],
                [x + s, y + 2.0 * s / 3.0],
                [x + s / 2.0, y + s],
                [x, y + 2.0 * s / 3.0],
                [x, y + s / 3.0],
                [x + s / 2.0, y],
            ],
        };
        w.push(id(n), &polyline(&ring)).unwrap();
    }
    let names = ["ANSI31", "ANSI37", "AR-CONC"];
    let records = (0..24u32)
        .map(|n| HatchRecord {
            boundary: vec![id(n)],
            fill: if n < 18 {
                Fill::Pattern {
                    name: names[(n % 3) as usize].into(),
                    angle: f64::from(n) * PI / 9.0,
                    scale: 1.0 + f64::from(n % 3) * 0.5,
                    rgba: 0x2020_20ff,
                }
            } else {
                Fill::Solid { rgba: 0xc0c0_c0ff }
            },
        })
        .collect::<Vec<_>>();
    let tiling = Tiling {
        coloured: true,
        x_step: 4.0,
        y_step: 4.0,
        cell: [0.0, 0.0, 4.0, 4.0],
        transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        primitives: vec![
            TilingPrimitive::Polygon {
                rule: FillRule::NonZero,
                rgba: 0x3060_c0ff,
                points: vec![[0.5, 0.5], [1.5, 0.5], [1.5, 1.5], [0.5, 1.5]],
            },
            TilingPrimitive::Polyline {
                rgba: 0x3060_c0ff,
                width: 0.2,
                points: vec![[0.0, 4.0], [4.0, 0.0]],
            },
        ],
    };
    let paint = FillPaintStream {
        gradients: Vec::new(),
        tilings: vec![tiling],
        assignments: (18..24)
            .map(|hatch| FillAssignment {
                hatch,
                rule: FillRule::NonZero,
                paint: FillSource::Tiling(0),
            })
            .collect(),
    };
    let order = PaintOrderStream {
        runs: vec![
            PaintRun {
                kind: ItemKind::Fill,
                first: 0,
                count: 24,
            },
            PaintRun {
                kind: ItemKind::Stroke,
                first: 0,
                count: 24,
            },
        ],
    };
    let registry = Registry::v1();
    w.components(HatchStream { records }.into_stream(&registry).unwrap())
        .unwrap();
    w.components(paint.into_stream(&registry).unwrap()).unwrap();
    w.components(order.into_stream(&registry).unwrap()).unwrap();
    w.finish().unwrap()
}

pub fn damaged() -> Vec<u8> {
    let mut bytes = pattern_hatch();
    let length = bytes.len() as u64;
    let header = Header::parse(&bytes[..bytes.len().min(4096)], length).expect("a valid header");
    let manifest_at = header.manifest_offset as usize;
    let manifest = ContainerManifest::parse(
        &bytes[manifest_at..manifest_at + header.manifest_length as usize],
        &header,
        length,
    )
    .expect("a valid manifest");
    let directory = manifest.directories[0];
    let entries = parse_directory(
        &bytes[directory.offset as usize..(directory.offset + directory.length) as usize],
        u64::from(header.header_len),
        length,
    )
    .expect("a valid directory");
    let checksums = manifest.block_checksums.expect("a sealed file").offset as usize;
    let field = |block: usize, name: &str| {
        let f = BLOCK_ENTRY_FIELDS
            .iter()
            .find(|f| f.name == name)
            .expect("a directory field");
        directory.offset as usize + block * ENTRY_LEN + f.offset
    };
    let hot: Vec<usize> = (0..entries.len())
        .filter(|i| entries[*i].block_kind() == Some(BlockKind::Hot))
        .collect();
    let components = (0..entries.len())
        .find(|i| entries[*i].block_kind() == Some(BlockKind::Components))
        .expect("a component block");
    let flipped = &entries[hot[0]];
    bytes[(flipped.offset + u64::from(flipped.stored_length) / 2) as usize] ^= 0x01;
    let cuts = [
        (hot[1], (entries[hot[1]].stored_length / 2) & !7),
        (components, entries[components].stored_length * 2 / 3),
    ];
    for (block, keep) in cuts {
        let at = entries[block].offset as usize;
        for name in ["stored_length", "uncompressed_length"] {
            bytes[field(block, name)..field(block, name) + 4].copy_from_slice(&keep.to_le_bytes());
        }
        let sum = block_checksum(&bytes[at..at + keep as usize]);
        bytes[checksums + 8 * block..checksums + 8 * block + 8].copy_from_slice(&sum.to_le_bytes());
    }
    let digest_at = manifest_at + m::ARTIFACT_DIGEST;
    let digest = artifact_digest(&bytes, digest_at);
    bytes[digest_at..digest_at + 32].copy_from_slice(&digest);
    bytes
}

pub fn manifest_json(name: &str, bytes: &[u8]) -> String {
    let mut doc = json!({
        "fixture": name,
        "pvecRev": "911ac257a2a88c099e0916c8df7fdba36038e09f",
        "sha256": sha256_hex(bytes),
        "bytes": bytes.len(),
    });
    let counts = if name == "damaged" {
        let reader = blocks_of(bytes);
        let mut refused = Vec::new();
        for (i, entry) in reader.entries().iter().enumerate() {
            let block = match reader.read_block(BlockId(i as u32)) {
                Ok(block) => block,
                Err(e) => {
                    refused.push((i as u32, e.rule()));
                    continue;
                }
            };
            match entry.block_kind() {
                Some(BlockKind::Hot) => {
                    if let Err(e) = block.hot() {
                        refused.push((i as u32, e.rule()));
                    }
                }
                Some(BlockKind::Components) => {
                    let streams =
                        PvecReader::open(bytes.to_vec()).and_then(|r| r.streams().map(drop));
                    if let Err(e) = streams {
                        refused.push((
                            i as u32,
                            if let PvecError::Read { rule } = e {
                                rule
                            } else {
                                e.to_string()
                            },
                        ));
                    }
                }
                _ => {}
            }
        }
        let named: Vec<Value> = refused
        .iter()
        .map(|(block, rule)| {
            let entry = &reader.entries()[*block as usize];
            let (kind, cause) = match (entry.block_kind(), rule.starts_with("INTEGRITY")) {
                (Some(BlockKind::Hot), true) => ("hot", "the block checksum does not match"),
                (Some(BlockKind::Hot), false) => {
                    (
                        "hot",
                        "the block is cut short and its declared length with it, so it has more to write than that length",
                    )
                }
                _ => ("components", "the block is cut inside a record"),
            };
            json!({"block": block, "kind": kind, "cell": entry.cell, "cause": cause, "rule": rule})
        })
        .collect();
        json!({
            "source": "pattern-hatch",
            "blocks": reader.entries().len(),
            "readable": reader.entries().len() - refused.len(),
            "refused": named,
        })
    } else {
        let reader = PvecReader::open(bytes.to_vec()).expect("the fixture opens");
        let entities = reader.entities().expect("the entities read");
        let directory = reader
            .spatial_directory()
            .expect("a directory reads")
            .expect("an indexed file");
        let streams = reader.streams().expect("the streams read").0;
        let stream = |capability| {
            streams
                .iter()
                .find(|s| s.capability == capability)
                .map(|s| s.payload.clone())
                .expect("a stream")
        };
        let vertices = |curve: &Curve| match curve {
            Curve::Polyline(p) => p.vertices().to_vec(),
            _ => Vec::new(),
        };
        let primitives = match name {
            "dash-phase" => {
                let styles = LineStyleStream::decode(&stream(LineStyleStream::CAPABILITY))
                    .expect("line styles");
                let mut edges = 0;
                let mut widest = (0, 0, 0.0);
                for (entity, _) in &styles.assignments {
                    let curve = &entities
                        .iter()
                        .find(|(e, _)| e == entity)
                        .expect("a dashed entity")
                        .1;
                    let points = vertices(curve);
                    edges += points.len() - 1;
                    let low = [
                        points.iter().map(|p| p.x).fold(f64::MAX, f64::min),
                        points.iter().map(|p| p.y).fold(f64::MAX, f64::min),
                    ];
                    let high = [
                        points.iter().map(|p| p.x).fold(f64::MIN, f64::max),
                        points.iter().map(|p| p.y).fold(f64::MIN, f64::max),
                    ];
                    let cells_met = directory
                        .query(&Aabb::new(low, high).expect("a box"))
                        .count();
                    if high[0] - low[0] > widest.2 {
                        widest = (entity.index(), cells_met, high[0] - low[0]);
                    }
                }
                json!({
                    "dashedPolylines": styles.assignments.len(),
                    "polylineEdges": edges,
                    "styles": styles.styles.iter().map(|s| json!({"name": s.name, "dashes": s.dashes, "phase": s.phase})).collect::<Vec<_>>(),
                    "acrossBlocks": {"entity": widest.0, "cellsMet": widest.1, "extent": widest.2},
                })
            }
            "text-runs" => {
                let texts = TextStream::decode(&stream(TextStream::CAPABILITY)).expect("texts");
                let order = PaintOrderStream::decode(&stream(PaintOrderStream::CAPABILITY))
                    .expect("a paint order");
                let mut anchors = std::collections::BTreeMap::new();
                for t in &texts.records {
                    *anchors.entry(t.entity.index()).or_insert(0u32) += 1;
                }
                let distinct = |values: Vec<f64>| {
                    values
                        .into_iter()
                        .map(f64::to_bits)
                        .collect::<BTreeSet<_>>()
                        .len()
                };
                json!({
                    "texts": texts.records.len(),
                    "anchors": anchors.len(),
                    "soloAnchors": anchors.values().filter(|n| **n == 1).count(),
                    "runAnchors": anchors.values().filter(|n| **n >= 2).count(),
                    "orientations": distinct(texts.records.iter().map(|t| t.rotation).collect()),
                    "heights": distinct(texts.records.iter().map(|t| t.height).collect()),
                    "paintRuns": order.runs.len(),
                })
            }
            _ => {
                let hatches =
                    HatchStream::decode(&stream(HatchStream::CAPABILITY)).expect("hatches");
                let paint = FillPaintStream::decode(&stream(FillPaintStream::CAPABILITY))
                    .expect("fill paint");
                let angles = hatches.records.iter().filter_map(|h| match &h.fill {
                    Fill::Pattern { angle, .. } => Some(angle.to_bits()),
                    Fill::Solid { .. } => None,
                });
                json!({
                    "hatches": hatches.records.len(),
                    "patternHatches": hatches.records.iter().filter(|h| matches!(h.fill, Fill::Pattern { .. })).count(),
                    "patternAngles": angles.collect::<BTreeSet<_>>().len(),
                    "tiledHatches": paint.assignments.len(),
                    "tilings": paint.tilings.len(),
                    "boundaryEntities": hatches.records.iter().map(|h| h.boundary.len()).sum::<usize>(),
                })
            }
        };
        json!({
            "blocks": blocks_of(bytes).entries().len(),
            "cells": directory.cells(),
            "entities": {"polyline": entities.iter().filter(|(_, c)| matches!(c, Curve::Polyline(_))).count(), "total": entities.len()},
            "primitives": primitives,
        })
    };
    doc.as_object_mut()
        .expect("an object")
        .extend(counts.as_object().expect("an object").clone());
    let mut text = serde_json::to_string_pretty(&doc).expect("a document prints");
    text.push('\n');
    text
}

fn blocks_of(bytes: &[u8]) -> ContainerReader<MemorySource<Vec<u8>>> {
    ContainerReader::open(MemorySource::new(bytes.to_vec()), ReaderConfig::default())
        .expect("the fixture opens")
}
