import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { canonicalJson, computeDigests } from '../publish/canonical-json.mjs';

const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'));
const taken = (point) => (typeof point.value === 'number' && Number.isFinite(point.value) ? point.value : null);
const isTimed = (metric) => metric.kind === 'time' || metric.kind === 'peak';

export function verdict(rules, metric, base, head) {
  const before = taken(base);
  const after = taken(head);
  if (before === null || after === null) return 'not-taken';
  if (base.era !== head.era) return 'not-comparable';
  const timed = isTimed(metric);
  let threshold = 0;
  if (timed) {
    const spread = rules.spread[metric.name];
    if (spread === undefined) return 'unarmed';
    if (!(base.quiet && head.quiet && rules.aaQuiet)) return 'unarmed';
    threshold = Math.max(rules.adopt.max_regression, rules.adopt.resolve * spread);
  }
  if (before === after) return 'within-noise';
  if (metric.direction === 'exact') return 'regressed';
  if (timed && before <= 0) return 'not-comparable';
  const change = timed ? (after - before) / before : after - before;
  const worse = metric.direction === 'lower' ? change : -change;
  if (worse > threshold) return 'regressed';
  if (worse < -threshold) return 'improved';
  return 'within-noise';
}

const quietOf = (load) =>
  [load.before, ...load.during, load.after].every((sample) => sample.quiet === true);

function eraOf(doc, fixtureId) {
  const p = doc.provenance;
  const fixture = doc.fixtures.find((f) => f.id === fixtureId);
  return JSON.stringify([
    p.hostName,
    p.os,
    p.arch,
    p.cpuModel,
    p.emulated,
    String(doc.harness.version).split('.')[0],
    doc.protocol,
    fixture ? fixture.digest : null,
  ]);
}

function loadSuite(archive, suiteDirName, inventory) {
  const dir = join(archive, suiteDirName);
  const rules = readJson(join(dir, 'rules.json'));
  const entries = readJson(join(dir, 'index.json'));
  const runs = entries.map((entry) => {
    const doc = readJson(join(dir, entry.file));
    const sealed = computeDigests(doc).document;
    if (sealed !== entry.documentDigest || sealed !== doc.integrity.document) {
      throw new Error(entry.runId + ': the document digest does not match the archive index');
    }
    return { entry, doc };
  });
  runs.sort((a, b) =>
    a.entry.startedAt === b.entry.startedAt
      ? a.entry.runId.localeCompare(b.entry.runId)
      : a.entry.startedAt.localeCompare(b.entry.startedAt),
  );
  const suite = inventory.suites.find((s) => s.id === rules.suite);
  if (!suite) throw new Error(rules.suite + ' is not in the suite inventory');
  return { rules, runs, suite };
}

function compare(rules, metric, spread, base, head, baseRunId) {
  const v = verdict(rules, metric, base, head);
  const comparable = v !== 'not-taken' && v !== 'not-comparable';
  const before = taken(base);
  const after = taken(head);
  const delta = comparable ? after - before : null;
  const deltaPct = comparable && before !== 0 ? delta / before : null;
  const timed = isTimed(metric);
  let gain = null;
  if (comparable) {
    const size = deltaPct ?? delta;
    gain = metric.direction === 'higher' ? size : metric.direction === 'lower' ? -size : -Math.abs(size);
  }
  return {
    against: baseRunId,
    delta,
    deltaPct,
    timesNoise: timed && spread !== undefined && deltaPct !== null ? deltaPct / spread : null,
    threshold: timed && spread !== undefined ? Math.max(rules.adopt.max_regression, rules.adopt.resolve * spread) : timed ? null : 0,
    gain,
    verdict: v,
    label: v === 'regressed' && metric.direction === 'exact' ? 'changed' : v,
  };
}

const byGain = (a, b) => (b.gain === a.gain ? a.benchmarkId.localeCompare(b.benchmarkId) : b.gain - a.gain);

