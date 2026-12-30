# Automatic fast-signal check

The read-only query `board.check_signals` selects names and project classes. Passing `nets` replaces that selection, including an empty list. The result reserves `rules` for the separate KiCad 11 check.

The private engine harness on kelvin-c-3 lives in `/var/tmp/kelvin-040-signals/auto`. The shared home volume had only 415 MB free, so the harness builds without incremental output or debug symbols on the root volume. No test counts changed.

## Automatic gate at 0e6989329f

All 30 registered faults were found. All 30 controls had zero warnings. Each of the three gap boards also reported the increased distance to the next ground plane, so the worst extra count was one. The hits were three gaps, three return vias, six unused via ends, six parallel runs, six forks and six width changes. Empty and explicit lists passed. This covers automatic warnings only. The separate KiCad 11 rule comparison belongs to the lead.

The copied StickHub project selected 16 nets and returned 29 warnings in 0.58 s. CM5 Minima selected 73 and returned 54 in 1.05 s. Times include opening the board in an unoptimised engine process. CM5 had 86 branch markers before the endpoint fix and six after. Both checked false markers disappeared. The six remaining forks are at vias. These demos establish that the check runs on real projects. Their warnings have no independent ground truth.

## First run

At b307894680 the engine returned `UnknownCommand("board.check_signals")`. At a4ce29e699 the same call found the first gap. The 60-board run found 25/30 faults, with one extra warning at worst and none on controls. Five parallel runs were below the initial 3% noise threshold. The existing two-net query measured 64 to 101 mV on the five pairs probed with two auto-selected names. The revised warning level is 1% of the assumed step, or 33 mV for 3.3 V. It checks either polarity. These are screening assumptions, not measured limits of the receivers.

StickHub selected no nets until the check used Kelvin's interface and complementary-name recognisers. CM5 Minima selected 81, including HDMI power and a feedback connection on a sheet named PCIe. The revision checks the leaf name and uses supply and control evidence. CM5 also showed a 1 nm connector segment at (117.725649, 39.324350) on B.Cu. A 2 nm tolerance removed that marker but missed an overlapping join at (116.256967, 41.263029) on F.Cu. A point under the round end cap of a trace now counts as an end contact. A point farther along the centre line still splits the trace into two arms.

A separate diagonal board checks a branch that meets the middle of an unsplit trace at (15, 15) mm and a width step at (23, 23) mm. A wildcard project class selects `/Radio/Sample`. An explicit list containing only `AUX` replaces it. The first scratch board declared a filled zone with no saved polygon and correctly produced missing-ground warnings. Saving the copper polygon left just the two expected warnings.

## Repeat on kelvin-c-3

After syncing the chosen checkout with box-sh, run this in the checkout. The private manifest points to the box's synced engine. The runner opens the original board with its adjacent project. It uses only `cases` and `matches` from the frozen exam and writes one report per board under `auto/reports`. It never reads the native answers.

```sh
set -e
d=/var/tmp/kelvin-040-signals/auto
export CARGO_TARGET_DIR=$d/target TMPDIR=$d CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
cargo build --offline --manifest-path "$d/Cargo.toml"
cd "$d"
python3 run.py > results.log
tail -2 results.log
python3 run.py stickhub/StickHub.kicad_pcb
python3 run.py cm5_minima/CM5_MINIMA_3.kicad_pcb
python3 angled.py
```

The ground check samples the centre line at most 0.2 mm apart. It flags missing runs of at least 1 mm on a track and checks for a ground via within 2 mm of a layer change. Unfilled zones use outlines. Via use comes from trace contacts. The estimate covers nearby straight outer traces with at least 5 mm of shared run. The query does not infer whether a branch was intentional.
