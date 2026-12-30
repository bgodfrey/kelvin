# Sisu ground joins

Kelvin now joins 395 of 396 connections on public Sisu, up from 394. Only the physically blocked connection from LS1 to FB5 remains open. The two modem traces connect but the arena measured 0% of their length side by side.

## Automatic result at ea54db0103

Both boards started from stripped copies. The two-core judge and a separate KiCad 10.0.8 refill agreed on every open. Neither board lost a join, a locked item or a shape. Neither added a hard rule error. Both finished before the 900 s limit.

| Board | Joined | Wall s | CPU s | Peak MB | Drills | Pads | Drill hits | Minimum gap mm |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Sisu | 395/396 | 674.483 | 985.846 | 864.41 | 772 | 1,089 | 0 | 0.002461 |
| OpenRX | 136/136 | 219.851 | 237.895 | 400.38 | 94 | 491 | 0 | 0.004271 |

Sisu had zero errors and 215 warnings. The 12 off-centre tracks and four narrow connections were also present in the 394/396 run. The other 199 were library warnings. OpenRX had zero errors and 92 warnings. Its copper hash a67f645f5f81 matches the [previous complete run](040-finish-joint.md). Sisu's copper hash is fc3f719e004b21e572ad31b69266e465fea6a4f1219292bde16aec88f192b137.

The router tries both orders for two open partners. It temporarily removes long, unbranched outer runs between generated through vias. It restores each run that still fits and routes the others on inner layers between the same vias. After a refill it compares pad groups with the groups before the move. A new via must touch copper from two pieces of the same former group on different layers. The router checks the whole proposal again after each refill and discards it if a pad join stays broken, either partner stays open, a rule fails or readback removes copper.

The saved board has the same modem lengths and via counts as the third replay below, including the ground via at (42.08796, 101.9) mm. The previous automatic run used 14 vias for N alone. Other routes changed too, so the total fell from 784 to 772. All six measured pairs now connect. The board average stayed at 45.00%. The modem pair scored 0% against 95.01% on the designer's board. Its longest stretch apart was 9.45 mm and its length difference including layer changes was 17.793 mm. The USB gap and length rules in this project apply on In1.Cu and In4.Cu. Both new traces stay on the outer faces. This result gives no assurance about signal integrity.

## Reproduce

Use kelvin-c-2 with the private box-sh environment and the perf build below. The binary SHA-256 was d86d59cadb982cbbf244f24fd33b066687cd23751dec3deea729db32054d0a5e. The two arena records are in /tmp/ground040/run-full and run-control. The independent reports are verify-full/full.json and verify-control/full.json there. Use a fresh output directory for another run.

```sh
export KELVIN_ARENA=$HOME/arena
for trial in full:sisu-sse-9 control:openrx
do
    name=${trial%:*}
    board=${trial#*:}
    ~/finish/bin/judge2 router-arena --set open --board "$board" --limit 900 --cores 2 --jobs 1 --no-pictures --kelvin /dev/shm/limited/target/perf/kelvin --out "$PWD/run-$name"
    cp -r "run-$name/$board/judged" "verify-$name"
    (cd "verify-$name" && timeout 100 "$KICAD_CLI" pcb drc --refill-zones --format json -o full.json judged.kicad_pcb)
    python3 ~/finish/limited/drills.py "$name"
done
```

## Starting point

The previous automatic run left one modem line and LS1 open. The log in /tmp/inner040/arena2/sisu-sse-9/router on kelvin-c-2 shows that both modem lines were still open at the end of the pocket pass. A later pass connected N.

## Replay

I replayed the pass against router/board.kicad_pcb with the copper from router/routed.kicad_pcb grouped by net. I removed the two modem lines and kept the separate PHY pair. The replay approximates the log. Only the arena run can prove the result with the original order and grouping.

In the first probe I also removed the PHY pair. Moving every chain between two vias broke SYS_INT_N and a keypad row. A chain can touch a pad or another trace between its endpoints. Filtering those chains out using the connectivity graph kept both signals connected.

The second probe restored the original runs where the new pair fit. P first displaced 23 runs, N first displaced 19. Both split ground at (42.08796, 102.4) mm. One through via at (42.08796, 101.9) mm joined the overlapping ground areas. The next refill found no lost pad joins. KiCad checked the N-first copy in /tmp/ground040/second.kicad_pcb and found only LS1 open, but a CHR_STAT1 via at (52.662, 117.625) mm had both traces on In1.Cu. Kelvin rejected the copy.

The third probe excluded inner layers that already carry a trace at either end of the moved run. Kelvin accepted the P-first transaction in 6.405 s for the whole replay. P used two vias and 71.760 mm of track. N used four vias and 87.631 mm. A single ground via restored the split. The private KiCad refill found zero errors, 199 library warnings, 12 off-centre warnings and four width warnings. Only LS1 was open. All 777 drills cleared 1,089 pads by at least 0.002461 mm. The PCB SHA-256 starts with 29a965c186b8.

The replay source is in /tmp/ground040 on kelvin-c-2. To repeat it in a scratch copy, substitute probe.rs for pcb_route_auto.rs and debug.rs for pocket/inner.rs. Build the perf binary, copy board.kicad_pcb, board.kicad_dru and board.kicad_pro to a fresh directory and run with PROBE=1. The probe writes /tmp/ground040/candidate.kicad_pcb and exits without saving its input. The arena binary omits the probe.

```sh
export TMPDIR=/tmp CARGO_BUILD_JOBS=4 CARGO_INCREMENTAL=1 CARGO_TARGET_DIR=/dev/shm/limited/target
cargo build --offline --profile perf -p kelvin-cli -p kelvin-app --bin kelvin
PROBE=1 timeout 140 "$CARGO_TARGET_DIR/perf/kelvin" pcb autoroute board.kicad_pcb -o out.kicad_pcb --json --force
```
