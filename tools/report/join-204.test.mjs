import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { canonicalJson, computeDigests } from '../publish/canonical-json.mjs';
import { buildData } from './build-data.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, '..', '..');
const suitesFile = join(repo, 'bench', 'suites.json');
const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'));
const pvecDir = join(repo, 'archive', 'libviprs-pvec-convert');
const template = readJson(
  join(pvecDir, readdirSync(pvecDir).find((f) => f.startsWith('20261106T113651Z') && f !== 'index.json')),
);

function benchmarksOf(documents) {
  const root = mkdtempSync(join(tmpdir(), 'g204-store-'));
  const dir = join(root, 'archive');
  const suite = 'libviprs.pvec-convert';
  const dirName = 'libviprs-pvec-convert';
  mkdirSync(join(dir, dirName), { recursive: true });
  const index = documents.map((rows, i) => {
    const doc = structuredClone(template);
    doc.suite = suite;
    doc.legacy = false;
    doc.fixtures = [{ id: suite + '/doc-cells', digest: 'unrecorded' }];
    doc.rows = rows;
    doc.notTaken = [];
    doc.startedAt = '2026-12-1' + i + 'T00:00:00Z';
    doc.integrity.document = computeDigests(doc).document;
    const file = 'run' + i + '.json';
    writeFileSync(join(dir, dirName, file), canonicalJson(doc));
    return { runId: 'r' + i, documentDigest: doc.integrity.document, startedAt: doc.startedAt, role: 'history', file };
  });
  writeFileSync(join(dir, dirName, 'index.json'), JSON.stringify(index));
  writeFileSync(join(dir, 'index.json'), JSON.stringify([{ suite: dirName }]));
  try {
    return buildData({ archive: dir, suites: suitesFile }).suites.find((s) => s.id === suite).benchmarks;
  } finally {
    rmSync(root, { recursive: true });
  }
}

const row = (metric, value, cell) => ({ metric, kind: 'time', value, unit: 's', host: 'MERCURY', cell });

const legacyCell = {
  key: 'bounded_memory/direct/block_heavy/x0.5',
  bench: 'bounded_memory',
  cell: 'block_heavy',
  strategy: 'direct',
  scale: '0.5',
  rss_is_per_run: 'true',
  unstable: 'true',
  within_rss_ceiling: 'true',
  within_tracked_ceiling: 'true',
};
const writerCell = { bench: 'bounded_memory', cell: 'block_heavy', strategy: 'direct', scale: 0.5 };

test('204: a legacy wall_secs_median row and a writer wall_secs row with one bench, cell, strategy and scale land on one series', () => {
  const found = benchmarksOf([[row('wall_secs_median', 1.4, legacyCell)], [row('wall_secs', 1.5, writerCell)]]);
  const walls = found.filter((b) => b.metric === 'wall_secs');
  assert.equal(walls.length, 1);
  assert.deepEqual(
    walls[0].points.map((p) => p.value),
    [1.4, 1.5],
  );
});

test('204: the series id of a legacy row and of a writer row is the same string', () => {
  const legacy = benchmarksOf([[row('wall_secs_median', 1.4, legacyCell)]]);
  const writer = benchmarksOf([[row('wall_secs', 1.5, writerCell)]]);
  assert.equal(legacy[0].id, writer[0].id);
});

test('204: rows that differ in strategy or scale or spill_budget stay on separate series', () => {
  const found = benchmarksOf([
    [
      row('wall_secs_median', 1, legacyCell),
      row('wall_secs_median', 2, { ...legacyCell, strategy: 'spill', spill_budget: '67108864' }),
      row('wall_secs_median', 3, { ...legacyCell, scale: '1' }),
    ],
  ]);
  assert.equal(found.filter((b) => b.metric === 'wall_secs').length, 3);
});

