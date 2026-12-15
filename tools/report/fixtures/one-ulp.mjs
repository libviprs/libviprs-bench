export const flatValue = 0.09475971055954482;
export const flatValueBelow = 0.09475971055954481;

export function withOneUlpSeries(data) {
  const copy = structuredClone(data);
  const benchmark = copy.suites[2].benchmarks[0];
  benchmark.points.forEach((p, i) => {
    p.value = i === benchmark.points.length - 1 ? flatValueBelow : flatValue;
  });
  return { data: copy, id: benchmark.id };
}
