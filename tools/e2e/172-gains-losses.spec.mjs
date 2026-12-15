import { test, expect } from '@playwright/test';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { canonicalJson } from '../publish/canonical-json.mjs';
import { buildData } from '../report/build-data.mjs';
import { buildReport } from '../report/build-report.mjs';
import { laterRunId, withLaterRun } from '../report/fixtures/later-run.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const reportDir = join(here, '..', 'report');
const refusedFile = join(reportDir, 'fixtures', 'refused-runs.json');
const OUT = process.env.E2E_OUT || './test-results';

const primaryGain = 'pvec.layout/architectural-1e5/pass_s_p95';
const entities = 'pvec.layout/architectural-1e5/entities_per_s';
const plantedRegression = 'pvec.step/cold-open/viewport_p50_ms';
const unarmed = 'pvec.layout/architectural-1e5/pass_s_p99';
const ranges = 'pvec.layout/architectural-1e5/ranges_total';

const built = (() => {
  const dir = mkdtempSync(join(tmpdir(), 'g24-e2e-'));
  const data = buildData({ archive: join(reportDir, 'fixtures', 'history', 'archive'), suites: join(here, '..', '..', 'bench', 'suites.json') });
  const later = withLaterRun(data);
  const out = {};
  for (const [name, value] of [['plain', data], ['later', later]]) {
    writeFileSync(join(dir, 'data-' + name + '.json'), canonicalJson(value));
    buildReport({ data: join(dir, 'data-' + name + '.json'), refused: refusedFile, out: join(dir, name, 'index.html') });
    out[name] = pathToFileURL(join(dir, name, 'index.html')).href;
  }
  out.laterSuite = later.suites.find((s) => s.id === 'pvec.layout');
  return out;
})();

const rows = (page) => page.locator('#rank-live .rank-list > li');
const ids = (page) => rows(page).evaluateAll((els) => els.map((el) => el.getAttribute('data-benchmark')));

test('172: the first row is the planted primary gain and the last the planted regression, in both sorts', async ({ page }) => {
  await page.goto(built.plain);
  expect(await ids(page)).toHaveLength(8);
  expect((await ids(page))[0]).toBe(primaryGain);
  expect((await ids(page)).at(-1)).toBe(plantedRegression);
  await page.locator('#rank-sort-noise').click();
  await expect(page.locator('#rank-sort-noise')).toHaveAttribute('aria-pressed', 'true');
  expect((await ids(page))[0]).toBe(primaryGain);
  expect((await ids(page)).at(-1)).toBe(plantedRegression);
  await page.locator('#rank').screenshot({ path: OUT + '/172-ranking.png' });
});

test('172: a higher-is-better metric that went up draws its bar on the gains side', async ({ page }) => {
  await page.goto(built.plain);
  const row = page.locator('#rank-live li[data-benchmark="' + entities + '"]');
  await expect(row).toHaveAttribute('data-side', 'gain');
  const track = (await row.locator('.rank-track').boundingBox());
  const bar = (await row.locator('.rank-bar').boundingBox());
  expect(bar.x).toBeGreaterThanOrEqual(track.x + track.width / 2 - 1);
});

test('172: an exact metric that moved is labelled changed and drawn on the losses side', async ({ page }) => {
  await page.goto(built.plain);
  const row = page.locator('#rank-live li[data-benchmark="' + ranges + '"]');
  await expect(row).toHaveAttribute('data-side', 'loss');
  await expect(row.locator('.rank-label')).toHaveText('changed');
});

test('172: an unarmed row is under the ranking and not in it', async ({ page }) => {
  await page.goto(built.plain);
  await expect(page.locator('#rank-live .rank-list li[data-benchmark="' + unarmed + '"]')).toHaveCount(0);
  const under = page.locator('#rank-live .rank-under li[data-benchmark="' + unarmed + '"]');
  await expect(under).toHaveCount(1);
  await expect(under).toContainText('unarmed');
  const listBox = await page.locator('#rank-live .rank-list').boundingBox();
  const underBox = await under.boundingBox();
  expect(underBox.y).toBeGreaterThan(listBox.y + listBox.height - 1);
});

