import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { rankCss, rankScript, rankSection } from './ranking.mjs';
import { themeBoot, themeSwitch } from './theme-page.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const theme = JSON.parse(readFileSync(join(here, 'theme.json'), 'utf8'));

const esc = (value) =>
  String(value).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
const kebab = (name) => name.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase());
const short = (n) => String(Number(n.toPrecision(4)));
const day = (iso) => iso.slice(0, 10);
const taken = (v) => typeof v === 'number' && Number.isFinite(v);

const tokens = (scheme) =>
  Object.entries({ ...theme[scheme].surfaces, ...theme[scheme].roles })
    .map(([name, value]) => '--report-' + kebab(name) + ':' + value)
    .join(';');

const css = [
  ':root{color-scheme:light dark;' + tokens('light') + '}',
  '@media (prefers-color-scheme:dark){:root:not([data-theme=light]){' + tokens('dark') + '}}',
  ':root[data-theme=dark]{color-scheme:dark;' + tokens('dark') + '}',
  ':root[data-theme=light]{color-scheme:light;' + tokens('light') + '}',
  '[hidden]{display:none!important}',
  '*{box-sizing:border-box}',
  'body{margin:0;background:var(--report-page);color:var(--report-text);font:15px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif}',
  'main{max-width:1200px;margin:0 auto;padding:24px 16px 64px}',
  'a{color:var(--report-link)}',
  'h1{font-size:28px;margin:0 0 8px}',
  'h2{font-size:20px;margin:32px 0 12px}',
  '.report-hero p{max-width:70ch;margin:0 0 8px;color:var(--report-muted)}',
  '.report-meta{display:flex;flex-wrap:wrap;gap:8px 24px;margin:16px 0;padding:12px 16px;background:var(--report-card);border:1px solid var(--report-border);border-radius:8px}',
  '.report-meta div{min-width:120px}',
  '.report-meta dt{font-size:12px;color:var(--report-muted)}',
  '.report-meta dd{margin:0;font-weight:600;overflow-wrap:anywhere}',
  '.report-shell{display:flex;flex-wrap:wrap;gap:12px 24px;align-items:center;margin:16px 0}',
  '.report-group{display:flex;flex-wrap:wrap;gap:6px;align-items:center}',
  '.report-group-name{font-size:12px;color:var(--report-muted);margin-right:4px}',
  'button,select{font:inherit;color:var(--report-text);background:var(--report-card);border:1px solid var(--report-border);border-radius:6px;padding:4px 10px;cursor:pointer}',
  'button[aria-pressed=true]{border-color:var(--report-link);color:var(--report-link);font-weight:600}',
  'button:focus,select:focus,circle:focus{outline:3px solid var(--report-link);outline-offset:2px}',
  '.report-legend{display:flex;flex-wrap:wrap;gap:6px 16px;margin:0 0 8px;padding:0;list-style:none;font-size:13px;color:var(--report-muted)}',
  '.report-grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(520px,1fr));gap:16px}',
  '.report-card{background:var(--report-card);border:1px solid var(--report-border);border-radius:8px;padding:12px 16px}',
  '.report-card h3{font-size:16px;margin:0}',
  '.report-card .report-sub{margin:0 0 8px;font-size:13px;color:var(--report-muted)}',
  '.report-chip,.report-key{display:inline-block;padding:2px 10px;border-radius:999px;border:1px solid currentColor;font-size:13px;font-weight:600}',
  '.report-chip--regressed,.report-chip--changed,.report-key--regressed{color:var(--report-regressed)}',
  '.report-chip--improved,.report-key--improved{color:var(--report-improved)}',
  '.report-chip--within-noise,.report-key--within-noise,.report-chip--none,.report-chip--not-comparable,.report-chip--not-taken,.report-key--not-comparable,.report-key--not-taken{color:var(--report-within-noise)}',
  '.report-chip--unarmed,.report-key--unarmed{color:var(--report-unarmed)}',
  '.report-chart{width:100%;height:auto;display:block;margin-top:8px}',
  '.report-axis{stroke:var(--report-border);stroke-width:1}',
  '.report-grid-line{stroke:var(--report-border);stroke-width:1;stroke-opacity:.35}',
  '.report-tick{fill:var(--report-muted);font-size:11px}',
  '.report-line{fill:none;stroke:var(--report-series1);stroke-width:2}',
  '.report-line--p95{stroke:var(--report-series3);stroke-dasharray:5 3}',
  '.report-line--arm{stroke:var(--report-series2);stroke-dasharray:1 4;stroke-linecap:round}',
  '.report-arms{margin:4px 0 0;font-size:13px;color:var(--report-muted)}',
  '.report-point{fill:var(--report-series1);stroke:var(--report-card);stroke-width:1.5;cursor:pointer}',
  '.report-point--regressed{fill:var(--report-regressed)}',
  '.report-point--improved{fill:var(--report-improved)}',
  '.report-band{fill:var(--report-series2);fill-opacity:.25;stroke:var(--report-series2);stroke-width:1}',
  '.report-baseline-mark{fill:var(--report-baseline);stroke:var(--report-card)}',
  '.report-era-rule{stroke:var(--report-series4);stroke-width:1.5;stroke-dasharray:2 3}',
  '.report-not-taken rect{fill:var(--report-card);stroke:var(--report-unarmed);stroke-width:1.5;stroke-dasharray:4 2}',
  '.report-not-taken text{fill:var(--report-unarmed);font-size:11px;text-anchor:middle}',
  'table{width:100%;border-collapse:collapse;font-size:13px}',
  'th,td{text-align:left;padding:6px 8px;border-bottom:1px solid var(--report-border);overflow-wrap:anywhere;vertical-align:top}',
  '.report-table-wrap{overflow-x:auto}',
  '.report-refused td{color:var(--report-unarmed)}',
  rankCss,
].join('\n');

