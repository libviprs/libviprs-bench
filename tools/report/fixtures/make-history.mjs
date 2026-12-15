import { createHash } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const SEED = 20261201;
const here = dirname(fileURLToPath(import.meta.url));
export const HISTORY_DIR = join(here, 'history');

const HARD = ['conformance', 'hostile', 'limits', 'fidelity', 'identity'];

const SUITES = [
  {
    id: 'pvec.layout',
    day: 1,
    hour: 6,
    fixtures: ['pvec.layout/architectural-1e5', 'pvec.layout/mep-1e5'],
    metrics: [
      { name: 'entities_per_s', unit: 'entities/s', direction: 'higher', kind: 'time', base: 2500000, spread: 0.012 },
      { name: 'pass_s_p95', unit: 's', direction: 'lower', kind: 'time', base: 0.0821, spread: 0.015 },
      { name: 'pass_s_p99', unit: 's', direction: 'lower', kind: 'time', base: 0.0864 },
      { name: 'bytes_total', unit: 'bytes', direction: 'exact', kind: 'bytes', base: 18432010 },
      { name: 'ranges_total', unit: 'ranges', direction: 'exact', kind: 'count', base: 1200 },
      { name: 'index_bytes', unit: 'bytes', direction: 'exact', kind: 'bytes', base: 409600 },
    ],
    candidate: {
      factors: { entities_per_s: 1.1, pass_s_p95: 0.8, pass_s_p99: 0.9 },
      increments: { ranges_total: 1 },
    },
  },
  {
    id: 'pvec.step',
    day: 2,
    hour: 7,
    fixtures: ['pvec.step/cold-open', 'pvec.step/viewport-pan'],
    metrics: [
      { name: 'viewport_p50_ms', unit: 'ms', direction: 'lower', kind: 'time', base: 4.2, spread: 0.018 },
      { name: 'viewport_p95_ms', unit: 'ms', direction: 'lower', kind: 'time', base: 9.6, spread: 0.03 },
      { name: 'cold_open_ms', unit: 'ms', direction: 'lower', kind: 'time', base: 118.5, spread: 0.02 },
      { name: 'wasm_gz_bytes', unit: 'bytes', direction: 'lower', kind: 'bytes', base: 412345, fixture: 'pvec.step/viewport-pan' },
    ],
    candidate: {
      factors: { viewport_p50_ms: 1.12, viewport_p95_ms: 1.07, cold_open_ms: 0.9 },
      changedFixture: 'pvec.step/viewport-pan',
    },
  },
  {
    id: 'pvec.progressive',
    day: 3,
    hour: 8,
    fixtures: ['pvec.progressive/tier-ladder', 'pvec.progressive/refine-curve'],
    metrics: [
      { name: 'tier0_s', unit: 's', direction: 'lower', kind: 'time', base: 0.0412, spread: 0.02 },
      { name: 'refine_first_s', unit: 's', direction: 'lower', kind: 'time', base: 0.118, spread: 0.02 },
      { name: 'refine_full_s', unit: 's', direction: 'lower', kind: 'time', base: 0.742, spread: 0.025 },
      { name: 'bytes_per_tier', unit: 'bytes', direction: 'exact', kind: 'bytes', base: 262144 },
      { name: 'ranges_per_tier', unit: 'ranges', direction: 'exact', kind: 'count', base: 48 },
    ],
    candidate: {
      factors: {},
      omitted: ['refine_full_s'],
      movedHost: { arch: 'x86_64', cpuModel: 'AMD EPYC 7B13' },
    },
  },
];

const ROLE_SCHEDULE = [
  { role: 'aa-1', dayOffset: 0, minute: 0 },
  { role: 'aa-2', dayOffset: 0, minute: 20 },
  { role: 'baseline', dayOffset: 2, minute: 0 },
  { role: 'candidate', dayOffset: 8, minute: 0 },
];

