import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { canonicalJson, computeDigests } from '../publish/canonical-json.mjs';
import { buildData, verdict } from './build-data.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, '..', '..');
const historyDir = join(here, 'fixtures', 'history');
const archive = join(historyDir, 'archive');
const suitesFile = join(repo, 'bench', 'suites.json');
const manifest = JSON.parse(readFileSync(join(historyDir, 'manifest.json'), 'utf8'));
const goldenSha = 'sha256:30ee47f8132a9d6a022dafd3810978c870774d8c6f499da1b9bc1d09051da549';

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
  const benchmark = benchmarkOf(build(), c.suite, c.metric);
  const against = pointOf(benchmark, c.runId).vsBaselines[c.baseRunId];
  const before = pointOf(benchmark, c.baseRunId).value;
  const after = pointOf(benchmark, c.runId).value;
  const spread = rules.spread.viewport_p50_ms;
  assert.equal(against.timesNoise, Number((((after - before) / before) / spread).toFixed(6)) + 0);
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

const layoutMetric = 'architectural-1e5/pass_s_p95';
const layoutDir = 'pvec-layout';

function reseal(doc) {
  doc.integrity.document = computeDigests(doc).document;
  return doc.integrity.document;
}

function storeEdited(edit, dirName = layoutDir) {
  const { root, dir } = subStore(new Set(manifest.runs.map((r) => r.runId)));
  const indexPath = join(dir, dirName, 'index.json');
  const entries = readJson(indexPath);
  entries.sort((a, b) => a.startedAt.localeCompare(b.startedAt));
  entries.forEach((entry, position) => {
    const path = join(dir, dirName, entry.file);
    const doc = readJson(path);
    edit(doc, position, entries.length);
    entry.documentDigest = reseal(doc);
    writeFileSync(path, JSON.stringify(doc, null, 2));
  });
  writeFileSync(indexPath, JSON.stringify(entries, null, 2));
  return { root, dir };
}

function withStore(edit, check, dirName) {
  const { root, dir } = storeEdited(edit, dirName);
  try {
    check(build(dir));
  } finally {
    rmSync(root, { recursive: true });
  }
}

const layoutRuns = (data) => data.suites.find((s) => s.id === 'pvec.layout').runs;
const layoutBenchmarks = (data) => data.suites.find((s) => s.id === 'pvec.layout').benchmarks;

test('170 B1: two cells of one metric are two benchmarks, not one point per run', () => {
  withStore(
    (doc) => {
      const at = doc.rows.findIndex((row) => row.metric === layoutMetric);
      const row = doc.rows[at];
      doc.rows.splice(
        at,
        1,
        { ...row, cell: { arm: 'soa' } },
        { ...row, value: row.value * 2, cell: { arm: 'record' } },
      );
    },
    (data) => {
      const found = layoutBenchmarks(data).filter((b) => b.metric === layoutMetric);
      assert.equal(found.length, 2);
      assert.notEqual(found[0].id, found[1].id);
      assert.deepEqual(found.map((b) => b.cell.arm).sort(), ['record', 'soa']);
      const soa = found.find((b) => b.cell.arm === 'soa');
      const record = found.find((b) => b.cell.arm === 'record');
      for (const [i, point] of soa.points.entries()) {
        assert.equal(record.points[i].value, point.value * 2);
      }
    },
  );
});

test('170 B1: a row without a cell keeps the metric alone as its key and a null cell', () => {
  const found = layoutBenchmarks(build()).find((b) => b.metric === layoutMetric);
  assert.equal(found.id, 'pvec.layout/' + layoutMetric);
  assert.equal(found.cell, null);
});

test('170 B2: a sample flagged quiet with loadAvg1m 2.5 is not quiet, and 2.0 still is', () => {
  const set = (value) => (doc) => {
    doc.load.before.loadAvg1m = value;
  };
  withStore(set(2.5), (data) => {
    assert.ok(layoutRuns(data).every((run) => run.quiet === false));
    for (const b of layoutBenchmarks(data)) assert.ok(b.points.every((p) => p.quiet === false));
  });
  withStore(set(2.0), (data) => {
    assert.ok(layoutRuns(data).every((run) => run.quiet === true));
  });
});

