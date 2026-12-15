import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { canonicalJson } from '../publish/canonical-json.mjs';
import { buildData } from './build-data.mjs';
import { renderReport, buildReport } from './build-report.mjs';
import { withOneUlpSeries } from './fixtures/one-ulp.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, '..', '..');
const archive = join(here, 'fixtures', 'history', 'archive');
const goldenFile = join(here, 'golden', 'RENDERS.sha256');
const label = 'report page over the synthetic store with its refused run';

const data = buildData({ archive, suites: join(repo, 'bench', 'suites.json') });
const dataText = canonicalJson(data);
const html = renderReport({ dataText });
const shaOf = (text) => createHash('sha256').update(text, 'utf8').digest('hex');

test('171: two renders of the same data are the same bytes', () => {
  assert.equal(renderReport({ dataText }), html);
  assert.equal(renderReport({ dataText: canonicalJson(JSON.parse(dataText)) }), html);
});

test('171: the golden sha256 of the page over the synthetic store', () => {
  const line = shaOf(html) + '  ' + label;
  if (process.env.REGEN_GOLDEN === '1') writeFileSync(goldenFile, line + '\n');
  const golden = readFileSync(goldenFile, 'utf8').split('\n').filter((l) => l && !l.startsWith('#'));
  assert.deepEqual(golden, [line]);
});

test('171: the page is one file with nothing fetched', () => {
  assert.doesNotMatch(html, /https?:\/\//);
  assert.doesNotMatch(html, /<link\b/i);
  assert.doesNotMatch(html, /\bsrc\s*=/i);
  assert.doesNotMatch(html, /@import|url\(/i);
});

test('171: the inlined data is the bytes of data.json', () => {
  const block = html.match(/<script type="application\/json" id="report-data">([\s\S]*?)<\/script>/);
  assert.ok(block, 'no inlined data block');
  assert.equal(block[1].replaceAll('<\\/', '</'), dataText);
});

test('171: the default view is rendered by the script, one card per benchmark', () => {
  const benchmarks = data.suites.reduce((n, s) => n + s.benchmarks.length, 0);
  assert.equal(html.match(/<article class="report-card"/g).length, benchmarks);
  assert.equal(html.match(/<section class="report-suite"/g).length, data.suites.length);
});

test('171: every card names its delta against the previous run with a word and a sign', () => {
  const chips = [...html.matchAll(/<span class="report-chip[^"]*" data-latest="true" data-ref="previous">([^<]*)</g)].map((m) => m[1]);
  assert.equal(chips.length, 15);
  for (const text of chips) assert.match(text, /^(regressed|improved|changed|within noise|unarmed|not comparable|not taken)( [+-]\d+(\.\d+)?%?)?$/);
  assert.ok(chips.includes('regressed +12.0%'));
});

test('171: a single run says there is no trend yet', () => {
  const one = structuredClone(data);
  one.suites = [one.suites[2]];
  const only = one.suites[0];
  only.runs = only.runs.slice(0, 1);
  for (const b of only.benchmarks) b.points = b.points.slice(0, 1).map((p) => ({ ...p, vsPrevious: null, vsBaselines: {} }));
  const text = renderReport({ dataText: canonicalJson(one) });
  assert.equal(text.match(/one run, no trend yet/g).length, only.benchmarks.length);
});

test('171: the run table lists every run and the refused one with its reason', () => {
  const runs = data.suites.reduce((n, s) => n + s.runs.length, 0);
  assert.equal(html.match(/<tr class="report-run"/g).length, runs);
  assert.match(html, /<tr class="report-refused"[^>]*>[\s\S]*?time-host/);
});

test('171: build-report.mjs writes index.html and data.json beside it with the same bytes', () => {
  const dir = mkdtempSync(join(tmpdir(), 'g23-'));
  writeFileSync(join(dir, 'in.json'), dataText);
  buildReport({ data: join(dir, 'in.json'), out: join(dir, 'index.html') });
  assert.equal(readFileSync(join(dir, 'index.html'), 'utf8'), html);
  assert.equal(readFileSync(join(dir, 'data.json'), 'utf8'), dataText);
});

test('171: the run table filter group is named role, not arm', () => {
  assert.match(html, /<button type="button" class="report-filter" data-group="role" data-value="baseline"/);
  assert.match(html, /aria-label="role"/);
  assert.doesNotMatch(html, /data-group="arm"/);
  assert.doesNotMatch(html, /aria-label="arm"/);
});

test('207: a series that differs by one ulp renders', () => {
  const { data: flat, id } = withOneUlpSeries(data);
  const dir = mkdtempSync(join(tmpdir(), 'g207-'));
  writeFileSync(join(dir, 'in.json'), canonicalJson(flat));
  const result = spawnSync(process.execPath, ['--max-old-space-size=256', join(here, 'build-report.mjs'), '--data', join(dir, 'in.json'), '--out', join(dir, 'index.html')], {
    encoding: 'utf8',
    timeout: 20000,
  });
  assert.equal(result.signal, null, 'timed out after 20 s');
  assert.equal(result.status, 0, result.stderr.slice(0, 400));
  const page = readFileSync(join(dir, 'index.html'), 'utf8');
  const start = page.indexOf('<article class="report-card" id="card-' + id + '"');
  assert.notEqual(start, -1);
  const card = page.slice(start, page.indexOf('</article>', start));
  const grid = card.match(/class="report-grid-line"/g).length;
  assert.ok(grid >= 2 && grid <= 7, 'grid lines: ' + grid);
  const labels = [...card.matchAll(/<text class="report-tick" x="52"[^>]*>([^<]*)</g)].map((m) => m[1]);
  assert.equal(new Set(labels).size, labels.length);
  const cys = [...card.matchAll(/<circle [^>]*cy="([^"]*)"/g)].map((m) => Number(m[1]));
  assert.equal(cys.length, flat.suites[2].benchmarks[0].points.length);
  for (const cy of cys) assert.ok(Number.isFinite(cy) && cy > 14 && cy < 180, 'cy ' + cy);
  assert.equal(new Set(cys).size, 1);
});
