import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { ratio } from '../charts/contrast.mjs';

const theme = JSON.parse(readFileSync(new URL('./theme.json', import.meta.url), 'utf8'));

const measuredOnCard = {
  "dark": {
    "text": 13.94,
    "muted": 6.73,
    "link": 11.8,
    "regressed": 6.21,
    "improved": 11.36,
    "withinNoise": 8.62,
    "unarmed": 10.03,
    "baseline": 7.84,
    "border": 3.91,
    "series1": 5.72,
    "series2": 5.84,
    "series3": 4.71,
    "series4": 3.71
  },
  "light": {
    "text": 18.31,
    "muted": 7.03,
    "link": 5.59,
    "regressed": 5.24,
    "improved": 5.49,
    "withinNoise": 7.03,
    "unarmed": 5.47,
    "baseline": 6.75,
    "border": 4.27,
    "series1": 5.31,
    "series2": 4.68,
    "series3": 4.78,
    "series4": 6.5
  }
};

const textRoles = ['text', 'muted', 'link', 'regressed', 'improved', 'withinNoise', 'unarmed'];
const uiRoles = ['baseline', 'border', 'series1', 'series2', 'series3', 'series4'];

for (const scheme of ['dark', 'light']) {
  test(`theme ${scheme}: every text role is at least 4.5:1 on the page and the card`, () => {
    const { page, card } = theme[scheme].surfaces;
    const failures = [];
    for (const role of textRoles) {
      for (const [name, surface] of [['page', page], ['card', card]]) {
        const r = ratio(theme[scheme].roles[role], surface);
        if (r < 4.5) failures.push(`${scheme} ${role} on ${name}: ${r.toFixed(2)}`);
      }
    }
    assert.deepEqual(failures, []);
  });

  test(`theme ${scheme}: every UI part is at least 3:1 on the page and the card`, () => {
    const { page, card } = theme[scheme].surfaces;
    const failures = [];
    for (const role of uiRoles) {
      for (const [name, surface] of [['page', page], ['card', card]]) {
        const r = ratio(theme[scheme].roles[role], surface);
        if (r < 3) failures.push(`${scheme} ${role} on ${name}: ${r.toFixed(2)}`);
      }
    }
    assert.deepEqual(failures, []);
  });

  test(`theme ${scheme}: the ratios on the card are the ones the issue states`, () => {
    const { card } = theme[scheme].surfaces;
    const measured = Object.fromEntries(
      Object.keys(measuredOnCard[scheme]).map((role) => [role, Number(ratio(theme[scheme].roles[role], card).toFixed(2))]),
    );
    assert.deepEqual(measured, measuredOnCard[scheme]);
  });

  test(`theme ${scheme}: no text role wears a series colour`, () => {
    const series = ['series1', 'series2', 'series3', 'series4'].map((role) => theme[scheme].roles[role]);
    for (const role of textRoles) assert.ok(!series.includes(theme[scheme].roles[role]), role);
  });
}
