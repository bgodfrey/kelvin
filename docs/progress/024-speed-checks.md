# 024-speed-checks: engine jobs besides routing

Box `kelvin-perf` (16 cores), `--profile perf`. Own harness in `~/perf-checks` on the box: `bench.py` (CLI jobs, copy of 023's), `ab.py` (check after a footprint move, through a temporary ignored test `speed_probe`, kept uncommitted), `mcp.py` (agent calls). Old binary: `~/perfbench/bin/kelvin-old` (head `d17c5eb54e`). Held-out board: royalblue54L_feather.

## Baseline, old binary (median of 5, seconds, box not always idle)

| Job | jetson | vme-wren | video | pic_programmer |
| --- | --- | --- | --- | --- |
| check after footprint move, refill on (app default) | 1.07 | 1.52 | 0.15 | |
| check after footprint move, refill off | 0.67 | 0.92 | 0.08 | |
| MCP move one part / inspect after it | 3.2 / 5.9 | | | |
| MCP inspect, nothing changed | 2.0 | | | |
| zone fill + DRC | 3.41 | 7.09 | 0.73 | 0.14 |
| DRC | 0.85 | 2.25 | 0.17 | 0.04 |
| DRC with parity | 1.53 | 1.94 | 0.25 | 0.05 |
| ERC / netlist | 0.25 / 0.24 | 0.46 / 0.51 | 0.07 | 0.02 |
| Gerber / drill | 0.53 / 0.11 | 0.80 / 0.14 | 0.13 | 0.04 |
| board PDF / SVG | 0.48 / 0.38 | 0.68 / 0.49 | 0.21 / 0.11 | 0.05 |
| schematic PDF / SVG | 0.68 / 1.11 | 0.64 / 0.60 | 0.09 | 0.03 |
| STEP | 0.37 | 0.51 | 0.16 | 0.04 |
| board / schematic save | 0.57 / 0.09 | 0.63 / 0.11 | 0.13 | 0.03 |
| `kelvin do` one-shot | 0.34 (idle) | 0.54 | 0.13 | 0.03 |
| undo / redo in the engine | 0.01 | 0.03 | 0.005 | |

## Done

- `0847770b99`: sliver slivers memoised per copper layer by a digest of the union input. Check after a move: jetson 1.07 to 0.64 s (refill on), 0.67 to 0.46 (off); vme-wren 1.52 to 1.32, 0.92 to 0.73. Proof: incremental scenarios 44+3+2 passed before and after; random-edit walk on 9 boards, 0 mismatches; DRC and parity reports of 4 boards equal.
- `b5e0e7f1c5`: nearest points to a polygon skip edges whose box is farther than the best pair so far. jetson had 2.1 CPU seconds building the marker points of 357 zone findings. Full DRC on jetson: wall 1.00 to 0.93 s (median of 9), CPU 8.13 to 5.94 s. Check after a move on jetson: 0.76 to 0.38 (refill off), 1.50 to 0.90 (on). Parity on jetson 1.95 to 1.63. Proof: a temporary assert compared both point pairs on every call over 264 corpus boards, 0 mismatches, reports equal; with a wrong slack it fired 154 times. The `.rpt` text does not carry the marker points, so a report comparison alone would not prove this.

## Held-out board (royalblue54L_feather, not tuned on)

DRC 232 to 230 ms (median of 31); check after a move 0.085 to 0.081 (refill off), 0.71 to 0.69 (on); zone fill, parity, `do` open within noise. No gain, no loss: it has no large zone findings.

## Dropped

- Triangle prefilter in the zone query: correct (corpus equal), no measurable gain.
- `item_path` clones the zone fill for each finding: 0.1 CPU s of 6.5 on jetson, under 3 %.

- Sliver layers on 4 workers without batch barriers: no measured gain on full DRC or first check.
- Reading the board file before the parallel parse in open: the 150 ms prefetch wait was other load on the box; idle, 0.336 s before and after.
- Zone fill: vme-wren's time is two zones' serial chains of ported Clipper ops (z111, z115); no cheap gain.

## Not run

- `verify.sh protocol` of verify-incremental-drc: neither commit touches the after-edit protocol.
- `.kicad_pcb` order after a zone fill differs between runs on vme-wren and royalblue, with the old binary too (three runs, three hashes); compared as sorted lines.
- MCP on jetson, two alternating sessions each: move one part 3.4 to 3.8 s, inspect after it 5.9 to 6.8 s, same for old and new. Their full checks share the DRC wall time above.

## Checks on the final head

`geom::`, `pcb::drc::`, `core::checks` 223 passed; incremental formal 44, incremental 3, merge 2 passed; `cargo check --workspace --all-targets` (warnings only in `vendor/`); `cargo xtask comments file-size dup-fn dead-pub swallow test-bar words` 0 problems.
