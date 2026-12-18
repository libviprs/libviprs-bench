import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { CONFIG, IMPORTER, emptyHistory, mutate, scratch } from './test-material.mjs';

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const FAMILY = 'pvec-step';
const readJson = (p) => JSON.parse(readFileSync(p, 'utf8'));

function stagedRun(edit) {
  const source = join(repoRoot, 'archive', FAMILY);
  const row = readJson(join(source, 'index.json'))[0];
  const dir = join(scratch(), FAMILY);
  mkdirSync(dir);
  cpSync(join(source, row.file), join(dir, row.file));
  writeFileSync(join(dir, 'index.json'), JSON.stringify([row]));
  if (edit) {
    const doc = readJson(join(dir, row.file));
    edit(doc);
    writeFileSync(join(dir, row.file), JSON.stringify(doc));
  }
  return { dir, row, document: join(dir, row.file) };
}

function run({ dir, document }, history, extra = []) {
  const result = spawnSync(
    process.execPath,
    [IMPORTER, '--document', document, '--archive', dir, '--history', history, '--config', CONFIG, ...extra],
    { encoding: 'utf8' },
  );
  return { code: result.status, out: result.stdout, err: result.stderr };
}

test('an archived bench-run document imports as one history entry under its archive directory', () => {
  const staged = stagedRun();
  const history = emptyHistory();
  const result = run(staged, history);
  assert.equal(result.code, 0, result.err);
  const entries = readJson(history);
  assert.equal(entries.length, 1);
  assert.equal(entries[0].runId, staged.row.runId);
  assert.equal(entries[0].family, FAMILY);
  assert.equal(entries[0].familyName, 'pvec.step');
  assert.equal(entries[0].archiveFile, staged.row.file);
  assert.equal(entries[0].integrity.document, staged.row.documentDigest);
  assert.ok(entries[0].rows > 0);
});

test('importing the same bench-run twice replaces its entry', () => {
  const staged = stagedRun();
  const history = emptyHistory();
  assert.equal(run(staged, history).code, 0);
  assert.equal(run(staged, history).code, 0);
  assert.equal(readJson(history).length, 1);
});

test('--dry-run leaves the history untouched for a bench-run document', () => {
  const staged = stagedRun();
  const history = emptyHistory();
  const before = readFileSync(history, 'utf8');
  assert.equal(run(staged, history, ['--dry-run']).code, 0);
  assert.equal(readFileSync(history, 'utf8'), before);
});

test('a bench-run document edited after it was sealed is refused', () => {
  const staged = stagedRun((doc) => {
    doc.rows[0].value = 12345;
  });
  const history = emptyHistory();
  const result = run(staged, history);
  assert.equal(result.code, 1);
  assert.match(result.err, /seals to/);
  assert.deepEqual(readJson(history), []);
});

test('a bench-run document the archive index does not name is refused', () => {
  const staged = stagedRun();
  writeFileSync(join(staged.dir, 'index.json'), '[]');
  const history = emptyHistory();
  const result = run(staged, history);
  assert.equal(result.code, 1);
  assert.match(result.err, /not archived/);
});

test('a cell the runner skipped imports as a skip with its reason and does not refuse the run', () => {
  const { dir, runId } = mutate({
    edit(doc) {
      const cell = doc.cells.find((c) => c.outcome === 'ok');
      cell.outcome = 'skipped';
      cell.reason = 'go-pmtiles is not available';
    },
  });
  const history = emptyHistory();
  const result = spawnSync(
    process.execPath,
    [IMPORTER, '--document', join(dir, `${runId}.json`), '--archive', dir, '--history', history, '--config', CONFIG],
    { encoding: 'utf8' },
  );
  assert.equal(result.status, 0, result.stderr);
  const [entry] = readJson(history);
  const skipped = entry.skipped.filter((s) => s.outcome === 'skipped');
  assert.equal(skipped.length, 1);
  assert.equal(skipped[0].kind, 'skipped');
  assert.equal(skipped[0].reason, 'go-pmtiles is not available');
});
