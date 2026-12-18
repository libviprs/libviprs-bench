import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { buildData } from '../report/build-data.mjs';
import { computeDigests } from './canonical-json.mjs';
import { CONFIG, IMPORTER, emptyHistory, scratch } from './test-material.mjs';

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const readJson = (p) => JSON.parse(readFileSync(p, 'utf8'));

const STORAGE_FULL = '20261218T044403Z-bddb557cc7d2b010546aa46e9928eab9c686e2e7-d09d7115.json';
const ENGINES_FULL = '20261218T045647Z-bddb557cc7d2b010546aa46e9928eab9c686e2e7-d09d7115.json';
const ENGINES_2026_09 = '20260915T021911Z-809ee8014d002518ce55edaceba698ca7a8b8a79-a7bac4a9.json';

function convert(legacyDir, file, extra = []) {
  const root = join(scratch(), 'archive');
  const out = join(root, `bench-${legacyDir}`);
  const history = emptyHistory();
  const result = spawnSync(
    process.execPath,
    [
      IMPORTER,
      '--document', join(repoRoot, 'archive', legacyDir, file),
      '--archive', join(repoRoot, 'archive', legacyDir),
      '--history', history,
      '--config', CONFIG,
      '--bench-run-archive', out,
      ...extra,
    ],
    { encoding: 'utf8' },
  );
  return { root, out, history, code: result.status, err: result.stderr };
}

function converted(legacyDir, file) {
  const run = convert(legacyDir, file);
  assert.equal(run.code, 0, run.err);
  const [row] = readJson(join(run.out, 'index.json'));
  return { ...run, row, doc: readJson(join(run.out, row.file)), legacy: readJson(join(repoRoot, 'archive', legacyDir, file)) };
}

const measured = (legacy) => legacy.cells.filter((c) => c.outcome === 'ok');

test('a storage document converts to one sealed bench-run document in its own archive directory', () => {
  const { row, doc, out } = converted('storage', STORAGE_FULL);
  assert.equal(doc.schema, 'bench-run');
  assert.equal(doc.suite, 'bench.storage');
  assert.equal(row.suite, 'bench.storage');
  assert.ok(existsSync(join(out, row.file)));
  assert.equal(computeDigests(doc).document, doc.integrity.document);
  assert.equal(row.documentDigest, doc.integrity.document);
  assert.equal(row.runId.startsWith(STORAGE_FULL.replace('.json', '')), true);
  assert.equal(doc.provenance.emulated, false);
  assert.ok(Array.isArray(doc.rows) && doc.rows.length > 0);
});

test('the archive index the report walks names the new suite directory', () => {
  const { root } = converted('storage', STORAGE_FULL);
  assert.deepEqual(readJson(join(root, 'index.json')), [{ suite: 'bench-storage' }]);
});

test('a measured storage cell keeps its median, with wall in seconds', () => {
  const { doc, legacy } = converted('storage', STORAGE_FULL);
  const cell = measured(legacy).find((c) => c.key === 'generate.wall' && c.backend === 'pmtiles');
  const row = doc.rows.find(
    (r) =>
      r.metric === 'wall_s' &&
      r.cell.arm === 'pmtiles' &&
      r.cell.scenario === 'generate' &&
      r.cell.cell === cell.cell &&
      r.cell.source === cell.source,
  );
  assert.ok(row, 'the generate wall row of the first pmtiles cell is in the document');
  assert.equal(row.value, cell.median / 1000);
  assert.equal(row.unit, 's');
});

test('a storage metric with no inventory counterpart keeps its name, unit and value', () => {
  const { doc, legacy } = converted('storage', STORAGE_FULL);
  const cell = measured(legacy).find((c) => c.metric === 'p50' && c.key === 'open.p50');
  const row = doc.rows.find(
    (r) => r.metric === 'p50' && r.cell.scenario === 'open' && r.cell.arm === cell.backend && r.cell.cell === cell.cell,
  );
  assert.equal(row.value, cell.median);
  assert.equal(row.unit, 'us');
});

