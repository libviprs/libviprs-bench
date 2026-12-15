import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { HISTORY_DIR, digestOf, generateHistory, runIdOf } from './make-history.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, '..', '..', '..');
const generatorPath = join(here, 'make-history.mjs');
const binary = process.env.STORAGE_AGGREGATE;

const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'));
const suiteDirName = (suite) => suite.replace(/[^A-Za-z0-9]/g, '-');

function filesUnder(dir) {
  const found = new Map();
  const walk = (current) => {
    for (const entry of readdirSync(current, { withFileTypes: true })) {
      const path = join(current, entry.name);
      if (entry.isDirectory()) walk(path);
      else found.set(relative(dir, path), readFileSync(path, 'utf8'));
    }
  };
  walk(dir);
  return found;
}

function storedRuns() {
  const archive = join(HISTORY_DIR, 'archive');
  const runs = [];
  for (const { suite: dirName } of readJson(join(archive, 'index.json'))) {
    const dir = join(archive, dirName);
    for (const row of readJson(join(dir, 'index.json'))) {
      const path = join(dir, row.file);
      runs.push({ dirName, row, path, doc: readJson(path) });
    }
  }
  return runs;
}

const manifest = () => readJson(join(HISTORY_DIR, 'manifest.json'));
const inventory = () => readJson(join(repo, 'bench', 'suites.json'));

function documentOf(runId) {
  const stored = storedRuns().find((run) => run.row.runId === runId);
  if (stored) return stored.doc;
  const refused = join(HISTORY_DIR, 'refused', runId + '.json');
  return existsSync(refused) ? readJson(refused) : undefined;
}

const rulesOf = (suite) =>
  readJson(join(HISTORY_DIR, 'archive', suiteDirName(suite), 'rules.json'));

const metricOf = (suite, name) =>
  inventory()
    .suites.find((entry) => entry.id === suite)
    .metrics.find((metric) => metric.name === name);

const bare = (series) => series.split('/').pop();

const valueOf = (doc, metric) =>
  doc.rows.find((row) => row.metric === metric || row.metric.endsWith('/' + metric))?.value;

function thresholdOf(rules, metric) {
  if (!['time', 'peak'].includes(metric.kind)) return 0;
  return Math.max(rules.adopt.max_regression, rules.adopt.resolve * rules.spread[metric.name]);
}

const plantedCases = [
  'regression-over-line',
  'regression-inside-noise',
  'improvement-over-line',
  'primary-gain',
  'unarmed-metric',
  'count-changed-by-one',
  'higher-is-better-up',
  'cell-not-taken',
  'host-change',
  'fixture-digest-change',
  'refused-run',
  'aa-pair',
  'designated-baseline',
];

test('regenerating the history gives the committed bytes', () => {
  const regenerated = generateHistory();
  const committed = filesUnder(HISTORY_DIR);
  assert.deepEqual([...regenerated.keys()].sort(), [...committed.keys()].sort());
  for (const [path, text] of regenerated) {
    assert.equal(committed.get(path), text, path);
  }
});

test('the generator reads no clock and no Math.random', () => {
  const source = readFileSync(generatorPath, 'utf8');
  for (const forbidden of [
    /Math\.random/,
    /Date\.now/,
    /new Date/,
    /performance\.now/,
    /hrtime/,
    /process\.env/,
  ]) {
    assert.doesNotMatch(source, forbidden);
  }
});

test('the store holds 12 runs over 3 suites, each sealed and named by its own id', () => {
  const runs = storedRuns();
  assert.equal(runs.length, 12);
  const bySuite = Map.groupBy(runs, (run) => run.doc.suite);
  assert.equal(bySuite.size, 3);
  for (const [suite, suiteRuns] of bySuite) {
    assert.deepEqual(suiteRuns.map((run) => run.doc.role).sort(), [
      'aa-1',
      'aa-2',
      'baseline',
      'candidate',
    ], suite);
  }
  for (const { doc, row, path } of runs) {
    assert.equal(doc.family, 'bench-run', path);
    assert.equal(row.runId, runIdOf(doc), path);
    assert.equal(row.file, row.runId + '.json', path);
    const stated = doc.integrity;
    const { integrity, combinedAt, ...evidence } = doc;
    assert.deepEqual(
      stated,
      {
        cells: digestOf(null),
        runners: digestOf(null),
        measurements: digestOf(null),
        document: digestOf(evidence),
      },
      path,
    );
    assert.equal(row.documentDigest, stated.document, path);
    for (const sample of [doc.load.before, ...doc.load.during, doc.load.after]) {
      assert.ok(sample.loadAvg1m <= 2, path);
    }
    for (const bench of doc.rows) {
      assert.equal(bench.host, doc.provenance.hostName, path);
    }
  }
});

