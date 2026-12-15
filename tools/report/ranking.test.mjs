import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { readFileSync } from 'node:fs';
import { canonicalJson } from '../publish/canonical-json.mjs';
import { buildData } from './build-data.mjs';
import { renderReport } from './build-report.mjs';
import { formatRankFragment, parseRankFragment, rankHtml, rankView } from './ranking.mjs';
import { laterRunId, withLaterRun } from './fixtures/later-run.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, '..', '..');
const data = buildData({ archive: join(here, 'fixtures', 'history', 'archive'), suites: join(repo, 'bench', 'suites.json') });
const later = withLaterRun(data);
const refused = JSON.parse(readFileSync(join(here, 'fixtures', 'refused-runs.json'), 'utf8'));

const primaryGain = 'pvec.layout/architectural-1e5/pass_s_p95';
const plantedRegression = 'pvec.step/cold-open/viewport_p50_ms';
const defaults = { run: '', vs: 'previous', baseline: '', sort: 'percent' };
const ids = (rows) => rows.map((r) => r.benchmarkId);

test('172: the first row is the planted primary gain and the last the planted regression, in both sorts', () => {
  for (const sort of ['percent', 'noise']) {
    const { rows } = rankView(data, { ...defaults, sort });
    assert.equal(rows[0].benchmarkId, primaryGain, sort);
    assert.equal(rows.at(-1).benchmarkId, plantedRegression, sort);
  }
});

test('172: a higher-is-better metric that went up sits on the gains side', () => {
  const row = rankView(data, defaults).rows.find((r) => r.benchmarkId === 'pvec.layout/architectural-1e5/entities_per_s');
  assert.equal(row.side, 'gain');
  assert.ok(row.gain > 0);
});

test('172: an exact metric that moved is labelled changed and sits on the losses side', () => {
  const row = rankView(data, defaults).rows.find((r) => r.benchmarkId === 'pvec.layout/architectural-1e5/ranges_total');
  assert.equal(row.label, 'changed');
  assert.equal(row.side, 'loss');
});

test('172: unarmed, not comparable and not taken rows are under the ranking, never in it', () => {
  const { rows, under } = rankView(data, defaults);
  assert.deepEqual(ids(under).sort(), [
    'pvec.layout/architectural-1e5/pass_s_p99',
    'pvec.progressive/tier-ladder/bytes_per_tier',
    'pvec.progressive/tier-ladder/ranges_per_tier',
    'pvec.progressive/tier-ladder/refine_first_s',
    'pvec.progressive/tier-ladder/refine_full_s',
    'pvec.progressive/tier-ladder/tier0_s',
    'pvec.step/viewport-pan/wasm_gz_bytes',
  ]);
  for (const row of rows) assert.ok(['regressed', 'changed', 'improved', 'within-noise'].includes(row.label), row.label);
  assert.equal(rows.length, 8);
});

test('172: the tiles count what the manifest plants', () => {
  assert.deepEqual(rankView(data, defaults).tiles, {
    regressed: 1,
    changed: 1,
    improved: 3,
    'within-noise': 3,
    unarmed: 1,
    'not-comparable': 5,
    'not-taken': 1,
  });
});

test('172: flagged rows come first in their half, so the biggest flagged loss is last', () => {
  const { rows } = rankView(data, defaults);
  const gains = rows.filter((r) => r.side === 'gain').map((r) => r.verdict);
  assert.deepEqual(gains, ['improved', 'improved', 'improved', 'within-noise', 'within-noise']);
  const losses = rows.filter((r) => r.side === 'loss').map((r) => r.verdict);
  assert.deepEqual(losses, ['within-noise', 'regressed', 'regressed']);
});

test('172: the noise sort ranks by multiples of the spread, not by percent', () => {
  const percent = ids(rankView(data, defaults).rows);
  const noise = ids(rankView(data, { ...defaults, sort: 'noise' }).rows);
  assert.notDeepEqual(noise, percent);
  const rows = rankView(data, { ...defaults, sort: 'noise' }).rows;
  assert.equal(rows[1].benchmarkId, 'pvec.layout/architectural-1e5/entities_per_s');
  assert.equal(rows[2].benchmarkId, 'pvec.step/cold-open/cold_open_ms');
});

test('172: against a baseline the deltas and the order change', () => {
  const previous = rankView(later, defaults);
  const baseline = rankView(later, { ...defaults, vs: 'baseline' });
  assert.notDeepEqual(ids(baseline.rows), ids(previous.rows));
  assert.equal(previous.rows[0].benchmarkId, 'pvec.layout/architectural-1e5/entities_per_s');
  assert.equal(baseline.rows[0].benchmarkId, primaryGain);
  const pick = (view) => view.rows.find((r) => r.benchmarkId === primaryGain).gain;
  assert.notEqual(pick(previous), pick(baseline));
});

test('172: the baseline picker names a baseline, and a run picker reads an old run the same way', () => {
  const step = later.suites.find((s) => s.id === 'pvec.step');
  const named = rankView(later, { ...defaults, vs: 'baseline', baseline: step.baselines[0] });
  assert.equal(named.rows.length, rankView(later, { ...defaults, vs: 'baseline' }).rows.length);
  const old = rankView(later, { ...defaults, run: step.runs.find((r) => r.role === 'candidate').runId });
  assert.deepEqual(new Set(old.rows.map((r) => r.runId)), new Set([step.runs.find((r) => r.role === 'candidate').runId]));
  assert.ok(old.rows.every((r) => r.runId !== laterRunId(step)));
});

test('172: the fragment round trips the run, the baseline and the sort', () => {
  const sel = { run: 'a-run', vs: 'baseline', baseline: 'a-baseline', sort: 'noise' };
  assert.deepEqual(parseRankFragment(formatRankFragment(sel)), sel);
  assert.deepEqual(parseRankFragment(''), defaults);
  assert.deepEqual(parseRankFragment('#vs=sideways&sort=loudest'), defaults);
});

test('172: every ranked row links to its card', () => {
  const html = rankHtml(rankView(data, defaults));
  const view = rankView(data, defaults);
  for (const id of ids(view.rows)) assert.ok(html.includes('href="#card-' + id + '"'), id);
});

test('172: without JavaScript both rankings are on the page as tables, the unarmed row under them', () => {
  const page = renderReport({ dataText: canonicalJson(data), refused });
  for (const vs of ['previous', 'baseline']) {
    const block = page.match(new RegExp('<div class="rank-block" data-vs="' + vs + '">[\\s\\S]*?</div>'));
    assert.ok(block, vs);
    const ranking = block[0].match(/<table class="rank-table">[\s\S]*?<\/table>/)[0];
    const under = block[0].match(/<table class="rank-under-table">[\s\S]*?<\/table>/)[0];
    assert.ok(!ranking.includes('pass_s_p99'));
    assert.ok(under.includes('pass_s_p99'));
    assert.equal(ranking.match(/<tr data-benchmark/g).length, 8);
  }
});

test('172: the page cards carry the ids the rows link to', () => {
  const page = renderReport({ dataText: canonicalJson(data), refused });
  assert.match(page, /<article class="report-card" id="card-pvec\.step\/cold-open\/viewport_p50_ms"/);
});
