import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';

import { canonicalJson, computeDigests, digestOf } from './canonical-json.mjs';
import { importBenchRun } from './import-bench-run.mjs';

const SUITES = { storage: 'bench.storage', engines: 'bench.engines' };

const RENAMED = {
  storage: {
    peak_rss: { name: 'peak_rss_bytes', unit: 'bytes', factor: 1 },
    heap_peak: { name: 'heap_peak_bytes', unit: 'bytes', factor: 1 },
  },
  engines: {
    peak_rss_mb: { name: 'peak_rss_bytes', unit: 'bytes', factor: 1048576 },
  },
};

const KIND_OF_UNIT = { bytes: 'bytes', count: 'count', MB: 'peak' };

function legacyToBenchRun(doc, { family, legacyRunId }) {
  const suite = SUITES[family];
  if (!suite) throw new Error(`no bench-run suite is configured for the family ${family}`);
  const prov = doc.provenance ?? {};
  const bucket = legacyRunId.split('-').at(-1);
  const hostName = prov.hostName ?? `host-${bucket}`;
  const renamed = RENAMED[family];

  const rows = [];
  const notTaken = [];
  const seen = new Set();
  for (const cell of doc.cells) {
    const rename = renamed[cell.metric];
    const name = rename?.name ?? cell.metric;
    const unit = rename?.unit ?? cell.unit;
    const place = {
      arm: cell.backend,
      scenario: cell.scenario,
      cell: cell.cell,
      source: cell.source,
      scale: cell.scale,
    };
    const identity = JSON.stringify([name, place]);
    if (seen.has(identity)) continue;
    seen.add(identity);
    const measured = cell.outcome === 'ok';
    const value = measured ? (rename ? Math.round(cell.median * rename.factor) : cell.median) : null;
    rows.push({ metric: name, kind: KIND_OF_UNIT[unit] ?? 'time', value, unit, host: hostName, cell: place });
    if (!measured) {
      notTaken.push({ metric: name, cell: place, note: `${cell.outcome}: ${cell.reason ?? 'no reason recorded'}` });
    }
  }

  const fixtureIds = new Map();
  for (const cell of doc.cells) {
    const id = `${suite}/${cell.cell}`;
    if (!fixtureIds.has(id)) {
      fixtureIds.set(id, digestOf({ cell: cell.cell, source: cell.source, scale: cell.scale }).replace('sha256:', '').slice(0, 16));
    }
  }

  const during = [];
  for (const cell of doc.cells) {
    const load = cell.machineLoad;
    if (cell.outcome === 'ok' && load && !during.some((d) => canonicalJson(d) === canonicalJson(load))) {
      during.push(load);
    }
  }

  const benchRun = {
    schema: 'bench-run',
    schemaVersion: 1,
    family: 'bench-run',
    suite,
    role: 'candidate',
    startedAt: doc.startedAt,
    finishedAt: doc.finishedAt ?? null,
    legacy: true,
    disturbed: doc.startingLoad?.quiet === false,
    source: {
      repo: 'libviprs/libviprs-bench',
      family: doc.family,
      runner: doc.runner,
      runId: legacyRunId,
      documentDigest: doc.integrity.document,
      profile: doc.profile ?? null,
    },
    provenance: {
      hostName,
      os: prov.os ?? null,
      arch: prov.arch ?? null,
      cpuModel: prov.cpuModel ?? null,
      ncpu: prov.ncpu ?? null,
      kernel: null,
      containerLimits: prov.cgroupCpuQuota === undefined ? null : { cpu: prov.cgroupCpuQuota, memoryBytes: prov.cgroupMemoryLimit ?? null },
      emulated: prov.emulated ?? null,
      emulationEvidence: prov.emulationEvidence ?? [],
      commit: prov.library?.commit ?? prov.commit ?? null,
      dirty: prov.library?.dirty ?? prov.dirty ?? null,
      allowDirty: prov.allowDirty ?? false,
      library: prov.library ?? null,
      node: prov.node ?? null,
      filesystem: prov.filesystem ?? null,
      lockfileHash: prov.lockfileHash ?? null,
    },
    load: doc.startingLoad ? { before: doc.startingLoad, during } : null,
    harness: {
      name: doc.runner,
      version: prov.library?.version ?? 'unrecorded',
      commit: prov.commit ?? null,
      driver: 'unrecorded',
      queueJob: null,
      ticket: null,
    },
    fixtures: [...fixtureIds].map(([id, digest]) => ({ id, digest })),
    corpusLockDigest: null,
    protocol: {
      warmups: doc.measurement?.warmup ?? null,
      runs: doc.measurement?.reps ?? null,
      statistic: doc.measurement?.interval?.statistic ?? 'median',
    },
    rows,
    notTaken,
    combinedAt: doc.combinedAt ?? null,
  };
  benchRun.integrity = computeDigests(benchRun);
  return benchRun;
}

