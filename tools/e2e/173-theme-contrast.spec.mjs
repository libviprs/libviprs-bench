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
const OUT = process.env.E2E_OUT || './test-results';
const theme = JSON.parse(readFileSync(join(reportDir, 'theme.json'), 'utf8'));

const pageUrl = (() => {
  const dir = mkdtempSync(join(tmpdir(), 'g25-e2e-'));
  const data = buildData({ archive: join(reportDir, 'fixtures', 'history', 'archive'), suites: join(here, '..', '..', 'bench', 'suites.json') });
  writeFileSync(join(dir, 'data.json'), canonicalJson(data));
  buildReport({ data: join(dir, 'data.json'), refused: join(reportDir, 'fixtures', 'refused-runs.json'), out: join(dir, 'index.html') });
  return pathToFileURL(join(dir, 'index.html')).href;
})();

const onCard = {
  dark: { text: 13.94, muted: 6.73, link: 11.8, regressed: 6.21, improved: 11.36, withinNoise: 8.62, unarmed: 10.03, baseline: 7.84, border: 3.91, series1: 5.72, series2: 5.84, series3: 4.71, series4: 3.71 },
  light: { text: 18.31, muted: 7.03, link: 5.59, regressed: 5.24, improved: 5.49, withinNoise: 7.03, unarmed: 5.47, baseline: 6.75, border: 4.27, series1: 5.31, series2: 4.68, series3: 4.78, series4: 6.5 },
};

const measure = (page, probes) =>
  page.evaluate((list) => {
    const channels = (css) => css.match(/[\d.]+/g).slice(0, 4).map(Number);
    const lum = (css) => {
      const [r, g, b] = channels(css).slice(0, 3).map((v) => {
        const s = v / 255;
        return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const ratio = (a, b) => {
      const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
      return (hi + 0.05) / (lo + 0.05);
    };
    const surfaceOf = (el) => {
      for (let node = el; node; node = node.parentElement) {
        const bg = getComputedStyle(node).backgroundColor;
        if (channels(bg)[3] !== 0 && !/rgba\(.*, 0\)$/.test(bg)) return bg;
      }
      return getComputedStyle(document.body).backgroundColor;
    };
    return list.map(({ name, selector, property, surface }) => {
      const el = document.querySelector(selector);
      if (!el) return { name, missing: true };
      const fg = getComputedStyle(el)[property];
      const bg = surface === 'page' ? getComputedStyle(document.body).backgroundColor : surface === 'card' ? getComputedStyle(document.querySelector('.report-card')).backgroundColor : surfaceOf(el);
      return { name, fg, bg, ratio: ratio(fg, bg) };
    });
  }, probes);

const rgbOf = (hex) => {
  const n = parseInt(hex.slice(1), 16);
  return 'rgb(' + [(n >> 16) & 255, (n >> 8) & 255, n & 255].join(', ') + ')';
};

const probes = [
  { name: 'text', selector: '.report-card h3', property: 'color', surface: 'card' },
  { name: 'muted', selector: '.report-card .report-sub', property: 'color', surface: 'card' },
  { name: 'link', selector: 'a', property: 'color', surface: 'card' },
  { name: 'regressed', selector: '.report-card .report-chip--regressed', property: 'color', surface: 'card' },
  { name: 'improved', selector: '.report-card .report-chip--improved', property: 'color', surface: 'card' },
  { name: 'withinNoise', selector: '.report-card .report-chip--within-noise', property: 'color', surface: 'card' },
  { name: 'unarmed', selector: '.report-card .report-chip--unarmed', property: 'color', surface: 'card' },
  { name: 'baseline', selector: '.report-card .report-baseline-mark', property: 'fill', surface: 'card' },
  { name: 'border', selector: '.report-card .report-axis', property: 'stroke', surface: 'card' },
  { name: 'series1', selector: '.report-card .report-line', property: 'stroke', surface: 'card' },
  { name: 'series2', selector: '.report-card .report-band', property: 'stroke', surface: 'card' },
  { name: 'series3', selector: '.report-card .report-line--p95', property: 'stroke', surface: 'card' },
  { name: 'series4', selector: '.report-card .report-era-rule', property: 'stroke', surface: 'card' },
];
const textNames = ['text', 'muted', 'link', 'regressed', 'improved', 'withinNoise', 'unarmed'];

for (const scheme of ['light', 'dark']) {
  test('173: the built page in the ' + scheme + ' scheme resolves every role to its token and meets the measured ratios', async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto(pageUrl);
    const rows = await measure(page, probes);
    expect(rows.filter((r) => r.missing).map((r) => r.name)).toEqual([]);
    const failures = [];
    for (const row of rows) {
      expect(row.fg, scheme + ' ' + row.name).toBe(rgbOf(theme[scheme].roles[row.name]));
      const floor = textNames.includes(row.name) ? 4.5 : 3;
      if (row.ratio < floor) failures.push(scheme + ' ' + row.name + ' ' + row.ratio.toFixed(2));
      expect(Number(row.ratio.toFixed(2)), scheme + ' ' + row.name).toBe(onCard[scheme][row.name]);
    }
    expect(failures).toEqual([]);
    await page.screenshot({ path: OUT + '/173-' + scheme + '.png', fullPage: false });
  });

  test('173: every visible text in the ' + scheme + ' scheme is at least 4.5:1 on the surface behind it and none is a series colour', async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto(pageUrl);
    const series = ['series1', 'series2', 'series3', 'series4'].map((role) => rgbOf(theme[scheme].roles[role]));
    const rows = await page.evaluate(() => {
      const channels = (css) => css.match(/[\d.]+/g).slice(0, 4).map(Number);
      const lum = (css) => {
        const [r, g, b] = channels(css).slice(0, 3).map((v) => {
          const s = v / 255;
          return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
        });
        return 0.2126 * r + 0.7152 * g + 0.0722 * b;
      };
      const surfaceOf = (el) => {
        for (let node = el; node; node = node.parentElement) {
          const bg = getComputedStyle(node).backgroundColor;
          if (channels(bg)[3] !== 0) return bg;
        }
        return getComputedStyle(document.body).backgroundColor;
      };
      const out = [];
      const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
      for (let n = walker.nextNode(); n; n = walker.nextNode()) {
        const el = n.parentElement;
        if (!n.textContent.trim() || el.closest('script,style,[hidden],title') || !el.getClientRects().length) continue;
        const style = getComputedStyle(el);
        const fg = el instanceof SVGElement ? style.fill : style.color;
        const card = el.closest('.report-card');
        const bg = el instanceof SVGElement && card ? getComputedStyle(card).backgroundColor : surfaceOf(el);
        const [hi, lo] = [lum(fg), lum(bg)].sort((a, b) => b - a);
        out.push({ text: n.textContent.trim().slice(0, 30), fg, ratio: (hi + 0.05) / (lo + 0.05) });
      }
      return out;
    });
    expect(rows.length).toBeGreaterThan(50);
    expect(rows.filter((r) => r.ratio < 4.5).map((r) => r.text + ' ' + r.fg + ' ' + r.ratio.toFixed(2))).toEqual([]);
    expect(rows.filter((r) => series.includes(r.fg)).map((r) => r.text)).toEqual([]);
  });

  test('173: chip borders, the focus ring and the control borders in the ' + scheme + ' scheme are at least 3:1', async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto(pageUrl);
    await page.locator('#report-theme').focus();
    const rows = await measure(page, [
      { name: 'chip border', selector: '.report-card .report-chip--regressed', property: 'borderTopColor', surface: 'card' },
      { name: 'control border', selector: 'button.report-filter', property: 'borderTopColor', surface: 'page' },
      { name: 'focus ring', selector: '#report-theme', property: 'outlineColor', surface: 'page' },
    ]);
    expect(rows.filter((r) => r.ratio < 3).map((r) => r.name + ' ' + r.ratio.toFixed(2))).toEqual([]);
    expect(rows).toHaveLength(3);
  });
}