test('204: the legacy normalization mixes stay three series, the mix read from the legacy key', () => {
  const cell = (mix) => ({ key: 'normalization/block_heavy/mix' + mix, bench: 'normalization', cell: 'block_heavy', unstable: 'false' });
  const found = benchmarksOf([
    [row('pass_secs_median', 1, cell(0)), row('pass_secs_median', 2, cell(50)), row('pass_secs_median', 3, cell(90))],
    [
      row('pass_secs', 4, { bench: 'normalization', cell: 'block_heavy', mix: 0 }),
      row('pass_secs', 5, { bench: 'normalization', cell: 'block_heavy', mix: 50 }),
      row('pass_secs', 6, { bench: 'normalization', cell: 'block_heavy', mix: 90 }),
    ],
  ]);
  const passes = found.filter((b) => b.metric === 'pass_secs');
  assert.equal(passes.length, 3);
  for (const b of passes) assert.deepEqual(b.points.map((p) => p.value !== null), [true, true]);
});

test('204: a writer scale of 1 joins the legacy scale "1.0"', () => {
  const found = benchmarksOf([
    [row('wall_secs_median', 1.4, { ...legacyCell, scale: '1.0' })],
    [row('wall_secs', 1.5, { ...writerCell, scale: 1 })],
  ]);
  const walls = found.filter((b) => b.metric === 'wall_secs');
  assert.equal(walls.length, 1);
  assert.deepEqual(
    walls[0].points.map((p) => p.value),
    [1.4, 1.5],
  );
});

test('204: a writer spill_budget number joins the legacy spill_budget string', () => {
  const found = benchmarksOf([
    [row('wall_secs_median', 1.4, { ...legacyCell, strategy: 'spill', spill_budget: '67108864' })],
    [row('wall_secs', 1.5, { ...writerCell, strategy: 'spill', spill_budget: 67108864 })],
  ]);
  const walls = found.filter((b) => b.metric === 'wall_secs');
  assert.equal(walls.length, 1);
  assert.equal(walls[0].points.length, 2);
});

test('204: a legacy direct row with spill_budget none joins a writer direct row with no spill_budget', () => {
  const found = benchmarksOf([
    [row('wall_secs_median', 1.4, { ...legacyCell, spill_budget: 'none' })],
    [row('wall_secs', 1.5, writerCell)],
  ]);
  const walls = found.filter((b) => b.metric === 'wall_secs');
  assert.equal(walls.length, 1);
  assert.equal(walls[0].points.length, 2);
});

test('204: a legacy row with spill_budget none stays apart from a spill row with a budget', () => {
  const found = benchmarksOf([
    [
      row('wall_secs_median', 1, { ...legacyCell, spill_budget: 'none' }),
      row('wall_secs_median', 2, { ...legacyCell, strategy: 'spill', spill_budget: '67108864' }),
      row('wall_secs_median', 3, { ...legacyCell, strategy: 'spill', spill_budget: '134217728' }),
    ],
  ]);
  assert.equal(found.filter((b) => b.metric === 'wall_secs').length, 3);
});

test('204: a cell with no bench field is left exactly as the document wrote it', () => {
  const cell = { section: 'Provider extraction, arm64', tableLine: 360, depth: '1' };
  const found = benchmarksOf([[row('ns_per_instance', 7, cell)]]);
  assert.deepEqual(found[0].cell, cell);
});

test('204: the real archive loses no row to the join, and every document keeps its own bytes', () => {
  const entries = readJson(join(pvecDir, 'index.json'));
  let rows = 0;
  for (const entry of entries) {
    const doc = readJson(join(pvecDir, entry.file));
    rows += doc.rows.length;
    assert.equal(computeDigests(doc).document, doc.integrity.document, entry.file);
  }
  const data = buildData({ archive: join(repo, 'archive'), suites: suitesFile });
  const suite = data.suites.find((s) => s.id === 'libviprs.pvec-convert');
  const points = suite.benchmarks.reduce((n, b) => n + b.points.filter((p) => p.value !== null).length, 0);
  assert.equal(points, rows);
});
