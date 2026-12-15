import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { canonicalJson, computeDigests } from '../publish/canonical-json.mjs';
import { buildData } from './build-data.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, '..', '..');
const suitesFile = join(repo, 'bench', 'suites.json');
const mapFile = join(repo, 'bench', 'metric-map.json');
const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'));
const inventory = readJson(suitesFile);
const writers = readJson(join(here, 'fixtures', 'writer-metrics.json'));
const table = existsSync(mapFile) ? readJson(mapFile) : { suites: {} };
const pvecDir = join(repo, 'archive', 'libviprs-pvec-convert');
const template = readJson(
  join(pvecDir, readdirSync(pvecDir).find((f) => f.startsWith('20261106T113651Z') && f !== 'index.json')),
);

const mapOf = (suite) => table.suites[suite] ?? { map: [], unmapped: {} };
const listed = (suite) => new Set(inventory.suites.find((s) => s.id === suite).metrics.map((m) => m.name));

for (const [suite, entries] of Object.entries(writers)) {
  const metrics = [...new Set(entries.flatMap((e) => e.metrics))];
  test('192: every ' + suite + ' fixture entry names the writer file and the libviprs rev it was read from', () => {
    for (const e of entries) assert.ok(typeof e.source === 'string' && e.source.length > 0 && Array.isArray(e.metrics));
    if (suite !== 'libviprs.conv-fixed') assert.ok(entries.some((e) => /tests\/common\/\w+\.rs .* at libviprs 2d6bce9c$/.test(e.source)));
  });

  test('192: every metric ' + suite + ' writes is listed, mapped or named unmapped', () => {
    const entry = mapOf(suite);
    const known = listed(suite);
    const mapped = new Set(entry.map.map((m) => m.from));
    const unmapped = new Set(Object.keys(entry.unmapped));
    const missing = metrics.filter((name) => !known.has(name) && !mapped.has(name) && !unmapped.has(name));
    assert.deepEqual(missing, []);
  });

  test('192: ' + suite + ' has no name both listed and unmapped, and every unmapped name is one a writer emits', () => {
    const entry = mapOf(suite);
    const known = listed(suite);
    for (const name of Object.keys(entry.unmapped)) {
      assert.ok(!known.has(name), name + ' is listed and unmapped');
      assert.ok(metrics.includes(name), name + ' is unmapped but no writer emits it');
    }
  });

  test('192: every ' + suite + ' mapping lands on an inventory name and says why a name is unmapped', () => {
    const entry = mapOf(suite);
    const known = listed(suite);
    for (const m of entry.map) {
      assert.ok(known.has(m.to), m.from + ' maps to ' + m.to + ', which the inventory does not list');
      assert.ok(metrics.includes(m.from), m.from + ' is mapped but no writer emits it');
    }
    for (const [name, reason] of Object.entries(entry.unmapped)) {
      assert.ok(typeof reason === 'string' && reason.length > 0, name + ' has no reason');
    }
  });
}

function storeOf(suite, dirName, rows) {
  const root = mkdtempSync(join(tmpdir(), 'g19-store-'));
  const dir = join(root, 'archive');
  mkdirSync(join(dir, dirName), { recursive: true });
  const doc = structuredClone(template);
  doc.suite = suite;
  doc.legacy = false;
  doc.fixtures = [{ id: suite + '/doc-cells', digest: 'unrecorded' }];
  doc.rows = rows;
  doc.notTaken = [];
  doc.integrity.document = computeDigests(doc).document;
  const file = 'run.json';
  writeFileSync(join(dir, dirName, file), canonicalJson(doc));
  writeFileSync(
    join(dir, dirName, 'index.json'),
    JSON.stringify([
      { runId: 'r1', documentDigest: doc.integrity.document, startedAt: doc.startedAt, role: 'history', file },
    ]),
  );
  writeFileSync(join(dir, 'index.json'), JSON.stringify([{ suite: dirName }]));
  return { root, dir };
}

function benchmarksOf(suite, dirName, rows) {
  const { root, dir } = storeOf(suite, dirName, rows);
  try {
    return buildData({ archive: dir, suites: suitesFile }).suites.find((s) => s.id === suite).benchmarks;
  } finally {
    rmSync(root, { recursive: true });
  }
}

const row = (metric, value, cell, kind = 'time', unit = 'ms') => ({ metric, kind, value, unit, host: 'MERCURY', cell });

