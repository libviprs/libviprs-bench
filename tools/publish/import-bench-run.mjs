import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';

import { canonicalJson, computeDigests } from './canonical-json.mjs';

const text = (value) => (typeof value === 'string' && value.length > 0 ? value : null);

export function benchRunEntry(doc, row, dirName) {
  const prov = doc.provenance ?? {};
  const node = prov.node ?? {};
  const commit = text(prov.commit) ?? text(prov.pvec?.commit) ?? text(prov.library?.commit);
  return {
    runId: row.runId,
    version: `${doc.suite}+${(commit ?? 'unknown').slice(0, 7)}`,
    capturedAt: doc.finishedAt ?? doc.startedAt,
    startedAt: doc.startedAt,
    finishedAt: doc.finishedAt ?? null,
    source: 'libviprs-bench',
    family: dirName,
    familyName: doc.suite,
    runner: doc.harness?.name ?? null,
    profile: null,
    schema: doc.schema,
    schemaVersion: doc.schemaVersion,
    role: doc.role ?? null,
    legacy: doc.legacy === true,
    disturbed: doc.disturbed === true,
    commit,
    harnessCommit: doc.harness?.commit ?? null,
    integrity: doc.integrity,
    archiveFile: row.file,
    host: {
      name: prov.hostName ?? null,
      os: prov.os ?? null,
      arch: prov.arch ?? null,
      cpuModel: prov.cpuModel ?? null,
      ncpu: prov.ncpu ?? null,
      rustc: node.rustc ?? null,
      cargo: node.cargo ?? null,
      buildProfile: node.buildProfile ?? null,
      fingerprint: null,
      fsType: row.fsType ?? null,
    },
    emulated: prov.emulated ?? null,
    emulationEvidence: prov.emulationEvidence ?? [],
    lockfileHash: prov.lockfileHash ?? null,
    rows: Array.isArray(doc.rows) ? doc.rows.length : 0,
    libraries: {},
    invariants: [],
    modelled: [],
    samples: [],
    replicates: [],
    skipped: [],
  };
}

export function importBenchRun({ doc, documentPath, archiveDir, historyPath, dryRun }) {
  const refusals = [];
  const dirName = basename(archiveDir);
  const indexPath = join(archiveDir, 'index.json');
  let row = null;
  if (!existsSync(indexPath)) {
    refusals.push(`the archive at ${archiveDir} has no index.json, so this run is not citable`);
  } else {
    const rows = JSON.parse(readFileSync(indexPath, 'utf8'));
    row = rows.find((r) => r?.file === basename(documentPath)) ?? null;
    if (!row) {
      refusals.push(`no row in ${indexPath} names the file ${basename(documentPath)}, so this run is not archived`);
    }
  }
  if (typeof doc.startedAt !== 'string') refusals.push('the document has no startedAt');
  if (typeof doc.suite !== 'string') refusals.push('the document names no suite');
  const sealed = computeDigests(doc).document;
  if (doc.integrity?.document !== sealed) {
    refusals.push(`the document seals to ${sealed} and carries ${doc.integrity?.document ?? 'no digest'}`);
  }
  if (row && row.documentDigest !== sealed) {
    refusals.push(`the archive index records ${row.documentDigest} and the document seals to ${sealed}`);
  }
  if (refusals.length > 0) return { refusals, entry: null, before: 0, after: 0 };

  const entry = benchRunEntry(doc, row, dirName);
  canonicalJson(entry);
  const history = existsSync(historyPath) ? JSON.parse(readFileSync(historyPath, 'utf8')) : [];
  const kept = history.filter((h) => h.runId !== entry.runId);
  kept.push(entry);
  kept.sort((a, b) => String(a.capturedAt).localeCompare(String(b.capturedAt)));
  if (!dryRun) {
    writeFileSync(historyPath, `[\n${kept.map((e) => JSON.stringify(e)).join(',\n')}\n]\n`);
  }
  return { refusals, entry, before: history.length, after: kept.length };
}
