# Building and testing Kelvin

Use Rust 1.98 or later. See [Build from source](development.md#build-from-source) for the build commands.

The numbers are from the Windows PC (i9-13900K, 32 threads, build directory on a hard disk) while other agents loaded it; CPU seconds come from `scripts/cpu-time.py` and do not depend on the load. Details and the measurements: `docs/progress/perf-pf-dx.md`.

## The edit loop

`[profile.dev]` sets `incremental = true`. The lane wrappers override it with `CARGO_INCREMENTAL=0`. One edit of the engine, then one focused test (`scripts/edit-loop.sh`):

| | wall | CPU |
| --- | ---: | ---: |
| `CARGO_INCREMENTAL=0` | 283 to 461 s | 362 s |
| incremental, one-line edit | 59 to 100 s | 37 to 47 s |

A real commit of several files cost 118 to 241 CPU s incremental. The incremental folder of the engine test program stays near 3.3 GB.

Use `cargo te <module path>` inside a lane. The alias selects the engine and app together so Cargo can reuse the same dependency features as the app build. A filter shortens the test run. Cargo still compiles the entire test binary. For type errors alone, `cargo check -p kelvin-engine` skips code generation and linking.

## Debug symbols on Windows

Debug builds write no `.pdb`: the build scripts pass `/DEBUG:NONE` to the linker (the link of the engine test program takes 3.5 s instead of 39.7 s). Set `KELVIN_PDB=1` for a build that keeps symbols.

## Measuring

- `python scripts/cpu-time.py --label NAME -- cargo check --workspace --all-targets`: wall, CPU seconds of the whole process tree, peak memory; appends a JSON line to `$KELVIN_CPU_LOG`.
- `python scripts/test-times.py -p kelvin-engine -p kelvin-app --lib -- update::` times the updater tests. Put test names and libtest flags such as `--exact` after `--`. Omit the separator and filter to time every test in the selected targets.
- `sh scripts/edit-loop.sh <rounds> <source file> <cargo test arguments>`: times the edit loop. It refuses a file with uncommitted changes.
- `python scripts/engine-graph.py crates/engine/src`: checks the crate cut in `scripts/engine-cut.txt` against the references in the engine.
- `cargo build --timings`: per-unit CPU time and what blocks what.
- `scripts/warm-cargo-home.py` warms the registry metadata for the versions in `Cargo.lock` before Cargo takes its package-cache lock. Run it from the workspace root with Python 3.11 or later. Older Python versions and runs without a lockfile warm the whole registry. `pc-sh` runs a copy of this script.
- On the PC, a long run over ssh goes in a foreground command of a background shell, not in `nohup`: a process that outlives its ssh session cannot start new processes (`STATUS_DLL_INIT_FAILED`). A program that starts `cargo` directly passes the build queue.