test('173: with nothing chosen the page follows the system scheme', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(pageUrl);
  await expect(page.locator('html')).not.toHaveAttribute('data-theme', /.+/);
  expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(rgbOf(theme.dark.surfaces.page));
  await page.emulateMedia({ colorScheme: 'light' });
  expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(rgbOf(theme.light.surfaces.page));
});

test('173: a chosen theme beats the system scheme and survives a reload', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(pageUrl);
  await page.evaluate(() => localStorage.clear());
  await page.reload();
  await page.locator('#report-theme').click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(rgbOf(theme.light.surfaces.page));
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(rgbOf(theme.light.surfaces.page));
  await expect(page.locator('#report-theme')).toHaveText('Theme: light');
  await page.locator('#report-theme').click();
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.evaluate(() => localStorage.clear());
});

test('173: every verdict chip shows a word and a sign, and the legend shows the word for each key', async ({ page }) => {
  await page.goto(pageUrl);
  const chips = await page.locator('.report-card .report-chip[data-latest="true"][data-ref="previous"]').allTextContents();
  expect(chips.length).toBeGreaterThan(0);
  for (const text of chips) expect(text).toMatch(/^(regressed|improved|changed|within noise|unarmed|not comparable|not taken|one run, no trend yet|first run, nothing earlier)( [+-]\d+(\.\d+)?%?)?$/);
  expect(chips.filter((t) => /^(regressed|improved|changed|within noise|unarmed) [+-]/.test(t)).length).toBeGreaterThan(0);
  const keys = await page.locator('.report-key').allTextContents();
  expect(keys).toEqual(['regressed', 'improved', 'changed', 'within noise', 'unarmed', 'not comparable', 'not taken']);
});
