import { test, expect } from '@playwright/test';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { canonicalJson } from '../publish/canonical-json.mjs';
import { buildData } from '../report/build-data.mjs';
import { buildReport } from '../report/build-report.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const reportDir = join(here, '..', 'report');
const reason = 'perf is not available in the container';

const base = buildData({ archive: join(reportDir, 'fixtures', 'history', 'archive'), suites: join(here, '..', '..', 'bench', 'suites.json') });

const armed = (() => {
  const copy = structuredClone(base);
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
  const progressive = copy.suites.find((s) => s.id === 'pvec.progressive');
  progressive.benchmarks.find((b) => b.metric.endsWith('refine_full_s')).points.find((p) => p.value === null).reason = reason;
  return copy;
})();

const urlOf = (value) => {
  const dir = mkdtempSync(join(tmpdir(), 'g23b-e2e-'));
  writeFileSync(join(dir, 'data.json'), canonicalJson(value));
  buildReport({ data: join(dir, 'data.json'), out: join(dir, 'index.html') });
  return pathToFileURL(join(dir, 'index.html')).href;
};

const plain = urlOf(base);
const withArms = urlOf(armed);
const armCard = (page, name) => page.locator('article.report-card[data-arm="' + name + '"]');

test('171: the refused run in the run table comes from the store', async ({ page }) => {
  await page.goto(plain);
  const row = page.locator('tr.report-refused');
  await expect(row).toHaveCount(1);
  await expect(row).toContainText('time-host');
  await expect(row).toContainText('20261212T083000Z-f6b0ce086d87fd6f205d5a2b174f7b482dba399a-bfcc045d');
  await expect(row).toContainText('HIGARA');
});

test('171: no arm chip on a page without arms', async ({ page }) => {
  await page.goto(plain);
  await expect(page.locator('button.report-filter[data-group="arm"]')).toHaveCount(0);
});

test('171: an arm chip filters the cards to that arm, by keyboard too', async ({ page }) => {
  await page.goto(withArms);
  const chip = page.locator('button.report-filter[data-group="arm"][data-value="soa"]');
  await chip.focus();
  await page.keyboard.press('Enter');
  await expect(chip).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('article.report-card:visible')).toHaveCount(1);
  await expect(armCard(page, 'soa')).toBeVisible();
  await expect(armCard(page, 'record')).toBeHidden();
});

test('171: each arm card draws the other arm as its own line and says which line is which', async ({ page }) => {
  await page.goto(withArms);
  for (const [name, other] of [['soa', 'record'], ['record', 'soa']]) {
    const card = armCard(page, name);
    await expect(card.locator('path.report-line--arm')).toHaveCount(1);
    await expect(card.locator('.report-arms')).toContainText(name);
    await expect(card.locator('.report-arms')).toContainText(other);
  }
});

test('171: the not-taken box shows the reason the document gave', async ({ page }) => {
  await page.goto(withArms);
  const box = page.locator('article.report-card[data-benchmark="pvec.progressive/tier-ladder/refine_full_s"] .report-not-taken');
  await expect(box).toHaveCount(1);
  await expect(box).toContainText(reason);
});

test('171: the arm chip, the arm line and the reason text hold their contrast in both themes', async ({ page }) => {
  await page.goto(withArms);
  const probe = () =>
    page.evaluate(() => {
      const channels = (css) => css.match(/[\d.]+/g).slice(0, 3).map(Number);
      const lum = (css) => {
        const [r, g, b] = channels(css).map((v) => {
          const s = v / 255;
          return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
        });
        return 0.2126 * r + 0.7152 * g + 0.0722 * b;
      };
      const ratio = (a, b) => {
        const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
        return Number(((hi + 0.05) / (lo + 0.05)).toFixed(2));
      };
      const card = getComputedStyle(document.querySelector('article.report-card[data-arm="soa"]')).backgroundColor;
      const chip = document.querySelector('button.report-filter[data-group="arm"]');
      const chipStyle = getComputedStyle(chip);
      const line = getComputedStyle(document.querySelector('path.report-line--arm')).stroke;
      const arms = getComputedStyle(document.querySelector('.report-arms')).color;
      const reasonText = getComputedStyle(document.querySelector('.report-not-taken text')).fill;
      return {
        chipText: ratio(chipStyle.color, chipStyle.backgroundColor),
        chipBorder: ratio(chipStyle.borderTopColor, document.body ? getComputedStyle(document.body).backgroundColor : card),
        armLine: ratio(line, card),
        armsText: ratio(arms, card),
        reasonText: ratio(reasonText, card),
      };
    });
  const seen = {};
  for (const scheme of ['light', 'dark']) {
    await page.evaluate((s) => document.documentElement.setAttribute('data-theme', s), scheme);
    seen[scheme] = await probe();
    expect(seen[scheme].chipText).toBeGreaterThanOrEqual(4.5);
    expect(seen[scheme].armsText).toBeGreaterThanOrEqual(4.5);
    expect(seen[scheme].reasonText).toBeGreaterThanOrEqual(4.5);
    expect(seen[scheme].armLine).toBeGreaterThanOrEqual(3);
    expect(seen[scheme].chipBorder).toBeGreaterThanOrEqual(3);
  }
  console.log('171 contrast ' + JSON.stringify(seen));
});