const niceStep = (range) => {
  const raw = range / 4;
  const magnitude = 10 ** Math.floor(Math.log10(raw));
  return ([1, 2, 5, 10].find((m) => m * magnitude >= raw) ?? 10) * magnitude;
};

const catmullRom = (pts) => {
  let d = 'M' + pts[0][0].toFixed(2) + ' ' + pts[0][1].toFixed(2);
  for (let i = 0; i < pts.length - 1; i++) {
    const p0 = pts[i - 1] ?? pts[i];
    const p1 = pts[i];
    const p2 = pts[i + 1];
    const p3 = pts[i + 2] ?? p2;
    const c1 = [p1[0] + (p2[0] - p0[0]) / 6, p1[1] + (p2[1] - p0[1]) / 6];
    const c2 = [p2[0] - (p3[0] - p1[0]) / 6, p2[1] - (p3[1] - p1[1]) / 6];
    d += 'C' + c1.map((n) => n.toFixed(2)).join(' ') + ' ' + c2.map((n) => n.toFixed(2)).join(' ') + ' ' + p2.map((n) => n.toFixed(2)).join(' ');
  }
  return d;
};

const WORDS = {
  regressed: 'regressed',
  improved: 'improved',
  changed: 'changed',
  'within-noise': 'within noise',
  unarmed: 'unarmed',
  'not-comparable': 'not comparable',
  'not-taken': 'not taken',
};

const chipOf = (comparison, attrs) => {
  const key = comparison.label;
  let text = WORDS[key];
  if (key !== 'not-comparable' && key !== 'not-taken') {
    const sign = comparison.delta < 0 ? '-' : '+';
    text += ' ' + sign + (comparison.deltaPct !== null ? (Math.abs(comparison.deltaPct) * 100).toFixed(1) + '%' : short(Math.abs(comparison.delta)));
  }
  return '<span class="report-chip report-chip--' + key + '" ' + attrs + '>' + esc(text) + '</span>';
};

const emptyChip = (text, attrs) => '<span class="report-chip report-chip--none" ' + attrs + '>' + esc(text) + '</span>';