export function convertLegacyRun({ doc, documentPath, legacyArchiveDir, benchRunDir, historyPath, dryRun }) {
  const refusals = [];
  const indexPath = join(legacyArchiveDir, 'index.json');
  const legacyRow = existsSync(indexPath)
    ? JSON.parse(readFileSync(indexPath, 'utf8')).find((r) => r?.file === basename(documentPath))
    : null;
  if (!legacyRow) {
    refusals.push(`no row in ${indexPath} names ${basename(documentPath)}, so this run is not archived`);
  }
  const family = SUITES[basename(legacyArchiveDir)] ? basename(legacyArchiveDir) : null;
  if (!family) refusals.push(`${legacyArchiveDir} is not an archive directory this converter knows (${Object.keys(SUITES).join(', ')})`);
  const sealed = computeDigests(doc).document;
  if (doc.integrity?.document !== sealed) {
    refusals.push(`the document seals to ${sealed} and carries ${doc.integrity?.document ?? 'no digest'}`);
  }
  if (legacyRow && legacyRow.documentDigest !== sealed) {
    refusals.push(`the archive index records ${legacyRow.documentDigest} and the document seals to ${sealed}`);
  }
  if (refusals.length > 0) return { refusals };

  const benchRun = legacyToBenchRun(doc, { family, legacyRunId: legacyRow.runId });
  const runId = `${legacyRow.runId}-${sealed.replace('sha256:', '').slice(0, 8)}`;
  const file = `${runId}.json`;
  if (dryRun) return { refusals, benchRun, runId, file };
  archiveBenchRun(benchRunDir, benchRun, runId);
  const imported = importBenchRun({ doc: benchRun, documentPath: join(benchRunDir, file), archiveDir: benchRunDir, historyPath, dryRun });
  return { refusals: imported.refusals, benchRun, runId, file };
}

function archiveBenchRun(dir, benchRun, runId) {
  const file = `${runId}.json`;
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, file), `${JSON.stringify(benchRun, null, 2)}\n`);

  const indexPath = join(dir, 'index.json');
  const rows = existsSync(indexPath) ? JSON.parse(readFileSync(indexPath, 'utf8')) : [];
  const kept = rows.filter((r) => r.runId !== runId);
  kept.push({
    runId,
    documentDigest: benchRun.integrity.document,
    startedAt: benchRun.startedAt,
    libraryCommit: benchRun.provenance.library?.commit ?? null,
    emulated: benchRun.provenance.emulated,
    fsType: benchRun.provenance.filesystem?.fsType ?? null,
    file,
    suite: benchRun.suite,
    role: benchRun.role,
    legacy: benchRun.legacy,
    disturbed: benchRun.disturbed,
    hostName: benchRun.provenance.hostName,
  });
  kept.sort((a, b) => a.startedAt.localeCompare(b.startedAt) || a.runId.localeCompare(b.runId));
  writeFileSync(indexPath, `${JSON.stringify(kept, null, 2)}\n`);

  const suitesPath = join(dirname(dir), 'index.json');
  const suites = existsSync(suitesPath) ? JSON.parse(readFileSync(suitesPath, 'utf8')) : [];
  if (!suites.some((s) => s.suite === basename(dir))) {
    suites.push({ suite: basename(dir) });
    suites.sort((a, b) => a.suite.localeCompare(b.suite));
    writeFileSync(suitesPath, `${JSON.stringify(suites, null, 2)}\n`);
  }
}
