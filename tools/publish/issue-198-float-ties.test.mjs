import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { canonicalJson, computeDigests } from './canonical-json.mjs';

const archiveDir = join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'archive');

const rustPrints = [
  ['81.26321411132812', '81.26321411132813'],
  ['12.288406372070312', '12.288406372070313'],
  ['1005.9837036132812', '1005.9837036132813'],
  ['980.6792602539062', '980.6792602539063'],
  ['209.60598754882812', '209.60598754882813'],
  ['1012.3726196289062', '1012.3726196289063'],
  ['217.50967407226562', '217.50967407226563'],
  ['-81.26321411132812', '-81.26321411132813'],
];

for (const [jsDigits, rustDigits] of rustPrints) {
  test(`issue 198: the double that JavaScript prints as ${jsDigits} canonicalises to ${rustDigits}, as the Rust sealer writes it`, () => {
    const value = Number(jsDigits);
    assert.equal(canonicalJson({ value }), `{"value":${rustDigits}}`);
  });
}

test('issue 198: a number with a single shortest form is untouched', () => {
  for (const value of [0.1, 5.4636891682942705, 148323.59375, 0.000001, 123456789.125, -2.5]) {
    assert.equal(canonicalJson(value), String(value));
  }
});

const benchRuns = [];
for (const suite of readdirSync(archiveDir)) {
  let index;
  try {
    index = JSON.parse(readFileSync(join(archiveDir, suite, 'index.json'), 'utf8'));
  } catch {
    continue;
  }
  for (const entry of Array.isArray(index) ? index : index.entries) {
    const file = join(archiveDir, suite, entry.file);
    const doc = JSON.parse(readFileSync(file, 'utf8'));
    if (doc.schema === 'bench-run') benchRuns.push({ name: `${suite}/${entry.file}`, doc, entry });
  }
}

test('issue 198: the archive holds bench-run documents to check', () => {
  assert.ok(benchRuns.length >= 44, `found ${benchRuns.length}`);
});

for (const { name, doc, entry } of benchRuns) {
  test(`issue 198: ${name} verifies under computeDigests against its seal and its index entry`, () => {
    const recomputed = computeDigests(doc).document;
    assert.equal(recomputed, doc.integrity.document);
    assert.equal(recomputed, entry.documentDigest);
  });
}