test('170 B2: load null is not quiet and does not throw', () => {
  withStore(
    (doc) => {
      doc.load = null;
    },
    (data) => {
      assert.ok(layoutRuns(data).every((run) => run.quiet === false));
      const found = layoutBenchmarks(data).find((b) => b.metric === layoutMetric);
      assert.ok(found.points.every((p) => p.quiet === false));
      assert.equal(found.points.at(-1).vsPrevious.verdict, 'unarmed');
    },
  );
});

test('170 B2: an os-only or emulated-only change stays in one era', () => {
  const erasOf = (data) => layoutBenchmarks(data).find((b) => b.metric === layoutMetric).points.map((p) => p.era);
  const before = erasOf(build());
  withStore(
    (doc, position, count) => {
      if (position === count - 1) {
        doc.provenance.os = 'plan9';
        doc.provenance.emulated = true;
      }
    },
    (data) => {
      assert.deepEqual(erasOf(data), before);
      const last = layoutBenchmarks(data).find((b) => b.metric === layoutMetric).points.at(-1);
      assert.notEqual(last.vsPrevious.verdict, 'not-comparable');
    },
  );
});

test('170 B2: the era is host, arch, cpu, harness major, warmups, runs, statistic and the fixture digest', () => {
  const doc = readJson(join(archive, layoutDir, readJson(join(archive, layoutDir, 'index.json'))[0].file));
  const point = layoutBenchmarks(build()).find((b) => b.metric === layoutMetric).points[0];
  const fixture = doc.fixtures.find((f) => f.id === 'pvec.layout/architectural-1e5');
  assert.equal(
    point.era,
    [
      doc.provenance.hostName,
      doc.provenance.arch,
      doc.provenance.cpuModel,
      doc.harness.version.split('.')[0],
      JSON.stringify(doc.protocol.warmups),
      JSON.stringify(doc.protocol.runs),
      JSON.stringify(doc.protocol.statistic),
      fixture.digest,
    ].join('|'),
  );
});

test('170 B2: a row that names no fixture takes every fixture digest, sorted and joined', () => {
  withStore(
    (doc) => {
      const at = doc.rows.findIndex((row) => row.metric === layoutMetric);
      doc.rows[at] = { ...doc.rows[at], metric: 'bare_total', cell: { arm: 'x' } };
    },
    (data) => {
      const found = layoutBenchmarks(data).find((b) => b.metric === 'bare_total');
      const doc = readJson(join(archive, layoutDir, readJson(join(archive, layoutDir, 'index.json'))[0].file));
      const joined = doc.fixtures.map((f) => f.digest).sort().join(',');
      assert.ok(found.points[0].era.endsWith('|' + joined));
    },
  );
});

test('170 B3: legacy and disturbed come from the document onto the point and the run', () => {
  withStore(
    (doc, position) => {
      doc.legacy = position === 0;
      doc.disturbed = position === 0;
    },
    (data) => {
      const runs = layoutRuns(data);
      assert.equal(runs[0].legacy, true);
      assert.equal(runs[0].disturbed, true);
      assert.ok(runs.slice(1).every((run) => run.legacy === false && run.disturbed === false));
      const found = layoutBenchmarks(data).find((b) => b.metric === layoutMetric);
      assert.equal(found.points[0].legacy, true);
      assert.equal(found.points[0].disturbed, true);
      assert.equal(found.points[1].legacy, false);
      assert.equal(found.points[1].disturbed, false);
    },
  );
});

