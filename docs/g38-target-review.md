# G3.8 target review

This is the review of the sweep in docs/g38-first-report.md. It names what was measured: libviprs epic-e bddb557cc7d2b010546aa46e9928eab9c686e2e7, acadrust 6952c28d, pvec 6aa81343 (sources the same as 545cb7b), libviprs-bench fff3322d, MERCURY aarch64 native, in-container load under 2 on every accepted pass (tables in the report). Targets change only in owner PRs and never inside a run, so nothing here moves one. Each line says what I would do: a bug report (the four headings and red tests), an accepted cost, or a target that should change. I filed nothing, the lines that want a bug report are for the steward to file.

## Read as regressed or red

- Nothing reads regressed in the report data and no gate reads red. Every time rule is unarmed (no quiet A/A pair with a small enough spread), so a time delta is shown and never flagged.

## Rows that moved or refused, by suite

- libviprs.pvec-convert, bounded_memory, spline_heavy, spill_count 5 to 6 on three scales and bytes_spilled up 3.9 percent (12,666,498 at scale 2, 480,000 more than the 12,186,498 of the 2026-11-06 MERCURY run at 1b142ad0, 20261106T113651Z-1b142ad0...-f4eee123-238e08be); block_heavy bytes_spilled moves by -2.6 and +1.3 percent. That is the previous point that has spill rows, the 2026-12-14 run at 69949e6d holds none. Counts compare exactly, and no rule is armed for them. The library moved between 1b142ad0 and bddb557c. Accepted cost, no target exists to be red against. The owner may want a target on spill_count and bytes_spilled once the spill design settles.
- bench.storage, storage full: 15 pmtiles generate rows (4 cells: 8192x8192@256 gradient, 4096x6256@46 gradient and noise, 8192x8192@64 gradient) are refused because allocated_bytes differs between reps. It is intermittent and has been seen on both architectures: the aarch64 document 20260914T145707Z has 4 such rows in 2 cells, the x86_64 document 20260915T051355Z has 8 in 4 cells (including 8192x8192@64 noise, which this run does not refuse), and the x86_64 documents 20260915T071511Z and 20261101T230606Z have none. So the PMTiles writer's allocation count is not always repeatable between reps, and I do not read it as an arm64 problem. This one wants a bug report with red tests: a repeatability test on the writer's allocated bytes over seven reps of one cell.
- libviprs.conv-fixed: the target of #1913 (fixed faster than integer on gauss_s1.4 and box5) cannot be re-read, the example at this tip times the integer path only (859.2 and 860.1 ms for gauss_s1.4, 515.0 and 515.1 for box5, runs agree to 0.1 percent). Accepted, the G3.4 pair stays the record of the ratio. If the owner wants the ratio tracked, the example has to time both again, which is a libviprs change.
- bench.storage, pvec-sink against G3.6 on the same host: wall rows moved by 1.0 (pvec), 1.8 (pmtiles), 5.0 (gdal-cog) and 2.4 (libvips-zip) percent, peaks identical. gdal-cog (cov 0.038 and 0.011) and pvec (cov 0.007 in this run, 0.137 in G3.6) are outside the new runs' noise, pmtiles and libvips-zip inside. No target is armed for any of them. Accepted, nothing to change.
- pvec.layout, geometry, progressive, step, tier0-cost at 545cb7b: one improved row (step), no regressed row. 2,700 progressive and 133 layout rows read unarmed. Target that should change, for the owner to decide: arm the time rules with quiet A/A pairs (tools/aa-rules.sh), which is the first thing the EPIC said G3 fixes.
- libviprs.pmtiles: first run in the store, no previous to read against. Accepted. The pmtiles benchmark has no pvec-sink arm in the document at this tip (the plan expected one).
- bench.engines and bench.storage (storage, pmtiles-writer): the previous engines documents are from 2026-09 on another host, so no same-host reading exists, and the report does not read these families. Importing the storage and engines documents as bench-run documents is a follow-up, for the steward to file.

## Not taken

- pvec.prefetch, pvec.raster, pvec.identity, pvec.leaf, pvec.profiles: no sealed document at 6aa8134, listed in bench/not-taken.json with the reason.
- libviprs.instanced-viewport: a model with no timer, listed in bench/not-taken.json.
- bench.format: ran, no document writer, raw lines kept.

## Budget

- The report page is 477 MiB against the 256 MB budget of #207 (data.json 177 MiB against 80). #213 already put main past it. The trigger of that decision (alternative 1, slim the embed) has fired, for the owner.