test('rules.json sits where suite_dir resolves it and its spreads come from the A/A pair', () => {
  const runs = storedRuns();
  for (const suite of new Set(runs.map((run) => run.doc.suite))) {
    const rules = rulesOf(suite);
    const pair = runs.filter((run) => run.doc.suite === suite);
    const first = pair.find((run) => run.doc.role === 'aa-1');
    const second = pair.find((run) => run.doc.role === 'aa-2');
    assert.equal(rules.schema, 'libviprs-bench.rules');
    assert.equal(rules.schemaVersion, 1);
    assert.equal(rules.suite, suite);
    assert.equal(rules.aaQuiet, true);
    assert.deepEqual(rules.aaRuns, [first.row.runId, second.row.runId]);
    for (const [metric, spread] of Object.entries(rules.spread)) {
      const a = valueOf(first.doc, metric);
      const b = valueOf(second.doc, metric);
      assert.ok(Math.abs(b - a) / a <= spread + 1e-9, suite + ' ' + metric);
    }
    for (const row of first.doc.rows) {
      const declared = metricOf(suite, bare(row.metric));
      assert.equal(row.kind, declared.kind, row.metric);
      assert.equal(row.unit, declared.unit, row.metric);
    }
  }
});

test('the manifest names every planted case with its benchmark id and run id', () => {
  const { cases } = manifest();
  assert.deepEqual(cases.map((entry) => entry.id).sort(), [...plantedCases].sort());
  for (const entry of cases) {
    assert.match(entry.benchmarkId, /^[a-z]+\.[a-z0-9-]+\/[A-Za-z0-9_.-]+$/, entry.id);
    assert.ok(documentOf(entry.runId), entry.id + ' run ' + entry.runId);
    if (entry.baseRunId) assert.ok(documentOf(entry.baseRunId), entry.id + ' base');
  }
});

test('each planted case is found in the store where the manifest says', () => {
  const { cases, baselines } = manifest();
  const byId = new Map(cases.map((entry) => [entry.id, entry]));
  const pair = (id) => {
    const entry = byId.get(id);
    const suite = entry.benchmarkId.split('/')[0];
    const metric = metricOf(suite, bare(entry.metric));
    const rules = rulesOf(suite);
    const before = valueOf(documentOf(entry.baseRunId), entry.metric);
    const after = valueOf(documentOf(entry.runId), entry.metric);
    return { entry, suite, metric, rules, before, after, change: (after - before) / before };
  };

  let found = pair('regression-over-line');
  assert.equal(found.metric.direction, 'lower');
  assert.ok(found.change > thresholdOf(found.rules, found.metric));

  found = pair('regression-inside-noise');
  assert.ok(found.change > found.rules.adopt.max_regression);
  assert.ok(found.change <= thresholdOf(found.rules, found.metric));

  found = pair('improvement-over-line');
  assert.ok(found.change < -thresholdOf(found.rules, found.metric));
  assert.ok(found.change >= -found.rules.adopt.primary_gain);

  found = pair('primary-gain');
  assert.ok(-found.change > found.rules.adopt.primary_gain);

  found = pair('unarmed-metric');
  assert.ok(['time', 'peak'].includes(found.metric.kind));
  assert.equal(found.rules.spread[bare(found.entry.metric)], undefined);
  assert.notEqual(found.before, found.after);

  found = pair('count-changed-by-one');
  assert.equal(found.metric.kind, 'count');
  assert.equal(found.metric.direction, 'exact');
  assert.equal(found.after - found.before, 1);

  found = pair('higher-is-better-up');
  assert.equal(found.metric.direction, 'higher');
  assert.ok(found.after > found.before);

  const missing = byId.get('cell-not-taken');
  assert.notEqual(valueOf(documentOf(missing.baseRunId), missing.metric), undefined);
  assert.equal(valueOf(documentOf(missing.runId), missing.metric), undefined);

  const moved = byId.get('host-change');
  const era = (doc) => doc.provenance.hostName + '/' + doc.provenance.arch;
  assert.notEqual(era(documentOf(moved.baseRunId)), era(documentOf(moved.runId)));

  const fixture = byId.get('fixture-digest-change');
  const digestOfFixture = (runId) =>
    documentOf(runId).fixtures.find((item) => item.id === fixture.benchmarkId)?.digest;
  assert.equal(fixture.expectedVerdict, 'not-comparable');
  assert.equal(fixture.metric.split('/')[0], fixture.benchmarkId.split('/')[1]);
  assert.ok(valueOf(documentOf(fixture.baseRunId), fixture.metric) !== undefined);
  for (const id of ['regression-over-line', 'regression-inside-noise', 'improvement-over-line']) {
    assert.notEqual(byId.get(id).metric.split('/')[0], fixture.metric.split('/')[0], id);
  }
  assert.ok(digestOfFixture(fixture.baseRunId));
  assert.ok(digestOfFixture(fixture.runId));
  assert.notEqual(digestOfFixture(fixture.baseRunId), digestOfFixture(fixture.runId));

  const refused = byId.get('refused-run');
  const refusedDoc = documentOf(refused.runId);
  assert.equal(runIdOf(refusedDoc), refused.runId);
  assert.ok(refusedDoc.rows.some((row) => row.kind === 'time' && row.host !== 'MERCURY'));
  assert.equal(refused.expectedRefusal, 'time-host');

  const aa = byId.get('aa-pair');
  const first = documentOf(aa.baseRunId);
  const second = documentOf(aa.runId);
  assert.deepEqual([first.role, second.role], ['aa-1', 'aa-2']);
  assert.equal(first.provenance.pvec.commit, second.provenance.pvec.commit);
  assert.deepEqual(rulesOf(aa.benchmarkId.split('/')[0]).aaRuns, [aa.baseRunId, aa.runId]);

  const baseline = byId.get('designated-baseline');
  assert.equal(documentOf(baseline.runId).role, 'baseline');
  assert.equal(baselines[baseline.benchmarkId.split('/')[0]], baseline.runId);
});