function chart(suite, benchmark, sibling, peers) {
  const W = 480;
  const H = 210;
  const left = 58;
  const right = 14;
  const top = 14;
  const bottom = 30;
  const n = benchmark.points.length;
  const values = benchmark.points.map((p) => p.value).filter(taken);
  const sideValues = [sibling, ...peers].filter(Boolean).flatMap((s) => s.points.map((p) => p.value).filter(taken));
  const all = [...values, ...sideValues];
  let lo = Math.min(...all);
  let hi = Math.max(...all);
  if (!Number.isFinite(lo)) {
    lo = 0;
    hi = 1;
  }
  if (hi - lo <= Math.abs(hi) * 1e-9) {
    const pad = Math.abs(lo) * 0.1 || 1;
    lo -= pad;
    hi += pad;
  }
  const step = niceStep(hi - lo);
  const yLo = Math.floor(lo / step) * step;
  const yHi = Math.ceil(hi / step) * step;
  const x = (i) => (n === 1 ? (left + W - right) / 2 : left + (i * (W - left - right)) / (n - 1));
  const y = (v) => top + ((yHi - v) / (yHi - yLo)) * (H - top - bottom);
  const runOf = new Map(suite.runs.map((r) => [r.runId, r]));
  let svg = '<svg class="report-chart" viewBox="0 0 ' + W + ' ' + H + '" role="img" aria-label="' + esc(benchmark.metric + ' over ' + n + ' runs') + '">';
  const ticks = Math.round((yHi - yLo) / step);
  for (let i = 0; i <= ticks; i++) {
    const tick = Number((yLo + i * step).toPrecision(12));
    svg += '<line class="report-grid-line" x1="' + left + '" x2="' + (W - right) + '" y1="' + y(tick).toFixed(2) + '" y2="' + y(tick).toFixed(2) + '"/>';
    svg += '<text class="report-tick" x="' + (left - 6) + '" y="' + (y(tick) + 4).toFixed(2) + '" text-anchor="end">' + esc(short(tick)) + '</text>';
  }
  svg += '<line class="report-axis" x1="' + left + '" x2="' + (W - right) + '" y1="' + (H - bottom) + '" y2="' + (H - bottom) + '"/>';
  const firstRun = runOf.get(benchmark.points[0].runId);
  const lastRun = runOf.get(benchmark.points[n - 1].runId);
  if (firstRun) svg += '<text class="report-tick" x="' + left + '" y="' + (H - 8) + '">' + esc(day(firstRun.startedAt)) + '</text>';
  if (lastRun && n > 1) svg += '<text class="report-tick" x="' + (W - right) + '" y="' + (H - 8) + '" text-anchor="end">' + esc(day(lastRun.startedAt)) + '</text>';
  for (let i = 1; i < n; i++) {
    if (benchmark.points[i].era !== benchmark.points[i - 1].era) {
      const xm = ((x(i - 1) + x(i)) / 2).toFixed(2);
      svg += '<line class="report-era-rule" x1="' + xm + '" x2="' + xm + '" y1="' + top + '" y2="' + (H - bottom) + '"><title>era change: host, fixture digest or protocol differs</title></line>';
    }
  }
  const last = benchmark.points[n - 1];
  const prior = last.vsPrevious && benchmark.points.find((p) => p.runId === last.vsPrevious.against);
  if (prior && taken(prior.value) && typeof last.vsPrevious.threshold === 'number' && last.vsPrevious.threshold > 0) {
    const half = prior.value * last.vsPrevious.threshold;
    svg += '<rect class="report-band" x="' + (x(n - 1) - 9).toFixed(2) + '" width="18" y="' + y(prior.value + half).toFixed(2) + '" height="' + (y(prior.value - half) - y(prior.value + half)).toFixed(2) + '"><title>armed line: plus or minus ' + esc((last.vsPrevious.threshold * 100).toFixed(1)) + '% around the previous value</title></rect>';
  }
  const segments = (series) => {
    const out = [];
    let current = [];
    series.points.forEach((p, i) => {
      if (taken(p.value)) current.push([x(i), y(p.value)]);
      else if (current.length > 0) {
        out.push(current);
        current = [];
      }
    });
    if (current.length > 0) out.push(current);
    return out.filter((s) => s.length > 1);
  };
  if (sibling) for (const s of segments(sibling)) svg += '<path class="report-line report-line--p95" d="' + catmullRom(s) + '"><title>' + esc(sibling.metric) + '</title></path>';
  for (const peer of peers) for (const s of segments(peer)) svg += '<path class="report-line report-line--arm" d="' + catmullRom(s) + '"><title>' + esc('arm ' + peer.arm) + '</title></path>';
  for (const s of segments(benchmark)) svg += '<path class="report-line" d="' + catmullRom(s) + '"/>';
  benchmark.points.forEach((p, i) => {
    const run = runOf.get(p.runId);
    const px = x(i).toFixed(2);
    if (suite.baselines.includes(p.runId)) {
      const by = H - bottom;
      svg += '<path class="report-baseline-mark" d="M' + px + ' ' + (by - 7) + 'L' + (x(i) + 6).toFixed(2) + ' ' + by + 'L' + px + ' ' + (by + 7) + 'L' + (x(i) - 6).toFixed(2) + ' ' + by + 'Z"><title>baseline run</title></path>';
    }
    if (!taken(p.value)) {
      const lines = [];
      for (const word of (p.reason ?? 'no row in this run').split(' ')) {
        if (lines.length > 0 && (lines.at(-1) + ' ' + word).length <= 36) lines[lines.length - 1] += ' ' + word;
        else lines.push(word);
      }
      const shown = lines.slice(0, 3).map((line, k, all) => (k === all.length - 1 && lines.length > 3 ? line + '...' : k < all.length - 1 ? line + ' ' : line));
      const half = p.reason === null ? 52 : 116;
      const boxH = shown.length * 14 + 10;
      const bx = Math.min(Math.max(x(i), left + half), W - right - half);
      const mid = (top + H - bottom) / 2;
      svg +=
        '<g class="report-not-taken"><title>' + esc(p.runId + (p.reason === null ? '' : '\n' + p.reason)) + '</title><rect x="' + (bx - half).toFixed(2) + '" y="' + (mid - boxH / 2).toFixed(2) + '" width="' + half * 2 + '" height="' + boxH + '" rx="4"/><text x="' + bx.toFixed(2) + '" y="' + (mid - boxH / 2 + 17).toFixed(2) + '">' +
        shown.map((line, k) => '<tspan x="' + bx.toFixed(2) + '" dy="' + (k === 0 ? 0 : 14) + '">' + esc(line) + '</tspan>').join('') +
        '</text></g>';
      return;
    }
    const verdict = p.vsPrevious ? p.vsPrevious.verdict : 'none';
    const tip = [
      p.runId,
      'commit ' + (run ? run.provenance.commit.slice(0, 8) : '?'),
      'host ' + (run ? run.provenance.hostName : '?'),
      'load ' + (p.quiet ? 'quiet' : 'not quiet'),
      short(p.value) + ' ' + benchmark.unit,
    ].join('\n');
    svg += '<circle class="report-point report-point--' + verdict + '" data-run="' + esc(p.runId) + '" cx="' + px + '" cy="' + y(p.value).toFixed(2) + '" r="5" tabindex="0"><title>' + esc(tip) + '</title></circle>';
  });
  return svg + '</svg>';
}

