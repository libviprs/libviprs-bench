import { test, expect } from '@playwright/test';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { canonicalJson } from '../publish/canonical-json.mjs';
import { buildData } from '../report/build-data.mjs';
import { buildReport } from '../report/build-report.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const reportDir = join(here, '..', 'report');
const refusedFile = join(reportDir, 'fixtures', 'refused-runs.json');
const OUT = process.env.E2E_OUT || './test-results';

const stepCold = 'pvec.step/cold-open/cold_open_ms';
const p50 = 'pvec.step/cold-open/viewport_p50_ms';
const p99 = 'pvec.layout/architectural-1e5/pass_s_p99';
const wasm = 'pvec.step/viewport-pan/wasm_gz_bytes';
const refine = 'pvec.progressive/tier-ladder/refine_full_s';
const bytes = 'pvec.layout/architectural-1e5/bytes_total';

function twelveRuns(data) {
  const copy = structuredClone(data);
  const suite = copy.suites.find((s) => s.id === 'pvec.step');
  const clone = (run, i) => ({ ...structuredClone(run), runId: run.runId + '-x' + i, startedAt: '2026-12-1' + (i % 10) + 'T0' + (i % 10) + ':00:00Z' });
  const runs = suite.runs.slice();
  const extra = [];
  for (let i = 0; extra.length + runs.length < 12; i++) extra.push(clone(runs[i % runs.length], i));
  suite.runs = [...runs, ...extra];
  for (const b of suite.benchmarks) {
    const base = b.points.slice();
    const more = extra.map((run, i) => ({ ...structuredClone(base[i % base.length]), runId: run.runId, vsPrevious: null, vsBaselines: {} }));
    b.points = [...base, ...more];
  }
  return copy;
}

const built = (() => {
  const dir = mkdtempSync(join(tmpdir(), 'g23-e2e-'));
  const data = buildData({ archive: join(reportDir, 'fixtures', 'history', 'archive'), suites: join(here, '..', '..', 'bench', 'suites.json') });
  const plain = join(dir, 'plain');
  const long = join(dir, 'long');
  for (const [d, value] of [[plain, data], [long, twelveRuns(data)]]) {
    writeFileSync(join(dir, 'data-' + (d === plain ? 'plain' : 'long') + '.json'), canonicalJson(value));
    buildReport({ data: join(dir, 'data-' + (d === plain ? 'plain' : 'long') + '.json'), refused: refusedFile, out: join(d, 'index.html') });
  }
  return { plain: pathToFileURL(join(plain, 'index.html')).href, long: pathToFileURL(join(long, 'index.html')).href };
})();

const card = (page, id) => page.locator('article.report-card[data-benchmark="' + id + '"]');

test('171: a card shows 12 points for a 12-run benchmark', async ({ page }) => {
  await page.goto(built.long);
  await expect(card(page, stepCold).locator('.report-point')).toHaveCount(12);
  await card(page, stepCold).screenshot({ path: OUT + '/171-12-points.png' });
});

test('171: the planted regression card carries the regressed chip with its percent', async ({ page }) => {
  await page.goto(built.plain);
  const chip = card(page, p50).locator('.report-chip:visible');
  await expect(chip).toHaveCount(1);
  await expect(chip).toHaveClass(/report-chip--regressed/);
  await expect(chip).toHaveText(/^regressed \+12\.0%$/);
  await card(page, p50).screenshot({ path: OUT + '/171-regressed.png' });
});

test('171: the unarmed card shows its delta and carries no verdict flag', async ({ page }) => {
  await page.goto(built.plain);
  const chip = card(page, p99).locator('.report-chip:visible');
  await expect(chip).toHaveClass(/report-chip--unarmed/);
  await expect(chip).toHaveText(/^unarmed [+-]\d/);
  await expect(card(page, p99).locator('.report-chip--regressed:visible, .report-chip--improved:visible')).toHaveCount(0);
});

