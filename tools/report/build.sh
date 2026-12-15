#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
archive=archive
out=report
refused=

while [ $# -gt 0 ]; do
  case "$1" in
    --archive) archive="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    --refused) refused="$2"; shift 2 ;;
    *) echo "usage: tools/report/build.sh [--archive DIR] [--out DIR] [--refused FILE]" >&2; exit 2 ;;
  esac
done

if [ -z "${REPORT_IN_CONTAINER:-}" ]; then
  exec docker run --rm --cpus 2 --memory 3g --user "$(id -u):$(id -g)" -e REPORT_IN_CONTAINER=1 \
    -v "$repo":/work -w /work \
    "${REPORT_NODE_IMAGE:-node:22-bookworm-slim@sha256:de170b39439eb0e5a3444ad7d60b015614a381e10fecae2e30ec9e735122f38d}" \
    bash tools/report/build.sh --archive "$archive" --out "$out" ${refused:+--refused "$refused"}
fi

cd "$repo"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT

node tools/report/build-data.mjs --archive "$archive" --suites bench/suites.json --out "$scratch/data.json"
node tools/report/build-report.mjs --data "$scratch/data.json" --out "$scratch/index.html" ${refused:+--refused "$refused"}

mkdir -p "$out"
cp "$scratch/data.json" "$out/data.json"
cp "$scratch/index.html" "$out/index.html"

store="$(cd "$archive" && LC_ALL=C cat index.json */index.json | sha256sum | cut -d' ' -f1)"
echo "store sha256:$store"
echo "data sha256:$(sha256sum "$out/data.json" | cut -d' ' -f1)"
echo "page sha256:$(sha256sum "$out/index.html" | cut -d' ' -f1)"
