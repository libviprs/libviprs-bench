# Benchmark rulebook

This is the one place the benchmark rules live. `archive/storage/README.md` here, the "Rules every row follows" list in libviprs `docs/pvec-benchmarks.md`, and `docs/bench/rules.toml` and `BASELINE.md` in pvec are to link here instead of restating it (#174 adds the link to `docs/pvec-benchmarks.md` and `BASELINE.md`). The suites, their metrics and their fixtures are in `bench/suites.json`, and `tests/g11_suite_inventory.rs` holds that file to what's written here.

## Host

Anything that prints a timing runs on a time host the store admits. The store reads them from `hosts.json` in each suite's own directory, next to its `rules.json` (`<archive>/<suite>/hosts.json`; a `hosts.json` at the store root is ignored, so a suite that times on a second host carries its own copy), and `storage-aggregate --check` reads the same file as `--archive` through `--root`, as `{ "schema": "libviprs-bench.hosts", "time": [ { "name": "MERCURY", "arch": "aarch64" } ] }`. Without that file the list is MERCURY on aarch64, which is what this repository's own store uses. A time row is admitted when its host and the run's `provenance.hostName` match a listed name (case-insensitive) and the run's arch matches that host's arch, so an emulated or mislabelled run cannot sneak in under a listed name. A host that is not listed never produces a timing row, and the `time-host` refusal names the list it checked. A malformed `hosts.json` is an error, never a silent fall back to the default. Another host's rows form their own era, because host is part of the era key. Builds, tests, peaks, counts, bytes and digests run in a fenced container on whichever host has room, and the row says which host it came from. An emulated run is never a measurement, so an arm64 image on an amd64 host or the other way round is refused.

## Queue

A timed run takes its turn through `/Users/rom/workspace/bench-queue.sh`, one job at a time, with a job name that starts with the suite's `queueJobPrefix` from `bench/suites.json` (they all start with `libviprs-g`). The turn is held for the measurement only. Build and warm-up that need no exclusivity happen before the job is queued.

## Quiet rule

A pass counts only if the host was quiet before, during and after it. The load samples are part of the run document. A run that wasn't quiet is archived as not quiet and is never a baseline, and a timed row from it isn't published. The in-container load is sampled through the whole pass, not once at the end, and a pass with any sample above 2 isn't quiet. The target is about 1.0 with an empty queue.

## A/A and margins

The adopt table is pvec's, unchanged: `primary_gain = 0.15`, `max_regression = 0.05`, `resolve = 3.0`. The spread of a metric is the widest `|a - b| / mean` over every case of that metric in a quiet A/A pair (the same commit twice, taken forward then reverse). A line is armed when it's at least `resolve` times the spread. Counts, bytes and peaks with a spread of 0 are compared exactly. Unarmed is an answer: the delta is shown and nothing is flagged, and a missing spread is never filled in with a default. The protocols stay per suite and are recorded per run.

## amd64 policy

This follows libviprs/pvec#492. x86_64 rows aren't taken. The old x64 columns stay as dated history, and the P8 rows from MARS stay in `docs/bench/p8/`. That changes only if the owner names an amd64 benchmark host behind the queue.

## Benchmarks come last

No benchmark runs before phase G3 of EPIC G opens. Phases G1 and G2 time nothing. When G3 opens, benchmarks run after the non-benchmark work and the full suites are done.

## Never in a hook, a gate or a workflow

A timed benchmark is never a step of a hook, a gate script or a workflow, scheduled or not. `tests/g11_no_bench_in_gates.rs` walks the hooks, the gate scripts and the workflow files of this repo and fails if one starts a timed entry point. The same check is listed for pvec in libviprs/pvec#511 and for libviprs in libviprs/libviprs#1912. A workflow may run `--ignored` tests only when each one asserts counts, and it has no schedule. `storage-measured.yml` is now a manual run of the brink and leaf entry counts.

## After a run

The command below is the only thing to run after a benchmark turn. It never starts a benchmark, and it runs node in a container, so there is no host toolchain and no Rust build.

1. Archive the run with `storage-aggregate --archive`, so it has an entry in the store's `index.json`.
2. Run `tools/report/build.sh`. It re-checks the sealed digest of every bench-run document in the store and stops on a mismatch before writing anything. Then it writes `report/data.json` and `report/index.html` and prints three digests: `store` (the indexes it read), `data` and `page`. `--archive` and `--out` change the store and the output directory. The run table lists the refused entries of each suite's `refused.json` in the store, with their class and reason, and the cards draw each arm of a cell as its own line, with an arm chip to filter by it.
3. Open `report/index.html` (it's one file, it works from `file://`) and read the gains and losses of the latest run against the previous one and against the baseline.
4. Write that reading into the issue the run belongs to.

`tools/publish/history.json` is not touched by the command. libviprs.org keeps regenerating from the revision it pins.

Where the rows live: new rows go to the store and nowhere else. The dated tables in libviprs `docs/pvec-benchmarks.md` and `docs/pmtiles-benchmarks.md` and in pvec `docs/bench/BASELINE.md` stay as the record of their day, and each of them links here.

## Fixtures

Fixture ids are `<suite>/<fixture>`, and every id in `bench/suites.json` names the file that pins it and the rule its digest comes from. For pvec the fixture is the entry name in `crates/pvec-bench/benches/corpus/corpus.lock.json`. For libviprs it's the cell id in `tests/fixtures/pvec_bench_corpus.json`. For this repo it's the `WxH@tile+source` cell string. These are the ids libviprs/pvec#494 asks both sides to use.