test('171: the era rule is drawn at the fixture change and nowhere else', async ({ page }) => {
  await page.goto(built.plain);
  await expect(card(page, wasm).locator('.report-era-rule')).toHaveCount(1);
  await expect(card(page, bytes).locator('.report-era-rule')).toHaveCount(0);
});

test('171: a cell that was not taken is a box with its reason', async ({ page }) => {
  await page.goto(built.plain);
  const box = card(page, refine).locator('.report-not-taken');
  await expect(box).toHaveCount(1);
  await expect(box).toContainText('no row in this run');
  await expect(card(page, refine).locator('.report-chip:visible')).toHaveText('not taken');
});

test('171: the page renders completely from file:// with the network off', async ({ browser }) => {
  const context = await browser.newContext({ offline: true });
  const page = await context.newPage();
  const requests = [];
  page.on('request', (r) => requests.push(r.url()));
  await page.goto(built.plain);
  await expect(page.locator('article.report-card')).toHaveCount(15);
  await expect(page.locator('tr.report-run')).toHaveCount(12);
  await expect(page.locator('tr.report-refused')).toContainText('time-host');
  expect(requests.filter((u) => !u.startsWith('file:'))).toEqual([]);
  await context.close();
});

test('171: with JavaScript off the default view is still all there', async ({ browser }) => {
  const context = await browser.newContext({ javaScriptEnabled: false });
  const page = await context.newPage();
  await page.goto(built.plain);
  await expect(page.locator('article.report-card')).toHaveCount(15);
  await expect(card(page, p50).locator('.report-chip:visible')).toHaveText('regressed +12.0%');
  await context.close();
});

test('171: the filter chips hide cards and every control shows a focus ring on the keyboard', async ({ page }) => {
  await page.goto(built.plain);
  const chip = page.locator('button.report-filter[data-group="suite"][data-value="pvec.step"]');
  await chip.focus();
  const ring = await chip.evaluate((el) => getComputedStyle(el).outlineStyle + ' ' + getComputedStyle(el).outlineWidth);
  expect(ring).not.toMatch(/^none/);
  expect(ring).not.toMatch(/ 0px$/);
  await page.keyboard.press('Enter');
  await expect(chip).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('article.report-card:visible')).toHaveCount(4);
});

test('171: the theme switch flips the page tokens', async ({ page }) => {
  await page.goto(built.plain);
  const bg = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  await page.locator('#report-theme').click();
  const first = await bg();
  await page.locator('#report-theme').click();
  expect(await bg()).not.toBe(first);
  expect([first, await bg()].sort()).toEqual(['rgb(11, 17, 24)', 'rgb(255, 255, 255)']);
});

test('171: the run and baseline selects switch the chip on a card', async ({ page }) => {
  await page.goto(built.plain);
  await page.selectOption('#report-ref', { label: 'baseline of pvec.step' });
  await expect(card(page, p50).locator('.report-chip:visible')).toHaveText(/^regressed /);
  await page.selectOption('#report-run', { index: 2 });
  await expect(card(page, p50).locator('.report-chip:visible')).toHaveCount(1);
});

test('171: the role chip filters the run table rows by role', async ({ page }) => {
  await page.goto(built.plain);
  await expect(page.locator('button.report-filter[data-group="arm"]')).toHaveCount(0);
  const chip = page.locator('button.report-filter[data-group="role"][data-value="baseline"]');
  const all = await page.locator('tr[data-role]:visible').count();
  await chip.click();
  await expect(chip).toHaveAttribute('aria-pressed', 'true');
  const rows = page.locator('tr[data-role]:visible');
  const shown = await rows.count();
  expect(shown).toBeGreaterThan(0);
  expect(shown).toBeLessThan(all);
  for (const role of await rows.evaluateAll((els) => els.map((el) => el.getAttribute('data-role')))) expect(role).toBe('baseline');
});
