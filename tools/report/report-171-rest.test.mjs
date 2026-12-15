import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { canonicalJson } from '../publish/canonical-json.mjs';
import { buildData } from './build-data.mjs';
import { renderReport } from './build-report.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, '..', '..');
const data = buildData({ archive: join(here, 'fixtures', 'history', 'archive'), suites: join(repo, 'bench', 'suites.json') });
const render = (value) => renderReport({ dataText: canonicalJson(value) });

const armed = () => {
  const copy = structuredClone(data);
  const suite = copy.suites.find((s) => s.id === 'pvec.layout');
  const source = suite.benchmarks.find((b) => b.metric === 'architectural-1e5/pass_s_p95');
  const arm = (name, factor) => ({
    ...structuredClone(source),
    id: source.id + ' ' + name,
    arm: name,
    cell: { arm: name },
    points: source.points.map((p) => ({ ...structuredClone(p), value: p.value === null ? null : p.value * factor })),
  });
  suite.benchmarks = suite.benchmarks.filter((b) => b !== source).concat([arm('soa', 1), arm('record', 2)]);
  return copy;
};

test('171 refused: the page lists the refused run from the store with no side file', () => {
  const html = renderReport({ dataText: canonicalJson(data) });
  const row = html.match(/<tr class="report-refused"[^>]*>[\s\S]*?<\/tr>/);
  assert.ok(row, 'no refused row');
  assert.match(row[0], /time-host/);
  assert.match(row[0], /20261212T083000Z-f6b0ce086d87fd6f205d5a2b174f7b482dba399a-bfcc045d/);
  assert.match(row[0], /HIGARA/);
});

test('171 refused: the hand-written side file and its flag are gone', () => {
  assert.equal(existsSync(join(here, 'fixtures', 'refused-runs.json')), false);
  assert.doesNotMatch(readFileSync(join(here, 'build.sh'), 'utf8'), /--refused/);
  assert.doesNotMatch(readFileSync(join(here, 'build-report.mjs'), 'utf8'), /flag\('refused'|--refused/);
});

test('171 arm: no arm group on a store without arms', () => {
  const html = render(data);
  assert.doesNotMatch(html, /data-group="arm"/);
  assert.doesNotMatch(html, /<path class="report-line report-line--arm"/);
});

test('171 arm: an arm chip per arm, a data-arm on each card, and the other arm drawn as a line', () => {
  const html = render(armed());
  for (const name of ['soa', 'record']) {
    assert.match(html, new RegExp('<button type="button" class="report-filter" data-group="arm" data-value="' + name + '"'));
    const card = html.match(new RegExp('<article class="report-card"[^>]*data-arm="' + name + '"[\\s\\S]*?</article>'));
    assert.ok(card, 'no card for arm ' + name);
    assert.equal(card[0].match(/class="report-line report-line--arm"/g).length, 1);
    assert.match(card[0], /report-arms/);
  }
  const plain = html.match(/<article class="report-card"[^>]*data-arm=""[\s\S]*?<\/article>/);
  assert.doesNotMatch(plain[0], /report-line--arm|report-arms/);
});

test('171 reason: a not-taken box shows the reason the document gave, and falls back to the plain words', () => {
  const copy = structuredClone(data);
  const benchmark = copy.suites.find((s) => s.id === 'pvec.progressive').benchmarks.find((b) => b.metric.endsWith('refine_full_s'));
  const missing = benchmark.points.find((p) => p.value === null);
  const html = render(copy);
  const plain = html.match(/<g class="report-not-taken">[\s\S]*?<\/g>/)[0];
  assert.match(plain, /no row in this run/);
  missing.reason = 'perf is not available in the container';
  const reasoned = render(copy).match(/<g class="report-not-taken">[\s\S]*?<\/g>/)[0];
  assert.match(reasoned.replace(/<\/?tspan[^>]*>/g, ''), /perf is not available in the container/);
  assert.doesNotMatch(reasoned, /no row in this run/);
});

test('171 theme: theme.json is still blob 262de769', () => {
  const bytes = readFileSync(join(here, 'theme.json'));
  const blob = createHash('sha1').update('blob ' + bytes.length + '\0').update(bytes).digest('hex');
  assert.match(blob, /^262de769/);
});
