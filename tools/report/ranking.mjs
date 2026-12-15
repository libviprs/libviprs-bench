export function parseRankFragment(hash) {
  const params = new URLSearchParams(String(hash).replace(/^#/, ''));
  return {
    run: params.get('run') ?? '',
    vs: params.get('vs') === 'baseline' ? 'baseline' : 'previous',
    baseline: params.get('baseline') ?? '',
    sort: params.get('sort') === 'noise' ? 'noise' : 'percent',
  };
}

export function formatRankFragment(sel) {
  return '#' + new URLSearchParams([['run', sel.run], ['vs', sel.vs], ['baseline', sel.baseline], ['sort', sel.sort]]).toString();
}

export function rankView(data, sel) {
  const owner = sel.run === '' ? null : data.suites.find((suite) => suite.runs.some((run) => run.runId === sel.run));
  const rows = [];
  const under = [];
  const tiles = { regressed: 0, changed: 0, improved: 0, 'within-noise': 0, unarmed: 0, 'not-comparable': 0, 'not-taken': 0 };
  for (const suite of owner ? [owner] : data.suites) {
    const index = owner ? suite.runs.findIndex((run) => run.runId === sel.run) : suite.runs.length - 1;
    const baselineId = suite.baselines.includes(sel.baseline) ? sel.baseline : suite.baselines.at(-1);
    for (const benchmark of suite.benchmarks) {
      const point = benchmark.points[index];
      const comparison = sel.vs === 'baseline' ? (baselineId ? point.vsBaselines[baselineId] : null) : point.vsPrevious;
      if (!comparison) continue;
      tiles[comparison.label] += 1;
      const entry = {
        benchmarkId: benchmark.id,
        suite: suite.id,
        runId: point.runId,
        against: comparison.against,
        label: comparison.label,
        verdict: comparison.verdict,
        delta: comparison.delta,
        deltaPct: comparison.deltaPct,
      };
      if (comparison.verdict === 'unarmed' || comparison.verdict === 'not-comparable' || comparison.verdict === 'not-taken') {
        under.push(entry);
        continue;
      }
      const multiples = comparison.timesNoise === null ? 0 : (comparison.gain < 0 ? -1 : 1) * Math.abs(comparison.timesNoise);
      rows.push({
        ...entry,
        gain: comparison.gain,
        timesNoise: comparison.timesNoise,
        flagged: comparison.verdict === 'improved' || comparison.verdict === 'regressed',
        side: comparison.gain >= 0 ? 'gain' : 'loss',
        key: sel.sort === 'noise' ? multiples : comparison.gain,
      });
    }
  }
  rows.sort(
    (a, b) =>
      (a.side === b.side ? 0 : a.side === 'gain' ? -1 : 1) ||
      (a.side === 'gain' ? Number(b.flagged) - Number(a.flagged) : Number(a.flagged) - Number(b.flagged)) ||
      b.key - a.key ||
      a.benchmarkId.localeCompare(b.benchmarkId),
  );
  under.sort((a, b) => a.label.localeCompare(b.label) || a.benchmarkId.localeCompare(b.benchmarkId));
  const widest = Math.max(0, ...rows.map((row) => Math.abs(row.key)));
  for (const row of rows) row.width = widest === 0 ? 0 : Number(((Math.abs(row.key) / widest) * 50).toFixed(2));
  return { sel, rows, under, tiles };
}

export function rankHtml(view) {
  const esc = (value) =>
    String(value).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
  const words = { 'within-noise': 'within noise', 'not-comparable': 'not comparable', 'not-taken': 'not taken' };
  const word = (label) => words[label] ?? label;
  const signed = (n, text) => (n < 0 ? '-' : '+') + text;
  const move = (entry) => {
    if (entry.deltaPct !== null && entry.deltaPct !== undefined) return signed(entry.delta, (Math.abs(entry.deltaPct) * 100).toFixed(1) + '%');
    if (entry.delta !== null && entry.delta !== undefined) return signed(entry.delta, String(Number(Math.abs(entry.delta).toPrecision(4))));
    return '';
  };
  const link = (entry) => '<a class="rank-name" href="#card-' + esc(entry.benchmarkId) + '">' + esc(entry.benchmarkId) + '</a>';
  const chip = (entry) => '<span class="rank-label report-chip report-chip--' + esc(entry.label) + '">' + esc(word(entry.label)) + '</span>';
  const tileNames = Object.keys(view.tiles);
  let html = '<ul class="rank-tiles">';
  for (const name of tileNames) {
    html += '<li class="rank-tile" data-tile="' + name + '"><span class="rank-count">' + view.tiles[name] + '</span><span class="rank-tile-name">' + esc(word(name)) + '</span></li>';
  }
  html += '</ul><ol class="rank-list">';
  for (const row of view.rows) {
    const noise = row.timesNoise === null ? 'no spread' : Math.abs(row.timesNoise).toFixed(1) + 'x noise';
    html +=
      '<li class="rank-row" data-benchmark="' + esc(row.benchmarkId) + '" data-run="' + esc(row.runId) + '" data-side="' + row.side + '" data-label="' + esc(row.label) + '" data-flagged="' + row.flagged + '">' +
      link(row) +
      '<span class="rank-track"><span class="rank-bar rank-bar--' + row.side + ' rank-bar--' + esc(row.label) + '" style="width:' + row.width + '%"></span></span>' +
      chip(row) +
      '<span class="rank-value">' + esc(signed(row.gain, (Math.abs(row.gain) * 100).toFixed(1) + '%') + (row.side === 'gain' ? ' better' : ' worse') + ', ' + noise) + '</span></li>';
  }
  html += '</ol>';
  if (view.rows.length === 0) html += '<p class="rank-empty">nothing to rank for this selection</p>';
  html += '<h3 class="rank-under-title">Not ranked</h3><ul class="rank-under">';
  for (const entry of view.under) {
    html +=
      '<li class="rank-row" data-benchmark="' + esc(entry.benchmarkId) + '" data-run="' + esc(entry.runId) + '" data-label="' + esc(entry.label) + '">' +
      link(entry) + chip(entry) + '<span class="rank-value">' + esc(move(entry)) + '</span></li>';
  }
  return html + '</ul>';
}

const esc = (value) =>
  String(value).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
const day = (iso) => iso.slice(0, 10);

export const rankCss = [
  '.rank-tiles{display:flex;flex-wrap:wrap;gap:8px;margin:0 0 16px;padding:0;list-style:none}',
  '.rank-tile{min-width:110px;padding:8px 14px;background:var(--report-card);border:1px solid var(--report-border);border-radius:8px}',
  '.rank-count{display:block;font-size:24px;font-weight:700;line-height:1.1}',
  '.rank-tile-name{font-size:13px;color:var(--report-muted)}',
  '.rank-tile[data-tile=regressed] .rank-count,.rank-tile[data-tile=changed] .rank-count{color:var(--report-regressed)}',
  '.rank-tile[data-tile=improved] .rank-count{color:var(--report-improved)}',
  '.rank-tile[data-tile=unarmed] .rank-count{color:var(--report-unarmed)}',
  '.rank-controls{display:flex;flex-wrap:wrap;gap:12px 24px;align-items:center;margin:0 0 12px}',
  '.rank-list,.rank-under{margin:0;padding:0;list-style:none}',
  '.rank-row{display:grid;grid-template-columns:minmax(200px,2fr) minmax(160px,3fr) 120px minmax(160px,1.4fr);gap:8px;align-items:center;padding:4px 0;border-bottom:1px solid var(--report-border)}',
  '.rank-under .rank-row{grid-template-columns:minmax(200px,2fr) 120px minmax(80px,1fr)}',
  '.rank-name{overflow-wrap:anywhere}',
  '.rank-track{position:relative;display:block;height:18px}',
  '.rank-track:before{content:"";position:absolute;left:50%;top:0;bottom:0;width:2px;background:var(--report-border)}',
  '.rank-bar{position:absolute;top:2px;bottom:2px}',
  '.rank-bar--gain{left:50%}',
  '.rank-bar--loss{right:50%}',
  '.rank-bar--improved{background:var(--report-improved)}',
  '.rank-bar--regressed,.rank-bar--changed{background:var(--report-regressed)}',
  '.rank-bar--within-noise{background:var(--report-within-noise)}',
  '.rank-label{justify-self:start}',
  '.rank-value{font-size:13px;color:var(--report-muted)}',
  '.rank-under-title,.rank-block h3,.rank-block h4{font-size:15px;margin:16px 0 8px}',
].join('\n');

const optionsOf = (data) => {
  const runs = data.suites
    .flatMap((suite) => suite.runs.map((run) => ({ suite, run })))
    .sort((a, b) => (a.run.startedAt === b.run.startedAt ? a.run.runId.localeCompare(b.run.runId) : b.run.startedAt.localeCompare(a.run.startedAt)));
  const runOptions = runs.map(({ suite, run }) => '<option value="' + esc(run.runId) + '">' + esc(day(run.startedAt) + ' ' + suite.id + ' ' + run.role) + '</option>').join('');
  const baselineOptions = data.suites
    .flatMap((suite) => suite.baselines.map((id) => ({ suite, id, run: suite.runs.find((run) => run.runId === id) })))
    .filter(({ run }) => run)
    .map(({ suite, id, run }) => '<option value="' + esc(id) + '">' + esc('baseline of ' + suite.id + ' ' + day(run.startedAt)) + '</option>')
    .join('');
  return { runOptions, baselineOptions };
};

const tableOf = (view) => {
  const header = ['Benchmark', 'Verdict', 'Gain', 'Times the noise'];
  const head = '<thead><tr>' + header.map((h) => '<th scope="col">' + h + '</th>').join('') + '</tr></thead>';
  const rows = view.rows
    .map((row) => {
      const noise = row.timesNoise === null ? 'no spread' : Math.abs(row.timesNoise).toFixed(1) + 'x';
      return (
        '<tr data-benchmark="' + esc(row.benchmarkId) + '" data-label="' + esc(row.label) + '" data-side="' + row.side + '"><td><a href="#card-' + esc(row.benchmarkId) + '">' + esc(row.benchmarkId) + '</a></td><td>' +
        esc(row.label) + '</td><td>' + (row.gain < 0 ? '-' : '+') + (Math.abs(row.gain) * 100).toFixed(1) + '%</td><td>' + noise + '</td></tr>'
      );
    })
    .join('');
  const under = view.under
    .map((entry) => '<tr data-benchmark="' + esc(entry.benchmarkId) + '" data-label="' + esc(entry.label) + '"><td><a href="#card-' + esc(entry.benchmarkId) + '">' + esc(entry.benchmarkId) + '</a></td><td>' + esc(entry.label) + '</td></tr>')
    .join('');
  return (
    '<table class="rank-table">' + head + '<tbody>' + rows + '</tbody></table>' +
    '<h4>Not ranked</h4><table class="rank-under-table"><thead><tr><th scope="col">Benchmark</th><th scope="col">Why</th></tr></thead><tbody>' + under + '</tbody></table>'
  );
};

const rankBody = String.raw`
var doc=document;
var data=JSON.parse(doc.getElementById('report-data').textContent);
var live=doc.getElementById('rank-live');
var controls=doc.getElementById('rank-controls');
var tables=doc.getElementById('rank-tables');
var runSelect=doc.getElementById('rank-run');
var baselineSelect=doc.getElementById('rank-baseline');
var buttons={previous:doc.getElementById('rank-vs-previous'),baseline:doc.getElementById('rank-vs-baseline'),percent:doc.getElementById('rank-sort-percent'),noise:doc.getElementById('rank-sort-noise')};
var sel=parseRankFragment(location.hash);
function show(){
runSelect.value=sel.run;
sel.run=runSelect.value;
baselineSelect.value=sel.baseline;
sel.baseline=baselineSelect.value;
buttons.previous.setAttribute('aria-pressed',String(sel.vs==='previous'));
buttons.baseline.setAttribute('aria-pressed',String(sel.vs==='baseline'));
buttons.percent.setAttribute('aria-pressed',String(sel.sort==='percent'));
buttons.noise.setAttribute('aria-pressed',String(sel.sort==='noise'));
baselineSelect.disabled=sel.vs!=='baseline';
live.innerHTML=rankHtml(rankView(data,sel));
}
function change(){
history.replaceState(null,'',formatRankFragment(sel));
show();
}
buttons.previous.addEventListener('click',function(){sel.vs='previous';change();});
buttons.baseline.addEventListener('click',function(){sel.vs='baseline';change();});
buttons.percent.addEventListener('click',function(){sel.sort='percent';change();});
buttons.noise.addEventListener('click',function(){sel.sort='noise';change();});
runSelect.addEventListener('change',function(){sel.run=runSelect.value;change();});
baselineSelect.addEventListener('change',function(){sel.baseline=baselineSelect.value;change();});
live.addEventListener('click',function(event){
var anchor=event.target.closest('a.rank-name');
if(!anchor){return;}
var card=doc.getElementById(anchor.getAttribute('href').slice(1));
if(!card){return;}
event.preventDefault();
card.setAttribute('tabindex','-1');
card.scrollIntoView();
card.focus();
});
window.addEventListener('hashchange',function(){
if(/(^|[#&])vs=/.test(location.hash)){sel=parseRankFragment(location.hash);show();}
});
tables.hidden=true;
controls.hidden=false;
live.hidden=false;
show();
`;

export const rankScript =
  '(function(){' +
  [parseRankFragment, formatRankFragment, rankView, rankHtml].map((fn) => fn.toString()).join('\n') +
  rankBody +
  '})();';

export function rankSection(data) {
  const { runOptions, baselineOptions } = optionsOf(data);
  const blocks = [
    ['previous', 'Against the previous run'],
    ['baseline', 'Against the latest baseline of each suite'],
  ]
    .map(([vs, title]) => '<div class="rank-block" data-vs="' + vs + '"><h3>' + title + '</h3>' + tableOf(rankView(data, { run: '', vs, baseline: '', sort: 'percent' })) + '</div>')
    .join('');
  return (
    '<section id="rank" class="rank"><h2>Gains and losses</h2>' +
    '<p class="report-hero-note">Every benchmark of one run, gains to the right of the line and losses to the left whatever the metric counts as better. Rows that crossed the armed line come first in their half. Unarmed, not comparable and not taken cells are listed under the ranking.</p>' +
    '<div id="rank-controls" class="rank-controls" hidden>' +
    '<label class="report-group"><span class="report-group-name">run</span><select id="rank-run"><option value="">latest in each suite</option>' + runOptions + '</select></label>' +
    '<div class="report-group" role="group" aria-label="compare against"><span class="report-group-name">against</span><button type="button" id="rank-vs-previous" aria-pressed="true">previous run</button><button type="button" id="rank-vs-baseline" aria-pressed="false">baseline</button></div>' +
    '<label class="report-group"><span class="report-group-name">baseline</span><select id="rank-baseline" disabled><option value="">latest baseline of each suite</option>' + baselineOptions + '</select></label>' +
    '<div class="report-group" role="group" aria-label="sort"><span class="report-group-name">sort</span><button type="button" id="rank-sort-percent" aria-pressed="true">by percent</button><button type="button" id="rank-sort-noise" aria-pressed="false">by multiples of the noise</button></div>' +
    '</div><div id="rank-live" hidden></div><div id="rank-tables">' + blocks + '</div></section>'
  );
}
