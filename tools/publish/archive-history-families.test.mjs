import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const readJson = (p) => JSON.parse(readFileSync(p, 'utf8'));

const archiveRoot = join(repoRoot, 'archive');
const families = readdirSync(archiveRoot, { withFileTypes: true })
  .filter((e) => e.isDirectory() && existsSync(join(archiveRoot, e.name, 'index.json')))
  .map((e) => e.name);
const history = readJson(join(repoRoot, 'tools', 'publish', 'history.json'));

test('the walk finds the archive families and a history to compare with', () => {
  assert.ok(families.length > 0, 'the archive has family directories');
  assert.ok(history.length > 0, 'the history names runs');
});

for (const family of families) {
  test(`every archived ${family} run is named in the history under the same family`, () => {
    const archivedIds = readJson(join(archiveRoot, family, 'index.json')).map((row) => row.runId);
    const published = new Map(history.map((entry) => [entry.runId, entry.family]));
    const unimported = archivedIds.filter((id) => !published.has(id));
    assert.deepEqual(unimported, [], `${family}: archived and not in the history`);
    const misfiled = archivedIds.filter((id) => published.get(id) !== family);
    assert.deepEqual(misfiled, [], `${family}: named in the history under another family`);
  });
}