function buildSuite({ rules, runs, suite }) {
  const known = new Map(suite.metrics.map((m) => [m.name, m]));
  const baselineIds = runs.filter((r) => r.entry.role === 'baseline').map((r) => r.entry.runId);
  const ids = new Set();
  for (const { doc } of runs) for (const row of doc.rows) ids.add(row.metric);
  const rowsOf = runs.map(({ doc }) => new Map(doc.rows.map((row) => [row.metric, row])));
  const benchmarks = [...ids].sort().map((metricId) => {
    const [fixture, name] = metricId.includes('/') ? metricId.split('/') : [null, metricId];
    const inventoryMetric = known.get(name);
    if (!inventoryMetric) throw new Error(suite.id + ' has no metric ' + name + ' in the inventory');
    const first = rowsOf.map((rows) => rows.get(metricId)).find((row) => row);
    const metric = { name, direction: inventoryMetric.direction, kind: first.kind };
    const spread = rules.spread[name];
    const points = runs.map(({ entry, doc }, index) => {
      const row = rowsOf[index].get(metricId);
      return {
        runId: entry.runId,
        role: entry.role,
        value: row ? row.value : null,
        quiet: quietOf(doc.load),
        era: eraOf(doc, fixture ? suite.id + '/' + fixture : null),
      };
    });
    const withComparisons = points.map((point, index) => {
      const earlier = points.slice(0, index).filter((p) => taken(p) !== null);
      const sameEra = earlier.filter((p) => p.era === point.era);
      const previous = (sameEra.length > 0 ? sameEra : earlier).at(-1);
      const vsBaselines = {};
      for (const baselineId of baselineIds) {
        const baseline = points.find((p) => p.runId === baselineId);
        if (points.indexOf(baseline) < index) {
          vsBaselines[baselineId] = compare(rules, metric, spread, baseline, point, baselineId);
        }
      }
      return {
        ...point,
        vsPrevious: previous ? compare(rules, metric, spread, previous, point, previous.runId) : null,
        vsBaselines,
      };
    });
    return {
      id: suite.id + '/' + metricId,
      metric: metricId,
      fixture: fixture ? suite.id + '/' + fixture : null,
      unit: inventoryMetric.unit,
      direction: metric.direction,
      kind: metric.kind,
      spread: spread ?? null,
      points: withComparisons,
    };
  });
  const runRecords = runs.map(({ entry, doc }, index) => {
    const p = doc.provenance;
    const seenBefore = new Set();
    for (let i = 0; i < index; i++) for (const id of rowsOf[i].keys()) seenBefore.add(id);
    const rank = (pick) =>
      benchmarks
        .map((b) => ({ b, c: pick(b.points[index]) }))
        .filter(({ c }) => c && (c.verdict === 'improved' || c.verdict === 'regressed'))
        .map(({ b, c }) => ({
          benchmarkId: b.id,
          metric: b.metric,
          gain: c.gain,
          verdict: c.verdict,
          label: c.label,
        }))
        .sort(byGain);
    const baselines = {};
    for (const baselineId of baselineIds) {
      if (benchmarks[0] && benchmarks[0].points[index].vsBaselines[baselineId]) {
        baselines[baselineId] = rank((point) => point.vsBaselines[baselineId]);
      }
    }
    return {
      runId: entry.runId,
      role: entry.role,
      startedAt: entry.startedAt,
      quiet: quietOf(doc.load),
      provenance: {
        hostName: p.hostName,
        os: p.os,
        arch: p.arch,
        cpuModel: p.cpuModel,
        ncpu: p.ncpu,
        commit: p.commit,
        dirty: p.dirty,
        library: p.library,
        toolchain: p.node,
        harness: doc.harness,
        fixtures: doc.fixtures,
        protocol: doc.protocol,
        load: doc.load,
      },
      notTaken: [...seenBefore].filter((id) => !rowsOf[index].has(id)).sort().map((id) => suite.id + '/' + id),
      rankings: { previous: rank((point) => point.vsPrevious), baselines },
    };
  });
  return { id: suite.id, baselines: baselineIds, runs: runRecords, benchmarks };
}

export function buildData({ archive, suites }) {
  const inventory = typeof suites === 'string' ? readJson(suites) : suites;
  const dirs = readJson(join(archive, 'index.json'))
    .map((entry) => entry.suite)
    .sort();
  return {
    schema: 'libviprs-bench.report-data',
    schemaVersion: 1,
    suites: dirs.map((dir) => buildSuite(loadSuite(archive, dir, inventory))),
  };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const argv = process.argv.slice(2);
  const flag = (name, fallback) => {
    const i = argv.indexOf('--' + name);
    return i === -1 ? fallback : argv[i + 1];
  };
  const out = flag('out', 'report/data.json');
  try {
    const data = buildData({ archive: flag('archive', 'archive'), suites: flag('suites', 'bench/suites.json') });
    mkdirSync(dirname(resolve(out)), { recursive: true });
    writeFileSync(out, canonicalJson(data));
  } catch (error) {
    console.error('refused: ' + error.message);
    process.exit(1);
  }
}
