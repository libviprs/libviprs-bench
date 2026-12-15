import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { canonicalJson } from '../publish/canonical-json.mjs';
import { buildData, verdict } from './build-data.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, '..', '..');
const historyDir = join(here, 'fixtures', 'history');
const archive = join(historyDir, 'archive');
const suitesFile = join(repo, 'bench', 'suites.json');
const manifest = JSON.parse(readFileSync(join(historyDir, 'manifest.json'), 'utf8'));
const goldenSha = 'sha256:83dc4003436c5643df2cd5349f2a2605df75558c7e9301bb840576564e99559f';

const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'));
const suiteDir = (suite) => suite.replace(/[^A-Za-z0-9]/g, '-');
const shaOf = (text) => 'sha256:' + createHash('sha256').update(text, 'utf8').digest('hex');
const build = (dir = archive) => buildData({ archive: dir, suites: suitesFile });
const bytesOf = (data) => canonicalJson(data);

function benchmarkOf(data, suite, metric) {
  const found = data.suites
    .find((s) => s.id === suite)
    ?.benchmarks.find((b) => b.metric === metric);
  assert.ok(found, 'no benchmark ' + suite + '/' + metric);
  return found;
}

function pointOf(benchmark, runId) {
  const found = benchmark.points.find((p) => p.runId === runId);
  assert.ok(found, 'no point for ' + runId + ' in ' + benchmark.id);
  return found;
}

function subStore(keep) {
  const root = mkdtempSync(join(tmpdir(), 'g22-store-'));
  const dir = join(root, 'archive');
  cpSync(archive, dir, { recursive: true });
  const suites = readJson(join(dir, 'index.json'));
  const left = [];
  for (const { suite } of suites) {
    const indexPath = join(dir, suite, 'index.json');
    const entries = readJson(indexPath);
    const kept = entries.filter((e) => keep.has(e.runId));
    for (const e of entries) {
      if (!keep.has(e.runId)) rmSync(join(dir, suite, e.file));
    }
    writeFileSync(indexPath, JSON.stringify(kept, null, 2));
    if (kept.length > 0) left.push({ suite });
  }
  writeFileSync(join(dir, 'index.json'), JSON.stringify(left, null, 2));
  return { root, dir };
}

const verdictCases = readJson(join(repo, 'tests', 'fixtures', 'g13_verdict_cases.json')).cases;

for (const c of verdictCases) {
  test('shared verdict case: ' + c.name, () => {
    assert.equal(verdict(c.rules, c.metric, c.base, c.head), c.expect);
  });
}

const planted = manifest.cases.filter((c) => c.metric && c.baseRunId && c.expectedVerdict);

for (const c of planted) {
  test('planted case ' + c.id + ' reads ' + c.expectedVerdict, () => {
    const data = build();
    const point = pointOf(benchmarkOf(data, c.suite, c.metric), c.runId);
    const against = point.vsBaselines[c.baseRunId];
    assert.ok(against, 'no comparison against ' + c.baseRunId);
    assert.equal(against.verdict, c.expectedVerdict);
  });
}

test('a regressed row on a lower-is-better time says regressed in the chip', () => {
  const c = manifest.cases.find((x) => x.id === 'regression-over-line');
  const point = pointOf(benchmarkOf(build(), c.suite, c.metric), c.runId);
  const against = point.vsBaselines[c.baseRunId];
  assert.equal(against.verdict, 'regressed');
  assert.equal(against.label, 'regressed');
});

test('an exact-direction metric that moved keeps the verdict regressed and is labelled changed', () => {
  const c = manifest.cases.find((x) => x.id === 'count-changed-by-one');
  const benchmark = benchmarkOf(build(), c.suite, c.metric);
  assert.equal(benchmark.direction, 'exact');
  const against = pointOf(benchmark, c.runId).vsBaselines[c.baseRunId];
  assert.equal(against.verdict, 'regressed');
  assert.equal(against.label, 'changed');
});

test('times the noise is the delta over the spread, and only for a metric with a spread', () => {
  const c = manifest.cases.find((x) => x.id === 'regression-over-line');
  const rules = readJson(join(archive, suiteDir(c.suite), 'rules.json'));
  const against = pointOf(benchmarkOf(build(), c.suite, c.metric), c.runId).vsBaselines[c.baseRunId];
  const spread = rules.spread.viewport_p50_ms;
  assert.ok(Math.abs(against.timesNoise - against.deltaPct / spread) < 1e-9);
  const unarmed = manifest.cases.find((x) => x.id === 'unarmed-metric');
  const none = pointOf(benchmarkOf(build(), unarmed.suite, unarmed.metric), unarmed.runId).vsBaselines[
    unarmed.baseRunId
  ];
  assert.equal(none.timesNoise, null);
});

test('the previous run is the latest earlier run in the same era, and a host change is not comparable', () => {
  const c = manifest.cases.find((x) => x.id === 'host-change');
  const point = pointOf(benchmarkOf(build(), c.suite, c.metric), c.runId);
  assert.equal(point.vsPrevious.verdict, 'not-comparable');
  assert.equal(point.vsPrevious.delta, null);
  const layout = benchmarkOf(build(), 'pvec.layout', 'architectural-1e5/pass_s_p95');
  const candidate = manifest.runs.find((r) => r.suite === 'pvec.layout' && r.role === 'candidate');
  const baseline = manifest.runs.find((r) => r.suite === 'pvec.layout' && r.role === 'baseline');
  assert.equal(pointOf(layout, candidate.runId).vsPrevious.against, baseline.runId);
});