test('172: the tiles count what the manifest plants', async ({ page }) => {
  await page.goto(built.plain);
  const expected = { regressed: 1, changed: 1, improved: 3, 'within-noise': 3, unarmed: 1, 'not-comparable': 5, 'not-taken': 1 };
  for (const [tile, count] of Object.entries(expected)) {
    await expect(page.locator('.rank-tile[data-tile="' + tile + '"] .rank-count')).toHaveText(String(count));
  }
});

test('172: switching to a baseline reorders the ranking and the fragment carries the view', async ({ page }) => {
  await page.goto(built.later);
  expect((await ids(page))[0]).toBe(entities);
  const baseline = built.laterSuite.baselines[0];
  await page.locator('#rank-vs-baseline').click();
  expect((await ids(page))[0]).toBe(primaryGain);
  await page.locator('#rank-baseline').selectOption(baseline);
  await page.locator('#rank-sort-noise').click();
  const hash = await page.evaluate(() => location.hash);
  const params = new URLSearchParams(hash.slice(1));
  expect(params.get('vs')).toBe('baseline');
  expect(params.get('baseline')).toBe(baseline);
  expect(params.get('sort')).toBe('noise');
  expect(params.get('run')).toBe('');
});

test('172: a link reopens the same view', async ({ page }) => {
  await page.goto(built.later);
  const baseline = built.laterSuite.baselines[0];
  await page.locator('#rank-vs-baseline').click();
  await page.locator('#rank-baseline').selectOption(baseline);
  await page.locator('#rank-sort-noise').click();
  const before = await ids(page);
  const url = page.url();
  await page.goto('about:blank');
  await page.goto(url);
  expect(await ids(page)).toEqual(before);
  await expect(page.locator('#rank-vs-baseline')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('#rank-sort-noise')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('#rank-baseline')).toHaveValue(baseline);
});

test('172: the run picker reads an old run the same way', async ({ page }) => {
  await page.goto(built.later);
  await page.locator('#rank-run').selectOption(laterRunId(built.laterSuite));
  const hash = await page.evaluate(() => new URLSearchParams(location.hash.slice(1)).get('run'));
  expect(hash).toBe(laterRunId(built.laterSuite));
  const old = built.laterSuite.runs.find((r) => r.role === 'candidate' && r.runId !== laterRunId(built.laterSuite)).runId;
  await page.locator('#rank-run').selectOption(old);
  await expect(page.locator('#rank-live .rank-list li').first()).toHaveAttribute('data-run', old);
  expect(await rows(page).count()).toBe(5);
});

test('172: a row links to its card and the card scrolls into view', async ({ page }) => {
  await page.goto(built.plain);
  const link = page.locator('#rank-live li[data-benchmark="' + plantedRegression + '"] a');
  await expect(link).toHaveAttribute('href', '#card-' + plantedRegression);
  await link.click();
  await expect(page.locator('article.report-card[data-benchmark="' + plantedRegression + '"]')).toBeInViewport();
});

test('172: with JavaScript off the ranking against the previous run and against the default baseline are tables', async ({ browser }) => {
  const context = await browser.newContext({ javaScriptEnabled: false });
  const page = await context.newPage();
  await page.goto(built.plain);
  for (const vs of ['previous', 'baseline']) {
    const block = page.locator('.rank-block[data-vs="' + vs + '"]');
    await expect(block.locator('table.rank-table tr[data-benchmark]')).toHaveCount(8);
    await expect(block.locator('table.rank-under-table tr[data-benchmark="' + unarmed + '"]')).toHaveCount(1);
    await expect(block.locator('table.rank-table tr[data-benchmark="' + unarmed + '"]')).toHaveCount(0);
  }
  await context.close();
});