const withBinary = { skip: binary ? false : 'STORAGE_AGGREGATE is not set' };

function aggregate(args) {
  return spawnSync(binary, args, { cwd: repo, encoding: 'utf8' });
}

test('storage-aggregate --verify passes every run in the store', withBinary, () => {
  for (const { path } of storedRuns()) {
    const result = aggregate(['--verify', path]);
    assert.equal(result.status, 0, path + '\n' + result.stderr);
  }
});

test('storage-aggregate --check admits every stored run and refuses the refused one', withBinary, () => {
  for (const { path } of storedRuns()) {
    const result = aggregate(['--check', path]);
    assert.equal(result.status, 0, path + '\n' + result.stderr);
  }
  const refused = manifest().cases.find((entry) => entry.id === 'refused-run');
  const result = aggregate(['--check', join(HISTORY_DIR, 'refused', refused.runId + '.json')]);
  assert.equal(result.status, 1);
  assert.match(result.stderr, new RegExp('REFUSED\\[' + refused.expectedRefusal + '\\]'));
});

test('storage-aggregate --compare gives the verdict the manifest plants', withBinary, () => {
  const root = join(HISTORY_DIR, 'archive');
  for (const entry of manifest().cases.filter((item) => item.expectedVerdict)) {
    const suite = entry.benchmarkId.split('/')[0];
    const dir = join(root, suiteDirName(suite));
    const result = aggregate([
      '--compare',
      join(dir, entry.baseRunId + '.json'),
      join(dir, entry.runId + '.json'),
      '--root',
      root,
    ]);
    const line = result.stdout
      .split('\n')
      .find((text) => text.split('\t')[0] === entry.metric);
    assert.equal(line, entry.metric + '\t' + entry.expectedVerdict, entry.id);
  }
});

test('storage-aggregate --archive reproduces the run ids and the integrity block', withBinary, () => {
  const scratch = mkdtempSync(join(tmpdir(), 'history-archive-'));
  try {
    for (const { doc, row, dirName } of storedRuns()) {
      const { integrity, combinedAt, ...unsealed } = doc;
      const source = join(scratch, row.runId + '.source.json');
      writeFileSync(source, JSON.stringify(unsealed));
      const root = join(scratch, 'archive');
      const result = aggregate(['--archive', source, '--root', root]);
      assert.equal(result.status, 0, result.stderr);
      const written = readJson(join(root, dirName, row.runId + '.json'));
      assert.deepEqual(written.integrity, integrity, row.runId);
    }
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
});
