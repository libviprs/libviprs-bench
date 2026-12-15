import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { canonicalJson } from '../publish/canonical-json.mjs';
import { buildData } from './build-data.mjs';
import { renderReport } from './build-report.mjs';
import { themeBoot, themeSwitch } from './theme-page.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, '..', '..');
const theme = JSON.parse(readFileSync(join(here, 'theme.json'), 'utf8'));
const refused = JSON.parse(readFileSync(join(here, 'fixtures', 'refused-runs.json'), 'utf8'));
const data = buildData({ archive: join(here, 'fixtures', 'history', 'archive'), suites: join(repo, 'bench', 'suites.json') });
const html = renderReport({ dataText: canonicalJson(data), refused });
const style = html.match(/<style>([\s\S]*?)<\/style>/)[1];

const boot = (stored, { throws = false } = {}) => {
  const attributes = {};
  const localStorage = {
    getItem: (key) => {
      if (throws) throw new Error('storage is blocked');
      return key === 'report-theme' ? stored : null;
    },
  };
  const document = { documentElement: { setAttribute: (name, value) => (attributes[name] = value) } };
  new Function('localStorage', 'document', themeBoot)(localStorage, document);
  return attributes;
};

test('173: a stored dark or light choice is put on the root before the page paints', () => {
  assert.deepEqual(boot('dark'), { 'data-theme': 'dark' });
  assert.deepEqual(boot('light'), { 'data-theme': 'light' });
});

test('173: with nothing stored the root stays unset, so the system scheme decides', () => {
  assert.deepEqual(boot(null), {});
});

test('173: a stored value that is not a theme is ignored', () => {
  assert.deepEqual(boot('sepia'), {});
  assert.deepEqual(boot(''), {});
});

test('173: blocked storage does not stop the page', () => {
  assert.deepEqual(boot('dark', { throws: true }), {});
});

test('173: the boot script sits in the head, ahead of the body, and the switch script after the main content', () => {
  const head = html.slice(0, html.indexOf('<body>'));
  assert.ok(head.includes('<script>' + themeBoot + '</script>'));
  assert.ok(html.indexOf('<script>' + themeSwitch + '</script>') > html.indexOf('</main>'));
});

test('173: the switch writes the choice to storage under the same key the boot script reads', () => {
  assert.match(themeSwitch, /localStorage\.setItem\('report-theme'/);
  assert.match(themeBoot, /localStorage\.getItem\('report-theme'\)/);
});

test('173: the page stylesheet is generated from theme.json and no colour is written twice by hand', () => {
  const allowed = new Set(Object.values(theme).flatMap((scheme) => [...Object.values(scheme.surfaces), ...Object.values(scheme.roles)]).map((hex) => hex.toLowerCase()));
  const found = [...style.matchAll(/#[0-9a-fA-F]{3,8}\b/g)].map((m) => m[0].toLowerCase());
  assert.ok(found.length > 0);
  assert.deepEqual(found.filter((hex) => !allowed.has(hex)), []);
  for (const scheme of ['light', 'dark']) {
    for (const [name, value] of Object.entries({ ...theme[scheme].surfaces, ...theme[scheme].roles })) {
      const token = '--report-' + name.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase()) + ':' + value;
      assert.ok(style.includes(token), scheme + ' ' + token);
    }
  }
});

test('173: nothing is taken from the causl dashboard stylesheet', () => {
  assert.doesNotMatch(html, /dashboard\.css|--bg-|--accent/);
});

test('173: no text rule wears a series colour', () => {
  const rules = [...style.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => ({ selector: m[1].trim(), body: m[2] }));
  const offenders = rules.filter(({ selector, body }) => /(^|;)color:var\(--report-series/.test(body) || (/text|tick/.test(selector) && /fill:var\(--report-series/.test(body)));
  assert.deepEqual(offenders.map((r) => r.selector), []);
});

test('173: every chip carries a word and every chip with a delta carries a sign', () => {
  const chips = [...html.matchAll(/<span class="report-chip report-chip--([a-z-]+)"[^>]*>([^<]*)</g)].map((m) => ({ key: m[1], text: m[2] }));
  assert.ok(chips.length > 0);
  for (const { key, text } of chips) {
    assert.match(text, /[a-z]{3}/, key);
    if (['regressed', 'improved', 'changed', 'within-noise', 'unarmed'].includes(key)) assert.match(text, / [+-]\d/, text);
  }
});

test('173: the legend names every verdict with a word, not a colour', () => {
  const keys = [...html.matchAll(/<span class="report-key report-key--([a-z-]+)">([^<]+)</g)].map((m) => m[2]);
  assert.deepEqual(keys, ['regressed', 'improved', 'changed', 'within noise', 'unarmed', 'not comparable', 'not taken']);
});