test('192: a pmtiles document lands each figure on the series the inventory names', () => {
  const found = benchmarksOf('libviprs.pmtiles', 'libviprs-pmtiles', [
    row('wall_time_ms', 120, { scenario: 'generate', width: '4096' }),
    row('wall_time_ms', 3, { scenario: 'read_cold', width: '4096' }),
    row('wall_time_ms', 40, { scenario: 'read_concurrent', concurrency: '4' }),
    row('tiles_per_second', 9000, { scenario: 'read_random' }, 'time', 'tiles/s'),
    row('p50_latency_us', 12, { scenario: 'read_random' }, 'time', 'us'),
    row('resource_cost', 0.5, { scenario: 'generate' }, 'time', 'mb*s/tile'),
  ]);
  const byMetric = new Map(found.map((b) => [b.metric, b]));
  assert.ok(!byMetric.has('wall_time_ms') || byMetric.get('wall_time_ms').cell === null, 'a scenario row kept its harness name');
  for (const name of ['generation_ms', 'cold_open_ms', 'thread_ladder_ms', 'reads_per_s']) {
    const b = byMetric.get(name);
    assert.ok(b, 'no series ' + name);
    assert.notEqual(b.direction, null, name + ' has no direction');
  }
  assert.equal(byMetric.get('generation_ms').points[0].value, 120);
  assert.equal(byMetric.get('cold_open_ms').points[0].value, 3);
  assert.equal(byMetric.get('reads_per_s').direction, 'higher');
});

test('192: a row shaped as archive_json_rows writes it lands on the inventory series, and the legacy median lands on the same metric name', () => {
  const cell = { bench: 'generate', cell: 'block_heavy', strategy: 'direct', scale: '10000' };
  const found = benchmarksOf('libviprs.pvec-convert', 'libviprs-pvec-convert', [
    row('wall_secs', 1.5, cell, 'time', 's'),
    row('wall_secs_median', 1.4, { ...cell, strategy: 'legacy' }, 'time', 's'),
    row('peak_queue_depth', 7, cell, 'count', 'count'),
    row('ns_per_entity', 90, cell, 'time', 'ns/entity'),
    row('entities_per_s', 11000, cell, 'time', 'entities/s'),
  ]);
  const byMetric = new Map(found.map((b) => [b.metric, b]));
  assert.equal(byMetric.get('wall_secs').direction, 'lower');
  assert.equal(byMetric.get('wall_secs').unit, 's');
  assert.equal(byMetric.get('ns_per_entity').direction, 'lower');
  assert.equal(byMetric.get('entities_per_s').direction, 'higher');
  assert.equal(byMetric.get('peak_queue_depth').direction, null);
  assert.ok(!byMetric.has('wall_secs_median'), 'the legacy median kept its own series');
  assert.equal(found.filter((b) => b.metric === 'wall_secs').length, 2);
});

test('192: the inventory kinds and units match the writers where they agree', () => {
  const metrics = new Map(inventory.suites.find((s) => s.id === 'libviprs.pmtiles').metrics.map((m) => [m.name, m]));
  assert.equal(metrics.get('peak_rss_mb').unit, 'MiB');
  assert.equal(metrics.get('tracked_memory_mb').unit, 'MiB');
  const pvec = new Map(inventory.suites.find((s) => s.id === 'libviprs.pvec-convert').metrics.map((m) => [m.name, m]));
  assert.equal(pvec.get('allocated_bytes').kind, 'bytes');
});

test('192: an unmapped writer name keeps its own series with no direction, so the report can say so', () => {
  const found = benchmarksOf('libviprs.pmtiles', 'libviprs-pmtiles', [
    row('resource_cost', 0.5, { scenario: 'generate' }, 'time', 'mb*s/tile'),
  ]);
  const b = found.find((x) => x.metric === 'resource_cost');
  assert.ok(b);
  assert.equal(b.direction, null);
  assert.ok(Object.keys(mapOf('libviprs.pmtiles').unmapped).includes('resource_cost'));
});

test('192: the six stage peaks of a pvec-convert document are six series of peak_bytes_by_stage', () => {
  const stages = ['classify', 'flatten', 'open', 'report', 'view', 'write'];
  const found = benchmarksOf(
    'libviprs.pvec-convert',
    'libviprs-pvec-convert',
    stages.map((stage, i) => row('stages_' + stage + '_peak', 1000 + i, { key: 'bounded_memory/direct/x', cell: 'block_heavy' }, 'peak', 'bytes')),
  );
  const peaks = found.filter((b) => b.metric === 'peak_bytes_by_stage');
  assert.equal(peaks.length, 6);
  assert.deepEqual(peaks.map((b) => b.cell.stage).sort(), stages);
  assert.equal(new Set(peaks.map((b) => b.id)).size, 6);
  for (const b of peaks) {
    assert.equal(b.direction, 'lower');
    assert.equal(b.kind, 'peak');
  }
});