test('170 B4: a family that is not a bench-run document is skipped by its schema', () => {
  const { root, dir } = subStore(new Set(manifest.runs.map((r) => r.runId)));
  try {
    mkdirSync(join(dir, 'engines'));
    const body = { schemaVersion: 1, family: 'engines', cells: [], integrity: {} };
    writeFileSync(join(dir, 'engines', 'run.json'), JSON.stringify(body));
    writeFileSync(
      join(dir, 'engines', 'index.json'),
      JSON.stringify([{ runId: 'engines-run', documentDigest: 'sha256:0', startedAt: '2026-09-15T02:19:11.499Z', file: 'run.json' }]),
    );
    const index = readJson(join(dir, 'index.json'));
    writeFileSync(join(dir, 'index.json'), JSON.stringify([...index, { suite: 'engines' }]));
    assert.deepEqual(
      build(dir).suites.map((s) => s.id),
      build().suites.map((s) => s.id),
    );
  } finally {
    rmSync(root, { recursive: true });
  }
});

test('170 B4: a suite with no rules.json is read with no spread, so its timed metrics come out unarmed', () => {
  const { root, dir } = subStore(new Set(manifest.runs.map((r) => r.runId)));
  try {
    rmSync(join(dir, layoutDir, 'rules.json'));
    const data = build(dir);
    const found = layoutBenchmarks(data).find((b) => b.metric === layoutMetric);
    assert.equal(found.spread, null);
    const last = found.points.at(-1);
    assert.equal(last.vsPrevious.verdict, 'unarmed');
    const exact = layoutBenchmarks(data).find((b) => b.metric === 'architectural-1e5/ranges_total');
    assert.notEqual(exact.points.at(-1).vsPrevious.verdict, 'unarmed');
  } finally {
    rmSync(root, { recursive: true });
  }
});

test('170 D1: the verdict takes its kind from the inventory, not from the row', () => {
  const { root, dir } = storeEdited((doc) => {
    for (const row of doc.rows) if (row.metric === layoutMetric) row.kind = 'count';
  });
  try {
    rmSync(join(dir, layoutDir, 'rules.json'));
    const found = layoutBenchmarks(build(dir)).find((b) => b.metric === layoutMetric);
    assert.equal(found.kind, 'time');
    assert.equal(found.spread, null);
    assert.equal(found.points.at(-1).vsPrevious.verdict, 'unarmed');
  } finally {
    rmSync(root, { recursive: true });
  }
});

test('170 B4: a metric the inventory does not list stays as a benchmark, direction null, verdict unmapped', () => {
  withStore(
    (doc, position) => {
      doc.rows.push({
        metric: 'architectural-1e5/mystery_total',
        kind: 'count',
        value: 10 + position,
        unit: 'things',
        cell: null,
      });
    },
    (data) => {
      const found = layoutBenchmarks(data).find((b) => b.metric === 'architectural-1e5/mystery_total');
      assert.ok(found, 'the unlisted metric was dropped');
      assert.equal(found.direction, null);
      assert.equal(found.unit, 'things');
      assert.equal(found.points.at(-1).vsPrevious.verdict, 'unmapped');
      assert.equal(found.points.at(-1).vsPrevious.label, 'unmapped');
      const ranked = layoutRuns(data).flatMap((run) => run.rankings.previous.map((r) => r.metric));
      assert.ok(!ranked.includes('architectural-1e5/mystery_total'));
    },
  );
});

test('170 step: the reason a cell was not taken rides on its point', () => {
  withStore(
    (doc, position, count) => {
      if (position === count - 1) {
        doc.rows = doc.rows.filter((row) => row.metric !== layoutMetric);
        doc.notTaken = [{ metric: layoutMetric, cell: null, note: 'perf is not available in the container' }];
      }
    },
    (data) => {
      const found = layoutBenchmarks(data).find((b) => b.metric === layoutMetric);
      const last = found.points.at(-1);
      assert.equal(last.value, null);
      assert.equal(last.reason, 'perf is not available in the container');
      assert.equal(found.points[0].reason, null);
    },
  );
});

const scaledLastRun = (factor) => {
  let previous = null;
  return (doc, position, count) => {
    const row = doc.rows.find((r) => r.metric === layoutMetric);
    if (position === count - 2) previous = row.value;
    if (position === count - 1) row.value = previous * factor;
  };
};

const lastLayoutPoint = (data) =>
  layoutBenchmarks(data).find((b) => b.metric === layoutMetric).points.at(-1);