test('the replicate pass of the control cell is not a second row', () => {
  const { doc } = converted('storage', STORAGE_FULL);
  const ids = doc.rows.map((r) => JSON.stringify([r.metric, r.cell]));
  assert.equal(new Set(ids).size, ids.length);
});

test('the 15 refused pmtiles generate rows are kept as rows with no value and their reason', () => {
  const { doc } = converted('storage', STORAGE_FULL);
  const empty = doc.rows.filter((r) => r.value === null);
  const refused = empty.filter((r) => r.cell.scenario.startsWith('generate') && r.cell.arm === 'pmtiles');
  assert.equal(refused.length, 15);
  for (const r of refused) {
    const note = doc.notTaken.find((n) => n.metric === r.metric && JSON.stringify(n.cell) === JSON.stringify(r.cell));
    assert.ok(note, `${r.metric} ${JSON.stringify(r.cell)} carries no reason`);
    assert.match(note.note, /refused: allocated_bytes differs between reps/);
  }
});

test('an engines document converts, with peak memory in bytes', () => {
  const { doc, legacy } = converted('engines', ENGINES_FULL);
  assert.equal(doc.suite, 'bench.engines');
  const cell = measured(legacy).find((c) => c.metric === 'peak_rss_mb');
  const row = doc.rows.find(
    (r) => r.metric === 'peak_rss_bytes' && r.cell.arm === cell.backend && r.cell.cell === cell.cell && r.cell.scenario === cell.scenario,
  );
  assert.equal(row.value, Math.round(cell.median * 1048576));
  assert.equal(computeDigests(doc).document, doc.integrity.document);
});

test('the first engines document, which predates the starting load, converts too', () => {
  const { doc } = converted('engines', ENGINES_2026_09);
  assert.equal(doc.suite, 'bench.engines');
  assert.ok(doc.rows.length > 0);
});

test('the converted run is written into the history under its own family', () => {
  const { history, row } = converted('storage', STORAGE_FULL);
  const entries = readJson(history);
  assert.deepEqual(entries.map((e) => e.family).sort(), ['bench-storage', 'storage']);
  assert.ok(entries.some((e) => e.runId === row.runId && e.family === 'bench-storage'));
});

test('the report reads the converted family, refused rows included', () => {
  const { root } = converted('storage', STORAGE_FULL);
  const data = buildData({ archive: root, suites: join(repoRoot, 'bench', 'suites.json') });
  const suite = data.suites.find((s) => s.id === 'bench.storage');
  assert.ok(suite, 'the report has a bench.storage suite');
  assert.ok(suite.benchmarks.length > 0);
  const withReason = suite.benchmarks.filter((b) => b.points.some((p) => p.value === null && p.reason !== null));
  assert.ok(withReason.length >= 15, `only ${withReason.length} refused benchmarks are listed`);
});

test('a dry run writes no bench-run archive', () => {
  const run = convert('storage', STORAGE_FULL, ['--dry-run']);
  assert.equal(run.code, 0, run.err);
  assert.equal(existsSync(run.out), false);
});

test('every archived storage and engines run has its bench-run counterpart in the committed archive', () => {
  for (const family of ['storage', 'engines']) {
    const legacy = readJson(join(repoRoot, 'archive', family, 'index.json'));
    const dir = join(repoRoot, 'archive', `bench-${family}`);
    assert.ok(existsSync(join(dir, 'index.json')), `archive/bench-${family} has no index`);
    const names = readJson(join(dir, 'index.json')).map((r) => r.runId);
    for (const run of legacy) {
      const counterpart = names.filter((id) => id.startsWith(run.runId + '-'));
      assert.equal(counterpart.length, 1, `${family} ${run.runId} has ${counterpart.length} bench-run documents`);
    }
    assert.equal(readdirSync(dir).filter((f) => f.endsWith('.json') && f !== 'index.json').length, legacy.length);
  }
});