function seededRandom(seed) {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const seriesOf = (suite, metric) =>
  (metric.fixture ?? suite.fixtures[0]).slice(suite.id.length + 1) + '/' + metric.name;

const significant = (value) => Number(value.toPrecision(6));
const two = (n) => String(n).padStart(2, '0');
const isoAt = (day, hour, minute) => '2026-12-' + two(day) + 'T' + two(hour) + ':' + two(minute) + ':00Z';
const sha256 = (text) => createHash('sha256').update(text).digest('hex');
const hex = (random, length) => Array.from({ length }, () => Math.floor(random() * 16).toString(16)).join('');

export function canonicalJson(value) {
  if (Array.isArray(value)) return '[' + value.map(canonicalJson).join(',') + ']';
  if (value && typeof value === 'object') {
    return (
      '{' +
      Object.keys(value)
        .sort()
        .map((key) => JSON.stringify(key) + ':' + canonicalJson(value[key]))
        .join(',') +
      '}'
    );
  }
  return JSON.stringify(value ?? null);
}

export const digestOf = (value) => 'sha256:' + sha256(canonicalJson(value));

export function runIdOf(doc) {
  const stamp = doc.startedAt.replace(/[^A-Za-z0-9]/g, '');
  const host = sha256(
    [
      doc.provenance.os,
      doc.provenance.arch,
      doc.provenance.cpuModel,
      doc.provenance.node.rustc,
      'unknown',
      String(doc.provenance.emulated),
    ].join('\0'),
  ).slice(0, 8);
  return stamp + '-' + doc.provenance.pvec.commit + '-' + host;
}

const seal = (doc) => ({
  ...doc,
  integrity: {
    cells: digestOf(null),
    runners: digestOf(null),
    measurements: digestOf(null),
    document: digestOf(doc),
  },
});

const json = (value) => JSON.stringify(value, null, 2) + '\n';

function valuesFor(suite, role, random, baseline) {
  return suite.metrics.map((metric) => {
    const exact = metric.direction === 'exact' || metric.kind === 'bytes';
    if (role === 'aa-1') return metric.base;
    if (role === 'aa-2') {
      if (exact) return metric.base;
      const reach = metric.spread ?? 0.004;
      return significant(metric.base * (1 + reach * (0.4 + 0.5 * random())));
    }
    if (role === 'baseline') {
      return exact ? metric.base : significant(metric.base * (1 + (random() - 0.5) * 0.004));
    }
    const before = baseline[metric.name];
    const plan = suite.candidate;
    if (plan.factors[metric.name]) return significant(before * plan.factors[metric.name]);
    if (plan.increments?.[metric.name]) return before + plan.increments[metric.name];
    return exact ? before : significant(before * (1 + (random() - 0.5) * 0.004));
  });
}

function loadSamples(random, cores) {
  const sample = () => {
    const loadAvg1m = significant(0.3 + 0.5 * random());
    return {
      at: null,
      cores,
      loadAvg1m,
      contentionPerCore: significant(loadAvg1m / cores),
      quiet: true,
    };
  };
  return { before: sample(), during: [sample(), sample()], after: sample() };
}

function runDocument(suite, slot, random, commits, baseline) {
  const candidate = slot.role === 'candidate';
  const moved = candidate ? suite.candidate.movedHost : undefined;
  const values = valuesFor(suite, slot.role, random, baseline);
  const omitted = candidate ? (suite.candidate.omitted ?? []) : [];
  const startedAt = isoAt(suite.day + slot.dayOffset, suite.hour, slot.minute);
  const commit = candidate ? commits.candidate : commits.shared;
  const host = slot.hostName ?? 'MERCURY';
  const fixtureDigests = suite.fixtures.map((id) =>
    candidate && suite.candidate.changedFixture === id ? commits.changedDigest : commits.digests[id],
  );
  return {
    schema: 'bench-run',
    schemaVersion: 1,
    family: 'bench-run',
    suite: suite.id,
    role: slot.role,
    startedAt,
    finishedAt: isoAt(suite.day + slot.dayOffset, suite.hour, slot.minute + 10),
    synthetic: true,
    provenance: {
      hostName: host,
      os: 'linux',
      arch: moved?.arch ?? 'aarch64',
      cpuModel: moved?.cpuModel ?? 'Apple M1',
      ncpu: 6,
      kernel: 'Linux 6.8.0-117-generic',
      containerLimits: { cpus: 6, memoryBytes: 25769803776 },
      emulated: false,
      commit: commit,
      dirty: false,
      allowDirty: false,
      library: null,
      pvec: { commit: commit, dirty: false },
      node: {
        rustc: 'rustc 1.99.1 (58cf8f9c3 2026-10-13)',
        cargo: 'cargo 1.99.1 (a1b2c3d4e 2026-10-13)',
        buildProfile: 'release',
        buildFlags: '',
        rustflags: '',
        debugAssertions: false,
        features: ['default'],
      },
      lockfileHash: commits.lockfileHash,
    },
    load: loadSamples(random, 6),
    harness: {
      name: 'pvec-bench',
      version: '0.0.0-synthetic',
      commit: commit,
      driver: 'tools/report/fixtures/make-history.mjs',
      queueJob: 'libviprs-gsynth-' + suite.id.replace(/[^a-z0-9]/g, '-') + '-' + slot.role,
      ticket: null,
    },
    fixtures: suite.fixtures.map((id, i) => ({ id, digest: fixtureDigests[i] })),
    corpusLockDigest: null,
    protocol: { warmups: 5, runs: 30, statistic: 'p95' },
    rows: suite.metrics
      .map((metric, i) => ({ metric, value: values[i] }))
      .filter(({ metric }) => !omitted.includes(metric.name))
      .map(({ metric, value }) => ({
        metric: seriesOf(suite, metric),
        kind: metric.kind,
        value,
        unit: metric.unit,
        host,
      })),
  };
}

function suiteHistory(suite, random) {
  const commits = {
    shared: hex(random, 40),
    candidate: hex(random, 40),
    lockfileHash: hex(random, 16),
    changedDigest: hex(random, 16),
    digests: Object.fromEntries(suite.fixtures.map((id) => [id, hex(random, 16)])),
  };
  const baseline = {};
  const docs = [];
  for (const slot of ROLE_SCHEDULE) {
    const doc = runDocument(suite, slot, random, commits, baseline);
    if (slot.role === 'baseline') for (const row of doc.rows) baseline[row.metric.split('/').pop()] = row.value;
    docs.push(doc);
  }
  return docs;
}

export function generateHistory() {
  const random = seededRandom(SEED);
  const files = new Map();
  const runsBySuite = new Map();
  for (const suite of SUITES) {
    runsBySuite.set(
      suite.id,
      suiteHistory(suite, random).map((doc) => seal(doc)),
    );
  }
  const foreign = SUITES[2];
  const refused = seal(
    runDocument(
      foreign,
      { role: 'candidate', dayOffset: 9, minute: 30, hostName: 'HIGARA' },
      random,
      {
        shared: hex(random, 40),
        candidate: hex(random, 40),
        lockfileHash: hex(random, 16),
        changedDigest: hex(random, 16),
        digests: Object.fromEntries(foreign.fixtures.map((id) => [id, hex(random, 16)])),
      },
      Object.fromEntries(foreign.metrics.map((metric) => [metric.name, metric.base])),
    ),
  );
  const refusedRunId = runIdOf(refused);

  const ids = new Map();
  const baselines = {};
  const suiteIndex = [];
  for (const suite of SUITES) {
    const docs = runsBySuite.get(suite.id);
    const dirName = suite.id.replace(/[^A-Za-z0-9]/g, '-');
    const rows = docs
      .map((doc) => {
        const runId = runIdOf(doc);
        ids.set(suite.id + '/' + doc.role, runId);
        files.set('archive/' + dirName + '/' + runId + '.json', json(doc));
        return {
          runId,
          documentDigest: doc.integrity.document,
          startedAt: doc.startedAt,
          libraryCommit: null,
          emulated: false,
          fsType: null,
          file: runId + '.json',
          suite: doc.suite,
          role: doc.role,
          hostName: doc.provenance.hostName,
        };
      })
      .sort((a, b) => (a.runId < b.runId ? -1 : 1));
    baselines[suite.id] = ids.get(suite.id + '/baseline');
    files.set('archive/' + dirName + '/index.json', json(rows));
    const aa = [ids.get(suite.id + '/aa-1'), ids.get(suite.id + '/aa-2')];
    const spread = {};
    for (const metric of suite.metrics.filter((item) => item.spread)) spread[metric.name] = metric.spread;
    files.set(
      'archive/' + dirName + '/rules.json',
      json({
        schema: 'libviprs-bench.rules',
        schemaVersion: 1,
        suite: suite.id,
        source: 'tools/report/fixtures/make-history.mjs seed ' + SEED,
        adopt: { primary_gain: 0.15, max_regression: 0.05, resolve: 3, hard: HARD },
        spread,
        aaRuns: aa,
        aaQuiet: true,
      }),
    );
    suiteIndex.push({ suite: dirName });
  }
  suiteIndex.sort((a, b) => (a.suite < b.suite ? -1 : 1));
  files.set('archive/index.json', json(suiteIndex));
  files.set('refused/' + refusedRunId + '.json', json(refused));
  files.set(
    'archive/' + foreign.id.replace(/[^A-Za-z0-9]/g, '-') + '/refused.json',
    json({
      schema: 'refused',
      schemaVersion: 1,
      suite: foreign.id,
      refused: [
        {
          runId: refusedRunId,
          startedAt: refused.startedAt,
          hostName: refused.provenance.hostName,
          class: 'time-host',
          reason: 'a timing row came from a host that is not MERCURY',
          codes: ['time-host'],
        },
      ],
    }),
  );

  const idOf = (suite, role) => ids.get(suite + '/' + role);
  const found = (id, suite, benchmark, baseRole, headRole, extra) => ({
    id,
    suite,
    benchmarkId: benchmark,
    baseRunId: baseRole ? idOf(suite, baseRole) : null,
    runId: idOf(suite, headRole),
    metric: null,
    expectedVerdict: null,
    expectedRefusal: null,
    ...extra,
  });
  const seriesNamed = (suite, name) => {
    const entry = SUITES.find((item) => item.id === suite);
    return seriesOf(entry, entry.metrics.find((metric) => metric.name === name));
  };
  const verdictCase = (id, suite, metric, verdict) =>
    found(id, suite, suite + '/' + metric, 'baseline', 'candidate', {
      metric: seriesNamed(suite, metric),
      expectedVerdict: verdict,
    });
  const layout = SUITES[0].id;
  const step = SUITES[1].id;
  const progressive = SUITES[2].id;
  const cases = [
    verdictCase('regression-over-line', step, 'viewport_p50_ms', 'regressed'),
    verdictCase('regression-inside-noise', step, 'viewport_p95_ms', 'within-noise'),
    verdictCase('improvement-over-line', step, 'cold_open_ms', 'improved'),
    verdictCase('primary-gain', layout, 'pass_s_p95', 'improved'),
    verdictCase('unarmed-metric', layout, 'pass_s_p99', 'unarmed'),
    verdictCase('count-changed-by-one', layout, 'ranges_total', 'regressed'),
    verdictCase('higher-is-better-up', layout, 'entities_per_s', 'improved'),
    verdictCase('cell-not-taken', progressive, 'refine_full_s', 'not-taken'),
    verdictCase('host-change', progressive, 'tier0_s', 'not-comparable'),
    found('fixture-digest-change', step, 'pvec.step/viewport-pan', 'baseline', 'candidate', {
      metric: seriesNamed(step, 'wasm_gz_bytes'),
      expectedVerdict: 'not-comparable',
    }),
    {
      id: 'refused-run',
      suite: progressive,
      benchmarkId: progressive + '/tier-ladder',
      baseRunId: null,
      runId: refusedRunId,
      metric: null,
      expectedVerdict: null,
      expectedRefusal: 'time-host',
    },
    found('aa-pair', step, step + '/viewport_p50_ms', 'aa-1', 'aa-2', {}),
    found('designated-baseline', layout, layout + '/pass_s_p95', null, 'baseline', {}),
  ];
  const runs = [];
  for (const suite of SUITES) {
    for (const doc of runsBySuite.get(suite.id)) {
      runs.push({ runId: runIdOf(doc), suite: suite.id, role: doc.role });
    }
  }
  files.set(
    'manifest.json',
    json({
      schema: 'libviprs-bench.history-manifest',
      schemaVersion: 1,
      seed: SEED,
      store: 'archive',
      runs,
      baselines,
      cases,
    }),
  );
  return files;
}

export function writeHistory(dir = HISTORY_DIR) {
  const files = generateHistory();
  for (const [path, text] of files) {
    const target = join(dir, path);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, text);
  }
  return files.size;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  writeHistory(process.argv[2] ?? HISTORY_DIR);
}
