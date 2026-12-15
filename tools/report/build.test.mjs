import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdtempSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, '..', '..');
const store = join(here, 'fixtures', 'history', 'archive');
const committed = readFileSync(join(here, 'golden', 'BUILD.sha256'), 'utf8').trim().split('\n');
const historyFile = join(repo, 'tools', 'publish', 'history.json');
const sha = (path) => createHash('sha256').update(readFileSync(path)).digest('hex');

const build = (archive, out) =>
  spawnSync('bash', [join(here, 'build.sh'), '--archive', archive, '--out', out], {
    cwd: repo,
    encoding: 'utf8',
    env: { ...process.env, REPORT_IN_CONTAINER: '1' },
  });

test('174: the command over the synthetic store prints the committed digests', () => {
  const out = mkdtempSync(join(tmpdir(), 'g26-'));
  const result = build(store, out);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(result.stdout.trim().split('\n'), committed);
  assert.equal(sha(join(out, 'data.json')), committed[1].split(' ')[1].replace('sha256:', ''));
  assert.equal(sha(join(out, 'index.html')), committed[2].split(' ')[1].replace('sha256:', ''));
});

test('174: the page digest is the one the 171 golden holds', () => {
  const golden = readFileSync(join(here, 'golden', 'RENDERS.sha256'), 'utf8').split('\n')[0].split(' ')[0];
  assert.equal(committed[2], 'page sha256:' + golden);
});

test('174: running it twice gives the same bytes', () => {
  const a = mkdtempSync(join(tmpdir(), 'g26-'));
  const b = mkdtempSync(join(tmpdir(), 'g26-'));
  assert.equal(build(store, a).status, 0);
  assert.equal(build(store, b).status, 0);
  assert.equal(sha(join(a, 'index.html')), sha(join(b, 'index.html')));
  assert.equal(sha(join(a, 'data.json')), sha(join(b, 'data.json')));
});

test('174: a broken digest stops it with no data.json and no index.html written', () => {
  const broken = join(mkdtempSync(join(tmpdir(), 'g26-')), 'archive');
  cpSync(store, broken, { recursive: true });
  const file = join(broken, 'pvec-layout', '20261201T060000Z-431c72fa01eac861c0da8c8101375b849495e13e-208cae5e.json');
  writeFileSync(file, readFileSync(file, 'utf8').replace('"aa-1"', '"aa-9"'));
  const out = mkdtempSync(join(tmpdir(), 'g26-'));
  const result = build(broken, out);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /digest/);
  assert.equal(existsSync(join(out, 'data.json')), false);
  assert.equal(existsSync(join(out, 'index.html')), false);
});

test('174: the command leaves tools/publish/history.json byte for byte as it was', () => {
  const before = sha(historyFile);
  assert.equal(build(store, mkdtempSync(join(tmpdir(), 'g26-'))).status, 0);
  assert.equal(sha(historyFile), before);
});

test('207: build.sh over the committed archive exits 0 inside the size budget', { timeout: 300000 }, () => {
  const a = mkdtempSync(join(tmpdir(), 'g207-'));
  const b = mkdtempSync(join(tmpdir(), 'g207-'));
  const first = build('archive', a);
  assert.equal(first.status, 0, first.stderr.slice(0, 400));
  assert.deepEqual(first.stdout.trim().split('\n').map((l) => l.split(' ')[0] + ' ' + l.split(':')[0].split(' ')[1]), ['store sha256', 'data sha256', 'page sha256']);
  const second = build('archive', b);
  assert.equal(second.status, 0, second.stderr.slice(0, 400));
  assert.equal(sha(join(a, 'index.html')), sha(join(b, 'index.html')));
  assert.equal(sha(join(a, 'data.json')), sha(join(b, 'data.json')));
  assert.ok(statSync(join(a, 'index.html')).size <= 256 * 1024 * 1024);
  assert.ok(statSync(join(a, 'data.json')).size <= 80 * 1024 * 1024);
});

test('174: the rulebook says how to build the report after a run', () => {
  const docs = readFileSync(join(repo, 'docs', 'BENCHMARKS.md'), 'utf8');
  assert.match(docs, /^## After a run$/m);
  assert.match(docs, /tools\/report\/build\.sh/);
  assert.match(docs, /report\/index\.html/);
  assert.match(docs, /never starts a benchmark/);
});

test('174: build.sh runs node in a container and does not start a benchmark', () => {
  const script = readFileSync(join(here, 'build.sh'), 'utf8');
  assert.match(script, /docker run/);
  assert.doesNotMatch(script, /cargo|bench-queue|run-bench|criterion/);
});