function card(suite, benchmark, benchmarks) {
  const name = benchmark.metric.includes('/') ? benchmark.metric.split('/')[1] : benchmark.metric;
  const sibling = name.endsWith('_p50_ms') ? benchmarks.find((b) => b.id === benchmark.id.replace('_p50_ms', '_p95_ms')) : null;
  const rest = (b) => JSON.stringify({ ...b.cell, arm: undefined });
  const peers = benchmark.arm === null ? [] : benchmarks.filter((o) => o !== benchmark && o.arm !== null && o.metric === benchmark.metric && rest(o) === rest(benchmark));
  const n = benchmark.points.length;
  const lastIndex = n - 1;
  let chips = '';
  benchmark.points.forEach((p, i) => {
    const latest = i === lastIndex;
    const refs = [['previous', p.vsPrevious], ...suite.baselines.map((id) => [id, p.vsBaselines[id]])];
    chips += '<span class="report-chips" data-run="' + esc(p.runId) + '">';
    for (const [ref, comparison] of refs) {
      const attrs = (latest ? 'data-latest="true" ' : '') + 'data-ref="' + esc(ref) + '"' + (latest && ref === 'previous' ? '' : ' hidden');
      if (comparison) chips += chipOf(comparison, attrs);
      else if (ref === 'previous') chips += emptyChip(n === 1 ? 'one run, no trend yet' : 'first run, nothing earlier', attrs);
      else chips += emptyChip('no comparison for this baseline', attrs);
    }
    chips += '</span>';
  });
  const lastPoint = benchmark.points[lastIndex];
  const direction = { lower: 'lower is better', higher: 'higher is better', exact: 'any change is a change' }[benchmark.direction];
  return (
    '<article class="report-card" id="card-' + esc(benchmark.id) + '" data-benchmark="' + esc(benchmark.id) + '" data-suite="' + esc(suite.id) + '" data-fixture="' + esc(benchmark.fixture ?? '') + '" data-kind="' + esc(benchmark.kind) + '" data-arm="' + esc(benchmark.arm ?? '') + '" data-verdict="' + esc(lastPoint.vsPrevious ? lastPoint.vsPrevious.verdict : 'none') + '">' +
    '<h3>' + esc(name) + '</h3>' +
    '<p class="report-sub">' + esc((benchmark.fixture ?? 'no fixture') + (benchmark.arm === null ? '' : ' · arm ' + benchmark.arm) + ' · ' + benchmark.unit + ' · ' + direction + ' · ' + n + (n === 1 ? ' run' : ' runs')) + '</p>' +
    '<div class="report-chips-row">' + chips + '<span class="report-chip report-chip--none" data-fallback hidden>no comparison for this selection</span></div>' +
    chart(suite, benchmark, sibling, peers) +
    (peers.length === 0 ? '' : '<p class="report-arms">Lines: ' + [benchmark.arm + ' (solid, this card)', ...peers.map((o) => o.arm + ' (dotted)')].map(esc).join(', ') + '</p>') +
    '</article>'
  );
}

