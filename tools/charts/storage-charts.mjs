#!/usr/bin/env node

import { readFileSync, writeFileSync, mkdirSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { renderGroupedBars } from '@spdrman/bencharts';
import { series, labelFor, betterOf } from './series.mjs';
import { loadContract, assessComparison, CONTRACT_PATH } from './comparability.mjs';

export function attachWorkCounts(document) {
  const counts = new Map();
  for (const inv of document.invariants ?? []) {
    if (inv.name !== 'tiles_produced') continue;
    counts.set(`${inv.library}\u0000${inv.scale}\u0000${inv.source}`, inv.value);
  }
  return {
    ...document,
    cells: (document.cells ?? []).map((c) => {
      const hit = counts.get(`${c.backend}\u0000${c.scale}\u0000${c.source}`);
      return hit === undefined ? c : { ...c, tiles_produced: hit };
    }),
  };
}

const slug = (s) => String(s).replace(/[^A-Za-z0-9._-]+/g, '-');

export function halfWidth(ci95, median) {
  if (Number.isFinite(ci95)) return /** @type {number} */ (ci95);
  if (!Array.isArray(ci95) || ci95.length !== 2) return null;
  const [lo, hi] = ci95;
  if (!Number.isFinite(lo) || !Number.isFinite(hi) || !Number.isFinite(median)) return null;
  const arm = Math.max(median - lo, hi - median);
  return arm > 0 ? arm : null;
}

export function medianOf(values) {
  const v = [...values].sort((a, b) => a - b);
  if (v.length === 0) return null;
  const mid = v.length >> 1;
  return v.length % 2 ? v[mid] : (v[mid - 1] + v[mid]) / 2;
}

export function unfitToRace(cell) {
  const why = [];
  if (cell.timerSaturated) why.push('timer saturated');
  if (cell.oversubscribed) why.push('oversubscribed');
  if (cell.confidence === 'low') why.push(`low confidence: ${(cell.lowConfidenceReasons ?? []).join('; ') || 'unstated'}`);
  return why;
}

export function buildStorageCharts(document, opts = {}) {
  const contract = opts.contract ?? loadContract(CONTRACT_PATH);
  const withWork = attachWorkCounts(document);
  const cells = (withWork.cells ?? []).filter((c) => c.outcome === 'ok' && Number.isFinite(c.median));

  const charts = [];
  const held = [];
  const violations = [];

  const byScenario = new Map();
  for (const c of cells) {
    if (!byScenario.has(c.scenario)) byScenario.set(c.scenario, []);
    byScenario.get(c.scenario).push(c);
  }

  for (const [scenario, members] of [...byScenario].sort((a, b) => a[0].localeCompare(b[0]))) {
    const assessment = assessComparison(members, contract, { configOf: (c) => c.cell });
    violations.push(...assessment.violations);
    const undeclared = assessment.violations.filter((v) => v.rule === 'every-scenario-is-declared');
    if (undeclared.length > 0) {
      throw new Error(`${scenario} is not declared in the comparability contract; add it with a status `
        + 'and, if it is not comparable, a reason. There is no default.');
    }
    const chartable = new Set(assessment.cells.filter((c) => c.chartable).map((c) => c.config));
    if (chartable.size === 0) {
      const first = assessment.cells[0];
      held.push({ scenario, status: first?.status ?? 'undeclared', reasons: first?.reasons ?? [] });
      continue;
    }

    const byMetric = new Map();
    for (const c of members) {
      if (!chartable.has(c.cell)) continue;
      if (!byMetric.has(c.metric)) byMetric.set(c.metric, []);
      byMetric.get(c.metric).push(c);
    }

    for (const [metric, metricCells] of [...byMetric].sort((a, b) => a[0].localeCompare(b[0]))) {
      const backends = [...new Set(metricCells.map((c) => c.backend))];
      if (backends.length < 2) {
        held.push({ scenario, metric, status: 'single-backend', reasons: [`only ${backends.join(', ')} reports it`] });
        continue;
      }
      const groups = [...new Set(metricCells.map((c) => c.cell))].sort();
      const placements = new Map();
      for (const c of metricCells) {
        const key = `${c.cell}\u0000${c.backend}`;
        if (!placements.has(key)) placements.set(key, []);
        placements.get(key).push(c);
      }
      const rows = [];
      for (const group of groups) {
        for (const backend of backends) {
          const hits = placements.get(`${group}\u0000${backend}`) ?? [];
          const fit = hits.filter((h) => unfitToRace(h).length === 0);
          if (fit.length === 0) {
            if (hits.length > 0) {
              held.push({
                scenario, metric, cell: group, backend,
                status: 'unfit-to-race',
                reasons: [...new Set(hits.flatMap(unfitToRace))],
              });
            }
            continue;
          }
          const value = medianOf(fit.map((h) => h.median));
          const row = { group, series: backend, value };
          const arm = fit.length === 1
            ? halfWidth(fit[0].ci95, fit[0].median)
            : (Math.max(...fit.map((h) => h.median)) - Math.min(...fit.map((h) => h.median))) / 2;
          if (Number.isFinite(arm) && arm > 0) row.error = arm;
          rows.push(row);
        }
      }
      if (rows.length === 0) continue;
      const sample = metricCells[0];
      charts.push({
        filename: `storage_${slug(scenario)}_${slug(metric)}.svg`,
        scenario,
        metric,
        svg: renderGroupedBars(rows, {
          series,
          title: `${labelFor(metric)} · ${scenario}`,
          unit: sample.unit,
          better: betterOf(sample.direction),
          errorLabel: '95% CI or placement spread',
        }),
      });
    }
  }

  return { charts, held, violations };
}

export function chartsFromArchive(suiteDir, opts = {}) {
  const indexPath = join(suiteDir, 'index.json');
  const rows = existsSync(indexPath) ? JSON.parse(readFileSync(indexPath, 'utf8')) : [];
  const newest = rows
    .filter((r) => typeof r.file === 'string' && typeof r.startedAt === 'string')
    .sort((a, b) => (a.startedAt < b.startedAt ? 1 : a.startedAt > b.startedAt ? -1 : 0))[0];
  if (!newest) throw new Error(`${suiteDir}: the index lists no document to draw`);
  const document = JSON.parse(readFileSync(join(suiteDir, newest.file), 'utf8'));
  return { ...buildStorageCharts(document, opts), file: newest.file };
}

if (process.argv[1] && import.meta.url === `file://${process.argv[1]}`) {
  const archiveArg = process.argv.find((a) => a.startsWith('--archive='));
  const archiveDir = archiveArg ? archiveArg.split('=').slice(1).join('=') : null;
  const files = process.argv.slice(2).filter((a) => !a.startsWith('-'));
  const outArg = process.argv.find((a) => a.startsWith('--out-dir='));
  const outDir = outArg ? outArg.split('=').slice(1).join('=') : 'report/storage';
  let failed = 0;
  const sources = archiveDir
    ? [{ name: join(archiveDir, 'index.json'), build: () => chartsFromArchive(archiveDir) }]
    : files.map((file) => ({ name: file, build: () => buildStorageCharts(JSON.parse(readFileSync(file, 'utf8'))) }));
  for (const { name: file, build } of sources) {
    const { charts, held, violations } = build();
    mkdirSync(outDir, { recursive: true });
    for (const { filename, svg } of charts) writeFileSync(join(outDir, filename), svg);
    console.log(`${file}: ${charts.length} charts written to ${outDir}`);
    for (const h of held) {
      console.log(`  held out  ${h.scenario}${h.metric ? `.${h.metric}` : ''}  ${h.status}  ${h.reasons.join(', ')}`);
    }
    for (const v of violations) {
      console.error(`  FAIL ${v.rule} ${v.message}`);
      failed++;
    }
  }
  process.exit(failed > 0 ? 1 : 0);
}
