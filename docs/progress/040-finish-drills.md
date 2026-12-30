# OpenRX drill clearance

OpenRX now keeps all 88 via drills clear of pads and retains the same six gaps. The previous route drilled into TP2.1. The pad itself joins the layers there. In a scratch copy I removed only that via and KiCad 10.0.8 still found six gaps, zero errors and the same 92 warnings after refilling.

## Evidence

On kelvin-c-3, work in `/tmp/drills040`. The copy from c-4 is `retry` (copper 47b7c0af75, input 71374004a1). The 0.35 mm via at (104.02, 115.435) joins a 0.09 mm In3.Cu track to a 0.09 mm F.Cu track on U1-U0TXD. The 1.9 × 3.5 mm plated pad at (103.84, 117) has a 0.475 mm corner radius. The drill lies entirely on the straight part of the pad, 0.085 mm inside its top edge at the closest point. The four smaller plated pads nearby have separate holes.

Run `PYTHONPATH=$HOME/finish/openrx:$HOME/finish/openrx/lib python3 audit.py retry/judged/judged.kicad_pcb`. The script compares each drill disk to each pad using distances to points, lines, rectangles and filled polygons, including corner radii and half the polygon stroke. It rotates pad positions with the footprint and uses the absolute pad angle for the shape. Of 89 vias against 491 pad shapes, only that via overlapped. The nearest drill cleared the four custom pads by 0.471953 mm. The deletion experiment is in `no-via/check.json`.

The arena score counts via centres in surface pads only. Kelvin's fabrication advice checks centres on all shared copper layers. Neither measures the drill edge. The arena passes `--json --force --max-seconds 900` to the router. Force permits saving an incomplete result for judging. It grants no permission to drill pads. The retry used two cores and no extra router arguments.

## Result

`ViaBan::of` now checks the plated pad outline on each distinct copper layer with the drill radius plus 0.005 mm for polygon error. The via ring may join same-net copper. Hole spacing, surface and connector margins, trace sizes, clearances and acceptance checks stay unchanged. No fallback or new tests.

On kelvin-c-3, build the baseline de2ea95b76 and the change with `CARGO_INCREMENTAL=0 cargo build --offline --profile perf -p kelvin-cli -p kelvin-app --bin kelvin`. From the checkout set `d=/tmp/drills040` and `v=base` or `v=drill`. Run `KELVIN_ARENA=$HOME/finish/slots/arena ~/target/debug/xtask router-arena --set open --board openrx,falera --cores 2 --jobs 2 --limit 900 --no-pictures --kelvin $d/$v --out $d/run-$v` with a fresh output directory. The recorded runs remain on the paused box.

- OpenRX reproduced 47b7c0af75 and the overlap in 288 s. The change gave 34893a66d2 in 229 s. Only U1-U0TXD changed. Two In3.Cu segments replace three segments and a via. All five segments are 0.09 mm wide. The nearest drill clears TP2.1 by 0.219512 mm and the minimum across all pads is 0.073698 mm. Both counts give 130 of 136 joined. Three +3V3 gaps, TXEN24 A, RXEN24 A and NSS_A remain.
- Falera kept c7d4380cc3, all 235 connections, one complete pair at 100% together and 155 vias with zero drill overlaps. The first runs took 85.12 and 76.09 s with a build during the baseline. Concurrent repeats without a build took 70.48 and 69.70 s in `repeat-base` and `repeat-drill`.
- All four primary runs reported full checks, refilled zones, connectivity read back, no prefix check, no stop and no Kelvin warnings. The arena found zero broken joins, lost shapes, lost locked copper, new warnings or new errors. In the evidence directory `bash check.sh run-{base,drill}/{openrx,falera}` refills separate copies with a 60 s timeout and private KiCad 10.0.8. Both versions had zero errors, 92 warnings on OpenRX and 143 on Falera.

Only these two arena inputs were available on this box. Other boards and pad shapes remain unverified.
