export const laterRunId = (suite) => suite.runs.find((run) => run.runId.endsWith('-later')).runId;

const comparison = (base, against, over) => ({ ...structuredClone(base), against, ...over });

const overrides = {
  'pvec.layout/architectural-1e5/entities_per_s': {
    previous: { verdict: 'improved', label: 'improved', gain: 0.2, delta: 20, deltaPct: 0.2, timesNoise: 16.67 },
    baseline: { verdict: 'improved', label: 'improved', gain: 0.1, delta: 10, deltaPct: 0.1, timesNoise: 8.33 },
  },
  'pvec.layout/architectural-1e5/pass_s_p95': {
    previous: { verdict: 'within-noise', label: 'within-noise', gain: 0.01, delta: -0.01, deltaPct: -0.01, timesNoise: -0.67 },
    baseline: { verdict: 'improved', label: 'improved', gain: 0.25, delta: -0.25, deltaPct: -0.25, timesNoise: -16.67 },
  },
};

export function withLaterRun(data) {
  const copy = structuredClone(data);
  for (const suite of copy.suites.filter((s) => s.id !== 'pvec.progressive')) {
    const last = suite.runs.at(-1);
    const baselineId = suite.baselines[0];
    const id = last.runId + '-later';
    suite.runs.push({ ...structuredClone(last), runId: id, role: 'candidate', startedAt: '2026-12-14T06:00:00Z' });
    for (const benchmark of suite.benchmarks) {
      const tail = benchmark.points.at(-1);
      const over = overrides[benchmark.id];
      benchmark.points.push({
        ...structuredClone(tail),
        runId: id,
        role: 'candidate',
        vsPrevious: comparison(tail.vsPrevious, tail.runId, over ? over.previous : {}),
        vsBaselines: { [baselineId]: comparison(tail.vsBaselines[baselineId], baselineId, over ? over.baseline : {}) },
      });
    }
  }
  return copy;
}