test('rankings run best gain first and worst loss last, and leave out what is not comparable', () => {
  const data = build();
  const candidate = manifest.runs.find((r) => r.suite === 'pvec.layout' && r.role === 'candidate');
  const baselineId = manifest.baselines['pvec.layout'];
  const run = data.suites.find((s) => s.id === 'pvec.layout').runs.find((r) => r.runId === candidate.runId);
  const ranked = run.rankings.baselines[baselineId].map((r) => r.metric);
  assert.ok(ranked.indexOf('architectural-1e5/pass_s_p95') < ranked.indexOf('architectural-1e5/entities_per_s'));
  assert.equal(ranked.at(-1), 'architectural-1e5/ranges_total');
  assert.ok(!ranked.includes('architectural-1e5/pass_s_p99'));
  const progressive = data.suites.find((s) => s.id === 'pvec.progressive');
  const moved = manifest.runs.find((r) => r.suite === 'pvec.progressive' && r.role === 'candidate');
  const ladder = progressive.runs.find((r) => r.runId === moved.runId).rankings.baselines[
    manifest.baselines['pvec.progressive']
  ];
  assert.ok(!ladder.some((r) => r.metric === 'tier-ladder/tier0_s'));
});

test('a benchmark missing from the latest run is listed as not taken and keeps its row', () => {
  const c = manifest.cases.find((x) => x.id === 'cell-not-taken');
  const data = build();
  const benchmark = benchmarkOf(data, c.suite, c.metric);
  assert.equal(pointOf(benchmark, c.runId).value, null);
  const run = data.suites.find((s) => s.id === c.suite).runs.find((r) => r.runId === c.runId);
  assert.ok(run.notTaken.includes(benchmark.id));
});

test('a benchmark with one run has a series and no delta', () => {
  const only = manifest.baselines['pvec.layout'];
  const { root, dir } = subStore(new Set([only]));
  try {
    const data = build(dir);
    assert.equal(data.suites.length, 1);
    const benchmark = benchmarkOf(data, 'pvec.layout', 'architectural-1e5/pass_s_p95');
    assert.equal(benchmark.points.length, 1);
    assert.equal(benchmark.points[0].vsPrevious, null);
    assert.deepEqual(benchmark.points[0].vsBaselines, {});
  } finally {
    rmSync(root, { recursive: true });
  }
});

test('archiving one more run changes only what that run touches', () => {
  const candidate = manifest.runs.find((r) => r.suite === 'pvec.layout' && r.role === 'candidate');
  const keep = new Set(manifest.runs.map((r) => r.runId).filter((id) => id !== candidate.runId));
  const { root, dir } = subStore(keep);
  try {
    const before = build(dir);
    const after = build();
    for (const suite of after.suites) {
      const earlier = before.suites.find((s) => s.id === suite.id);
      const touched = suite.id === 'pvec.layout';
      const runsAfter = suite.runs.filter((r) => r.runId !== candidate.runId);
      assert.deepEqual(runsAfter, earlier.runs);
      for (const b of suite.benchmarks) {
        const was = earlier.benchmarks.find((x) => x.id === b.id);
        const points = touched ? b.points.filter((p) => p.runId !== candidate.runId) : b.points;
        assert.deepEqual(points, was.points);
      }
    }
  } finally {
    rmSync(root, { recursive: true });
  }
});

test('two builds give the same bytes', () => {
  assert.equal(bytesOf(build()), bytesOf(build()));
});

test('the command line writes the same bytes twice', () => {
  const root = mkdtempSync(join(tmpdir(), 'g22-out-'));
  try {
    const script = join(here, 'build-data.mjs');
    const run = (out) =>
      spawnSync('node', [script, '--archive', archive, '--suites', suitesFile, '--out', out], { encoding: 'utf8' });
    const first = run(join(root, 'a.json'));
    const second = run(join(root, 'b.json'));
    assert.equal(first.status, 0, first.stderr);
    assert.equal(second.status, 0, second.stderr);
    assert.equal(readFileSync(join(root, 'a.json'), 'utf8'), readFileSync(join(root, 'b.json'), 'utf8'));
  } finally {
    rmSync(root, { recursive: true });
  }
});

test('the synthetic history builds to the golden bytes', () => {
  assert.equal(shaOf(bytesOf(build())), goldenSha);
});

test('a document edited after it was archived is refused with its run id', () => {
  const { root, dir } = subStore(new Set(manifest.runs.map((r) => r.runId)));
  try {
    const entry = readJson(join(dir, 'pvec-step', 'index.json'))[0];
    const path = join(dir, 'pvec-step', entry.file);
    const doc = readJson(path);
    doc.rows[0].value += 1;
    writeFileSync(path, JSON.stringify(doc, null, 2));
    assert.throws(() => build(dir), (e) => e.message.includes(entry.runId));
  } finally {
    rmSync(root, { recursive: true });
  }
});
