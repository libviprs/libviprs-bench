import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { canonicalJson, computeDigests } from '../publish/canonical-json.mjs';

const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'));
const taken = (point) => (typeof point.value === 'number' && Number.isFinite(point.value) ? point.value : null);
const MAX_TIME_LOAD = 2.0;
const isRun = (doc) => doc.schema === 'bench-run';
const rulesWithoutFile = { spread: {}, adopt: { max_regression: 0, resolve: 0 }, aaQuiet: false };
const isTimed = (metric) => metric.kind === 'time' || metric.kind === 'peak';

export function verdict(rules, metric, base, head) {
  const before = taken(base);
  const after = taken(head);
  if (before === null || after === null) return 'not-taken';
  if (metric.direction === null) return 'unmapped';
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

function quietOf(load) {
  const samples = [];
  if (load !== null && typeof load === 'object') {
    if (load.before !== undefined) samples.push(load.before);
    if (Array.isArray(load.during)) samples.push(...load.during);
    if (load.after !== undefined) samples.push(load.after);
  }
  return (
    samples.length > 0 &&
    samples.every(
      (sample) =>
        sample !== null && typeof sample === 'object' && typeof sample.loadAvg1m === 'number' && sample.loadAvg1m <= MAX_TIME_LOAD,
    )
  );
}

function seriesKey(row) {
  if (row.cell === undefined || row.cell === null) return row.metric;
  let cell;
  try {
    cell = canonicalJson(row.cell);
  } catch {
    cell = JSON.stringify(row.cell);
  }
  return row.metric + ' ' + cell;
}

function project(spec, cell) {
  if (!spec || cell === null || cell[spec.when] === undefined) return cell;
  const kept = {};
  for (const field of spec.keep) if (cell[field] !== undefined) kept[field] = cell[field];
  for (const [field, rule] of Object.entries(spec.derive ?? {})) {
    const found = kept[field] === undefined && typeof cell[rule.from] === 'string' ? new RegExp(rule.pattern).exec(cell[rule.from]) : null;
    if (found) kept[field] = found[1];
  }
  for (const [field, values] of Object.entries(spec.absent ?? {})) if (values.includes(String(kept[field]))) delete kept[field];
  for (const field of spec.numeric ?? []) {
    if (typeof kept[field] === 'string' && kept[field].trim() !== '' && Number.isFinite(Number(kept[field]))) kept[field] = Number(kept[field]);
  }
  return kept;
}

function remap({ map: entries, project: spec }, row) {
  const slash = row.metric.lastIndexOf('/') + 1;
  const name = row.metric.slice(slash);
  const cell = row.cell !== null && typeof row.cell === 'object' && !Array.isArray(row.cell) ? row.cell : null;
  const joined = project(spec, cell);
  const entry = entries.find(
    (e) =>
      e.from === name &&
      Object.entries(e.when ?? {}).every(([field, allowed]) => cell !== null && allowed.includes(String(cell[field]))),
  );
  if (!entry) return joined === cell ? row : { ...row, cell: joined };
  return { ...row, metric: row.metric.slice(0, slash) + entry.to, cell: entry.cell ? { ...joined, ...entry.cell } : joined === null ? row.cell : joined };
}

function rowsByKey(doc, mapping) {
  const found = new Map();
  for (const source of Array.isArray(doc.rows) ? doc.rows : []) {
    if (typeof source.metric !== 'string') continue;
    const row = remap(mapping, source);
    const key = seriesKey(row);
    if (!found.has(key)) found.set(key, row);
  }
  return found;
}

function fixtureNameOf(row) {
  const cell = row.cell;
  const named = cell !== null && typeof cell === 'object' && !Array.isArray(cell) ? (cell.cell !== undefined ? cell.cell : cell.fixture) : undefined;
  if (typeof named === 'string') return named;
  return row.metric.includes('/') ? row.metric.split('/')[0] : null;
}

function eraOf(doc, row) {
  const p = doc.provenance;
  const text = (name) => (p !== null && typeof p === 'object' && typeof p[name] === 'string' ? p[name] : 'unknown');
  const protocol = (name) =>
    doc.protocol !== null && typeof doc.protocol === 'object' && doc.protocol[name] !== undefined
      ? JSON.stringify(doc.protocol[name])
      : 'unknown';
  const harnessMajor =
    doc.harness !== null && typeof doc.harness === 'object' && typeof doc.harness.version === 'string'
      ? doc.harness.version.split('.')[0]
      : 'unknown';
  const suite = typeof doc.suite === 'string' ? doc.suite : '';
  const fixtures = Array.isArray(doc.fixtures) ? doc.fixtures : [];
  const digestOf = (fixture) => (typeof fixture.digest === 'string' ? fixture.digest : 'unknown');
  const wanted = row ? fixtureNameOf(row) : undefined;
  const chosen = fixtures.find((fixture) => {
    const id = typeof fixture.id === 'string' ? fixture.id : '';
    const local = id.startsWith(suite + '/') ? id.slice(suite.length + 1) : id;
    return wanted !== undefined && wanted !== null && local === wanted;
  });
  const fixtureDigest = chosen ? digestOf(chosen) : fixtures.map(digestOf).sort().join(',');
  return [
    text('hostName'),
    text('arch'),
    text('cpuModel'),
    harnessMajor,
    protocol('warmups'),
    protocol('runs'),
    protocol('statistic'),
    fixtureDigest,
  ].join('|');
}

function loadSuite(archive, suiteDirName, inventory) {
  const dir = join(archive, suiteDirName);
  const entries = readJson(join(dir, 'index.json'));
  const runs = [];
  for (const entry of entries) {
    const doc = readJson(join(dir, entry.file));
    if (!isRun(doc)) continue;
    const sealed = computeDigests(doc).document;
    if (sealed !== entry.documentDigest || sealed !== doc.integrity.document) {
      throw new Error(entry.runId + ': the document digest does not match the archive index');
    }
    runs.push({ entry, doc });
  }
  if (runs.length === 0) return null;
  runs.sort((a, b) =>
    a.entry.startedAt === b.entry.startedAt
      ? a.entry.runId.localeCompare(b.entry.runId)
      : a.entry.startedAt.localeCompare(b.entry.startedAt),
  );
  const rulesPath = join(dir, 'rules.json');
  const rules = existsSync(rulesPath) ? readJson(rulesPath) : { ...rulesWithoutFile, suite: runs[0].doc.suite };
  const suite = inventory.suites.find((s) => s.id === rules.suite);
  if (!suite) throw new Error(rules.suite + ' is not in the suite inventory');
  const refusedPath = join(dir, 'refused.json');
  const refused = (existsSync(refusedPath) ? readJson(refusedPath).refused : [])
    .map((item) => {
      const source = item.source ?? {};
      return {
        id: item.runId ?? source.path + (source.line === undefined ? '' : ':' + source.line),
        startedAt: item.startedAt ?? source.committedAt ?? '',
        hostName: item.hostName ?? '',
        class: item.class,
        reason: item.reason,
      };
    })
    .sort((a, b) => (a.id === b.id ? 0 : a.id < b.id ? -1 : 1));
  return { rules, runs, suite, refused };
}

function compare(rules, metric, spread, base, head, baseRunId) {
  const v = verdict(rules, metric, base, head);
  const comparable = v !== 'not-taken' && v !== 'not-comparable';
  const before = taken(base);
  const after = taken(head);
  const round = (x) => (x === null ? null : Number(x.toFixed(6)) + 0);
  const rawDelta = comparable ? after - before : null;
  const rawPct = comparable && before !== 0 ? rawDelta / before : null;
  const delta = round(rawDelta);
  const deltaPct = round(rawPct);
  const timed = isTimed(metric);
  let gain = null;
  if (comparable && metric.direction !== null) {
    const size = deltaPct ?? delta;
    gain = metric.direction === 'higher' ? size : metric.direction === 'lower' ? -size : -Math.abs(size);
  }
  return {
    against: baseRunId,
    delta,
    deltaPct,
    timesNoise: timed && spread !== undefined && rawPct !== null ? round(rawPct / spread) : null,
    threshold: timed && spread !== undefined ? Math.max(rules.adopt.max_regression, rules.adopt.resolve * spread) : timed ? null : 0,
    gain: round(gain),
    verdict: v,
    label: v === 'regressed' && metric.direction === 'exact' ? 'changed' : v,
  };
}

const byGain = (a, b) => (b.gain === a.gain ? a.benchmarkId.localeCompare(b.benchmarkId) : b.gain - a.gain);

function buildSuite({ rules, runs, suite, refused }, mapping) {
  const known = new Map(suite.metrics.map((m) => [m.name, m]));
  const baselineIds = runs.filter((r) => r.entry.role === 'baseline').map((r) => r.entry.runId);
  const rowsOf = runs.map(({ doc }) => rowsByKey(doc, mapping));
  const notTakenOf = runs.map(({ doc }) => {
    const found = new Map();
    for (const item of Array.isArray(doc.notTaken) ? doc.notTaken : []) {
      if (item !== null && typeof item === 'object' && typeof item.metric === 'string' && typeof item.note === 'string') {
        found.set(seriesKey(remap(mapping, item)), item.note);
      }
    }
    return found;
  });
  const firstRows = new Map();
  for (const rows of rowsOf) for (const [key, row] of rows) if (!firstRows.has(key)) firstRows.set(key, row);
  const benchmarks = [...firstRows.keys()].sort().map((key) => {
    const first = firstRows.get(key);
    const name = first.metric.slice(first.metric.lastIndexOf('/') + 1);
    const inventoryMetric = known.get(name);
    const fixtureName = fixtureNameOf(first);
    const metric = { name, direction: inventoryMetric ? inventoryMetric.direction : null, kind: inventoryMetric ? inventoryMetric.kind : first.kind };
    const spread = rules.spread[name];
    const points = runs.map(({ entry, doc }, index) => {
      const row = rowsOf[index].get(key);
      return {
        runId: entry.runId,
        role: entry.role,
        value: row ? row.value : null,
        quiet: quietOf(doc.load),
        era: eraOf(doc, row),
        legacy: doc.legacy === true,
        disturbed: doc.disturbed === true,
        reason: notTakenOf[index].get(key) ?? null,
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
      id: suite.id + '/' + key,
      metric: first.metric,
      cell: first.cell === undefined ? null : first.cell,
      arm: first.cell !== null && typeof first.cell === 'object' && typeof first.cell.arm === 'string' ? first.cell.arm : null,
      fixture: fixtureName ? suite.id + '/' + fixtureName : null,
      unit: inventoryMetric ? inventoryMetric.unit : first.unit ?? null,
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
      legacy: doc.legacy === true,
      disturbed: doc.disturbed === true,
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
  return { id: suite.id, baselines: baselineIds, runs: runRecords, benchmarks, refused };
}

export function buildData({ archive, suites, metricMap }) {
  const inventory = typeof suites === 'string' ? readJson(suites) : suites;
  const mapPath = typeof suites === 'string' ? join(dirname(resolve(suites)), 'metric-map.json') : null;
  const table = metricMap ?? (mapPath !== null && existsSync(mapPath) ? readJson(mapPath) : { suites: {} });
  const dirs = readJson(join(archive, 'index.json'))
    .map((entry) => entry.suite)
    .sort();
  return {
    schema: 'libviprs-bench.report-data',
    schemaVersion: 1,
    suites: dirs
      .map((dir) => loadSuite(archive, dir, inventory))
      .filter((loaded) => loaded !== null)
      .map((loaded) => buildSuite(loaded, { map: [], ...table.suites[loaded.suite.id] })),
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
