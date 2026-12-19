# Benchmark fixture provenance

This directory is `.gitignore`d for working fixtures (large, locally-generated
`*.pdf` / `*.tiff` / `*.png` / … files are never tracked). The **one**
deliberately committed exception is a small, freely-licensed, real-content PDF
page — the first non-synthetic benchmark workload (issues #30 / #31). Every
committed fixture is pinned by SHA-256 here and enforced by
`tests/pdf_fixture.rs`, so it can never drift silently.

## `cc_licenses_mapping.pdf`

A single-page vector infographic, "Open Content — Creative Commons Licenses
Mapping (EN, colors)", used as the real-content workload for the rasterized-PDF
scalability series. It is dense vector content (tables, icons, colored
call-outs), so rasterizing it at increasing DPI is a meaningful stand-in for a
full-page blueprint — unlike the synthetic gradient it sits alongside.

| Field | Value |
| --- | --- |
| Source page | <https://commons.wikimedia.org/wiki/File:Open_Content_-_Creative_Commons_Licenses_Mapping_(EN,_colors).pdf> |
| Direct download | <https://upload.wikimedia.org/wikipedia/commons/e/e7/Open_Content_-_Creative_Commons_Licenses_Mapping_%28EN%2C_colors%29.pdf> |
| Author | Puersheng (Wikimedia Commons) |
| License | **CC0 1.0 Universal** (Public Domain Dedication) — <https://creativecommons.org/publicdomain/zero/1.0/> |
| Retrieved | 2026-07-20 |
| Size | 65056 bytes |
| Pages | 1 |
| Page size | 1190.52 × 841.861 pt (A3 landscape) |
| Producer | LibreOffice 6.0 |
| SHA-256 | `6012f1c07704f27014737da1585dd7780e215ae6e6df27a3804d4aacfa80db0d` |

**License note.** The compiled work is released under CC0 1.0 by its author, so
it may be redistributed for any purpose with no conditions. The source file
page additionally credits the embedded Creative Commons license symbols (©
Creative Commons) and the complementary Openmoji icons (CC BY-SA 4.0); this
fixture redistributes the work verbatim, unmodified, with full attribution
recorded here, which satisfies those upstream terms as well.

### Verifying the checksum

```sh
shasum -a 256 fixtures/cc_licenses_mapping.pdf
# → 6012f1c07704f27014737da1585dd7780e215ae6e6df27a3804d4aacfa80db0d
```

`tests/pdf_fixture.rs` enforces the same digest against the committed bytes
(`include_bytes!`) and asserts it appears in this note, mirroring how
`tests/pdfium_provenance.rs` pins the PDFium binary digests against the
Dockerfile. If the fixture is ever intentionally replaced, update the bytes,
the `FIXTURE_SHA256` constant in that test, and this table together.

## `pvec/`: the counter fixtures (#221)

These four are generated, not downloaded, and they are committed because they are small (the four together
come to about 125 KB). They exist so planviewer's straight walk has something to count for the paint kinds
that no earlier fixture carries: dashes, text, pattern hatches and damaged blocks (iasbuilt/planviewer#2067).

| File | Size in bytes | SHA-256 |
| --- | --- | --- |
| `dash-phase.pvec` | 21688 | `bf3aa481345c64ce6539fda9b067a353157a14fe86e606aace9dc58763ed5fec` |
| `text-runs.pvec` | 98504 | `4ebc340023e7c359499af7416c3bfe5ff6f8c9755ca2a952779d51c6c3c3532b` |
| `pattern-hatch.pvec` | 3424 | `d4a511450a72ff2029470c08f3c3ba56eb64d23d1276edccb9ee1e065518fe9b` |
| `damaged.pvec` | 3424 | `3ba23cd48aaa39c74c714820dbc6f4fce3aad02a5db84df6a5fc46e6867ab05d` |

Every one of them was written by `cargo run --features pvec --bin pvec-fixtures`, which is
`src/pvec_fixtures.rs`, against the PVec crates this crate pins in `Cargo.toml`: libviprs/pvec at
rev `911ac257a2a88c099e0916c8df7fdba36038e09f`. Each file has a `<name>.manifest.json` beside it with the entities per kind, the block
count, the primitive counts, the same rev and the same sha256. Nothing in the generator is random: the only
noise is a fixed-seed mix, so the same rev gives the same bytes.

- `dash-phase.pvec`: 256 dashed polylines with corners in two phases (0 and 2.5), plus one dashed line that
  spans the whole sheet and so runs across the block boundaries.
- `text-runs.pvec`: 2,000 texts in two orientations and three heights over 1,250 anchor entities (1,000 with
  one text, 250 with a run of four), with a paint order that interleaves strokes and texts.
- `pattern-hatch.pvec`: 24 hatches over 24 boundary polylines in three blocks, 18 of them angled pattern
  hatches and 6 of them a tiled fill.
- `damaged.pvec`: a copy of `pattern-hatch.pvec` with one block failing its checksum, one hot block cut
  short and the component block cut inside a record. The manifest names the three blocks and the rule each one
  is refused with, and the other blocks read.

The pinned rev has no varints in its hot or component encodings (only the identity pages use them), so the
third cut lands inside a component record instead of inside a varint.

### Regenerating and checking

```sh
cargo run --features pvec --bin pvec-fixtures
cargo test --features pvec --test pvec_fixtures
```

`tests/pvec_fixtures.rs` regenerates each fixture and compares it byte for byte with the committed file and
manifest, checks that this note names the pinned rev and every sha256 above, and opens each file to check the
manifest counts. If the pvec pin moves, regenerate, then update the bytes, the manifests and this table
together.