const runRow = (suite, run) => {
  const p = run.provenance;
  return (
    '<tr class="report-run" data-run-id="' + esc(run.runId) + '" data-role="' + esc(run.role) + '">' +
    [suite.id, run.runId, run.role, run.startedAt, p.hostName, p.arch, p.commit.slice(0, 12), p.toolchain.rustc, p.harness.version, p.fixtures.map((f) => f.digest).join(' '), run.quiet ? 'quiet' : 'not quiet']
      .map((cell) => '<td>' + esc(cell) + '</td>')
      .join('') +
    '</tr>'
  );
};

const refusedRow = (suite, r) =>
  '<tr class="report-refused" data-run-id="' + esc(r.id) + '" data-role="refused">' +
  [suite.id, r.id, 'refused', r.startedAt, r.hostName, '', '', '', '', '', r.class + ': ' + r.reason].map((cell) => '<td>' + esc(cell) + '</td>').join('') +
  '</tr>';

const script = String.raw`(function(){
var doc=document,root=doc.documentElement;
function all(s,c){return Array.prototype.slice.call((c||doc).querySelectorAll(s));}
var picked={suite:[],fixture:[],kind:[],arm:[],role:[]};
function applyFilters(){
all('article.report-card').forEach(function(card){
card.hidden=!['suite','fixture','kind','arm'].every(function(g){return !picked[g].length||picked[g].indexOf(card.getAttribute('data-'+g))>-1;});
});
all('tr.report-run,tr.report-refused').forEach(function(row){
row.hidden=picked.role.length>0&&picked.role.indexOf(row.getAttribute('data-role'))<0;
});
all('section.report-suite').forEach(function(s){
s.hidden=!all('article.report-card',s).some(function(c){return !c.hidden;});
});
}
all('button.report-filter').forEach(function(b){
b.addEventListener('click',function(){
var g=b.getAttribute('data-group'),v=b.getAttribute('data-value'),i=picked[g].indexOf(v);
if(i>-1){picked[g].splice(i,1);}else{picked[g].push(v);}
b.setAttribute('aria-pressed',i>-1?'false':'true');
applyFilters();
});
});
function applyChips(){
var run=doc.getElementById('report-run').value,ref=doc.getElementById('report-ref').value;
all('article.report-card').forEach(function(card){
var shown=0;
all('.report-chip[data-ref]',card).forEach(function(chip){
var group=chip.parentNode;
var inRun=run===''?chip.hasAttribute('data-latest'):group.getAttribute('data-run')===run;
var on=inRun&&chip.getAttribute('data-ref')===ref;
chip.hidden=!on;
if(on){shown++;}
});
card.querySelector('[data-fallback]').hidden=shown>0;
});
}
doc.getElementById('report-run').addEventListener('change',applyChips);
doc.getElementById('report-ref').addEventListener('change',applyChips);
})();`;

