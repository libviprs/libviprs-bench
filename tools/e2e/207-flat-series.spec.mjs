import { test, expect } from '@playwright/test';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { canonicalJson } from '../publish/canonical-json.mjs';
import { buildData } from '../report/build-data.mjs';
import { withOneUlpSeries } from '../report/fixtures/one-ulp.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const reportDir = join(here, '..', 'report');
const OUT = process.env.E2E_OUT || './test-results';

const data = buildData({ archive: join(reportDir, 'fixtures', 'history', 'archive'), suites: join(here, '..', '..', 'bench', 'suites.json') });
const { data: flat, id } = withOneUlpSeries(data);
const dir = mkdtempSync(join(tmpdir(), 'g207-e2e-'));
writeFileSync(join(dir, 'data.json'), canonicalJson(flat));
const built = spawnSync(process.execPath, ['--max-old-space-size=256', join(reportDir, 'build-report.mjs'), '--data', join(dir, 'data.json'), '--out', join(dir, 'index.html')], {
  encoding: 'utf8',
  timeout: 20000,
});
const url = pathToFileURL(join(dir, 'index.html')).href;

test('207: the page with a one-ulp series builds', () => {
  expect(built.signal).toBeNull();
  expect(built.status).toBe(0);
});

test('207: the flat card shows a line inside the plot box with distinct tick labels', async ({ page }) => {
  expect(built.status).toBe(0);
  await page.goto(url);
  const card = page.locator('article[data-benchmark="' + id + '"]');
  const svg = card.locator('svg.report-chart');
  const frame = await svg.boundingBox();
  const points = card.locator('circle.report-point');
  const count = await points.count();
  expect(count).toBeGreaterThan(1);
  const ys = new Set();
  for (let i = 0; i < count; i++) {
    const box = await points.nth(i).boundingBox();
    expect(box.y).toBeGreaterThan(frame.y);
    expect(box.y + box.height).toBeLessThan(frame.y + frame.height);
    ys.add(Math.round(box.y));
  }
  expect(ys.size).toBe(1);
  const labels = await svg.locator('text.report-tick[text-anchor="end"][x="52"]').allTextContents();
  expect(labels.length).toBeGreaterThanOrEqual(2);
  expect(labels.length).toBeLessThanOrEqual(7);
  expect(new Set(labels).size).toBe(labels.length);
  await card.screenshot({ path: OUT + '/207-flat-series.png' });
});