test('170: a change smaller than one part in a million still builds and writes', () => {
  withStore(scaledLastRun(1 - 7.605083237636036e-7), (data) => {
    assert.doesNotThrow(() => bytesOf(data));
    assert.equal(lastLayoutPoint(data).vsPrevious.deltaPct, -0.000001);
  });
});

test('170: a change that rounds away reads 0, not -0, and the verdict still comes from the raw values', () => {
  withStore(scaledLastRun(1 - 1e-9), (data) => {
    const benchmark = layoutBenchmarks(data).find((b) => b.metric === layoutMetric);
    const [before, after] = benchmark.points.slice(-2);
    const against = after.vsPrevious;
    assert.ok(Object.is(against.deltaPct, 0));
    assert.ok(Object.is(against.delta, 0));
    const rules = { ...readJson(join(archive, layoutDir, 'rules.json')), aaQuiet: true };
    const metric = { name: layoutMetric.split('/')[1], direction: benchmark.direction, kind: benchmark.kind };
    const raw = { quiet: true, era: 'same' };
    assert.equal(against.verdict, verdict(rules, metric, { ...before, ...raw }, { ...after, ...raw }));
  });
});

test('170: delta, deltaPct, timesNoise and gain carry at most 6 decimals', () => {
  const data = build();
  let seen = 0;
  const check = (against) => {
    if (!against) return;
    for (const key of ['delta', 'deltaPct', 'timesNoise', 'gain']) {
      const v = against[key];
      if (v === null) continue;
      seen += 1;
      assert.ok(Number(v.toFixed(6)) === v, key + ' ' + v);
    }
  };
  for (const suite of data.suites) {
    for (const benchmark of suite.benchmarks) {
      for (const point of benchmark.points) {
        check(point.vsPrevious);
        for (const against of Object.values(point.vsBaselines)) check(against);
      }
    }
  }
  assert.ok(seen > 0);
});

test('170: the real archive builds', () => {
  const data = buildData({ archive: join(repo, 'archive'), suites: suitesFile });
  assert.doesNotThrow(() => bytesOf(data));
});

test('171 refused: the store refused list rides on its suite, newest entry data and all', () => {
  const data = build();
  const suite = data.suites.find((s) => s.id === 'pvec.progressive');
  const refusedRun = manifest.cases.find((c) => c.id === 'refused-run');
  assert.deepEqual(suite.refused, [
    {
      id: refusedRun.runId,
      startedAt: '2026-12-12T08:30:00Z',
      hostName: 'HIGARA',
      class: 'time-host',
      reason: 'a timing row came from a host that is not MERCURY',
    },
  ]);
  for (const other of data.suites.filter((s) => s.id !== 'pvec.progressive')) assert.deepEqual(other.refused, []);
});

test('171 refused: a refused source in the real archive is listed by its path and commit date', () => {
  const data = build(join(repo, 'archive'));
  const suite = data.suites.find((s) => s.id === 'pvec.progressive');
  const entry = suite.refused.find((r) => r.id === 'docs/bench/progressive.csv');
  assert.ok(entry, 'the duplicate source is missing');
  assert.equal(entry.class, 'duplicate');
  assert.equal(entry.startedAt, '2026-10-28T10:42:48Z');
  assert.equal(entry.hostName, '');
  assert.match(entry.reason, /byte-identical/);
});

test('171 arm: a benchmark carries the arm of its cell, and null when the cell has none', () => {
  withStore(
    (doc) => {
      const at = doc.rows.findIndex((row) => row.metric === layoutMetric);
      const row = doc.rows[at];
      doc.rows.splice(at, 1, { ...row, cell: { arm: 'soa' } }, { ...row, value: row.value * 2, cell: { arm: 'record' } });
    },
    (data) => {
      const found = layoutBenchmarks(data).filter((b) => b.metric === layoutMetric);
      assert.deepEqual(found.map((b) => b.arm).sort(), ['record', 'soa']);
      const plain = layoutBenchmarks(data).find((b) => b.metric !== layoutMetric);
      assert.equal(plain.arm, null);
    },
  );
});