const verdictKeys = ['regressed', 'improved', 'changed', 'within-noise', 'unarmed', 'not-comparable', 'not-taken'];
const verdictMeaning = {
  regressed: 'moved the wrong way past the armed line',
  improved: 'moved the right way past the armed line',
  changed: 'an exact metric moved, either way',
  'within-noise': 'inside the armed line',
  unarmed: 'delta shown, no flag: the metric has no armed line yet',
  'not-comparable': 'host, fixture digest or protocol differs between the two runs',
  'not-taken': 'a run without a row for this cell',
};

export function renderReport({ dataText }) {
  const data = JSON.parse(dataText);
  const allRuns = data.suites.flatMap((suite) => suite.runs.map((run) => ({ suite, run })));
  const newest = allRuns.reduce((a, b) => (b.run.startedAt > a.run.startedAt ? b : a));
  const np = newest.run.provenance;
  const meta = [
    ['Latest run', newest.run.runId],
    ['Host', np.hostName],
    ['Arch', np.arch],
    ['Commit', np.commit.slice(0, 12)],
    ['Toolchain', np.toolchain.rustc],
    ['Harness', np.harness.name + ' ' + np.harness.version],
    ['Source', 'data.json'],
  ];
  const benchmarks = data.suites.flatMap((s) => s.benchmarks);
  const unique = (list) => [...new Set(list)].sort();
  const groups = [
    ['suite', unique(data.suites.map((s) => s.id))],
    ['fixture', unique(benchmarks.map((b) => b.fixture).filter(Boolean))],
    ['kind', unique(benchmarks.map((b) => b.kind))],
    ...(benchmarks.some((b) => b.arm !== null) ? [['arm', unique(benchmarks.map((b) => b.arm).filter(Boolean))]] : []),
    ['role', unique(allRuns.map(({ run }) => run.role))],
  ];
  const runOptions = allRuns
    .slice()
    .sort((a, b) => (a.run.startedAt === b.run.startedAt ? a.run.runId.localeCompare(b.run.runId) : b.run.startedAt.localeCompare(a.run.startedAt)))
    .map(({ suite, run }) => '<option value="' + esc(run.runId) + '">' + esc(day(run.startedAt) + ' ' + suite.id + ' ' + run.role) + '</option>')
    .join('');
  const baselineOptions = data.suites
    .flatMap((suite) => suite.baselines.map((id) => '<option value="' + esc(id) + '">' + esc('baseline of ' + suite.id) + '</option>'))
    .join('');
  const suites = data.suites
    .map(
      (suite) =>
        '<section class="report-suite" data-suite="' + esc(suite.id) + '"><h2>' + esc(suite.id) + '</h2><div class="report-grid">' +
        suite.benchmarks.map((b) => card(suite, b, suite.benchmarks)).join('') +
        '</div></section>',
    )
    .join('');
  const header = ['Suite', 'Run', 'Role', 'Started', 'Host', 'Arch', 'Commit', 'Toolchain', 'Harness', 'Fixture digests', 'Load or reason'];
  const rows =
    allRuns
      .slice()
      .sort((a, b) => (a.run.startedAt === b.run.startedAt ? a.run.runId.localeCompare(b.run.runId) : b.run.startedAt.localeCompare(a.run.startedAt)))
      .map(({ suite, run }) => runRow(suite, run))
      .join('') + data.suites.flatMap((suite) => suite.refused.map((r) => refusedRow(suite, r))).join('');
  return (
    '<!doctype html>\n<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>libviprs benchmarks over time</title><style>' +
    css +
    '</style><script>' + themeBoot + '</script></head><body><main>' +
    '<header class="report-hero"><h1>libviprs benchmarks over time</h1>' +
    '<p>Every benchmark in the store, one card per fixture and metric, one point per archived run. A card says regressed or improved only when the move crosses the line that metric armed in the noise rules, in the direction that metric counts as worse. An unarmed metric shows its delta and no flag.</p>' +
    '<p>Each chip compares the latest run with the previous run in the same era, or with a baseline you pick. The dashed rule marks an era change, the diamond a baseline run, the green band the armed line around the previous value.</p></header>' +
    '<dl class="report-meta">' + meta.map(([k, v]) => '<div><dt>' + esc(k) + '</dt><dd>' + esc(v) + '</dd></div>').join('') + '</dl>' +
    rankSection(data) +
    '<div class="report-shell">' +
    groups.map(([g, values]) => '<div class="report-group" role="group" aria-label="' + esc(g) + '"><span class="report-group-name">' + esc(g) + '</span>' + values.map((v) => '<button type="button" class="report-filter" data-group="' + g + '" data-value="' + esc(v) + '" aria-pressed="false">' + esc(v) + '</button>').join('') + '</div>').join('') +
    '<label class="report-group"><span class="report-group-name">run</span><select id="report-run"><option value="">latest in each suite</option>' + runOptions + '</select></label>' +
    '<label class="report-group"><span class="report-group-name">compare against</span><select id="report-ref"><option value="previous">previous run</option>' + baselineOptions + '</select></label>' +
    '<button type="button" id="report-theme">Theme</button></div>' +
    '<ul class="report-legend">' + verdictKeys.map((k) => '<li><span class="report-key report-key--' + k + '">' + esc(WORDS[k]) + '</span> ' + esc(verdictMeaning[k]) + '</li>').join('') + '</ul>' +
    suites +
    '<h2>Runs</h2><div class="report-table-wrap"><table class="report-runs"><thead><tr>' + header.map((h) => '<th scope="col">' + esc(h) + '</th>').join('') + '</tr></thead><tbody>' + rows + '</tbody></table></div>' +
    '</main><script type="application/json" id="report-data">' + dataText.replaceAll('</', '<\\/') + '</script><script>' + script + '</script><script>' + themeSwitch + '</script><script>' + rankScript + '</script></body></html>\n'
  );
}

export function buildReport({ data, out }) {
  const dataText = readFileSync(data, 'utf8');
  mkdirSync(dirname(resolve(out)), { recursive: true });
  writeFileSync(out, renderReport({ dataText }));
  if (resolve(data) !== resolve(join(dirname(out), 'data.json'))) copyFileSync(data, join(dirname(out), 'data.json'));
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const argv = process.argv.slice(2);
  const flag = (name, fallback) => {
    const i = argv.indexOf('--' + name);
    return i === -1 ? fallback : argv[i + 1];
  };
  try {
    buildReport({ data: flag('data', 'report/data.json'), out: flag('out', 'report/index.html') });
  } catch (error) {
    console.error('refused: ' + error.message);
    process.exit(1);
  }
}
