# VME-WREN matched lengths, 26 December 2026

KiCad 10.0.8 can report different lengths on identical copper. Kelvin picked a path that passed both rules on the full board. Reversing the order of the copper records on a reduced copy made Kelvin report the same A9 failure as KiCad.

## Full board

I built Kelvin at `babef03e55` on kelvin-c-3. Evidence lives under `~/finish/length` there. The input SHA-256 is `f1ca91397b02279249796c159f45d05190367e1027b8d5127ad6d99ae487e075`. The project and rule files match the arena copies byte for byte.

All full reports below have 264 warnings, seven padstack errors and five isolated copper errors. The arena report in `../mixed-proof/arena/judged.drc.json` adds A11 at 42.4117 mm and A9 at 16.0482 mm. The minima are 42.5 and 16.5 mm. My arena replay in `save/k.json` adds only A9, yet the saved board matches the arena board byte for byte (SHA-256 `4b22e8f67cd04d959aa627d66aaf20a69832694808b5a9c9e94e9d3be26831cd`). The first refill without saving (`k1.json`) also adds only A9. The second identical refill (`k2.json`) adds neither. Kelvin reports neither in `kel/result.json`.

## Reduced copies

`reduce.py` kept the five footprints on A9 and A11 and their copper. In `small`, eight KiCad runs with the original rules reported 2, 1, 2, 1, 2, 1, 1 and 1 length errors. All eight flagged A9.

I raised only the two command minima to 52.5 and 26.5 mm in `probe` to print passing lengths too. `tiny` drops embedded files and unrelated pads, leaving eight pads. `reverse` reverses the 229 segment, via and arc records in `tiny`. The table combines 65, 30 and 10 KiCad runs respectively. These are observed values in mm. Other path orders remain possible.

| Net and endpoints | KiCad | Kelvin original order, 3 runs | Kelvin reversed, 1 run |
| --- | --- | --- | --- |
| A11 IC14 to IC13 | 42.2703, 42.4117, 42.8360, 42.9774 | 42.8360 | 42.9774 |
| A11 IC13 to IC5 | 16.8518, 17.4175 | 16.8518 | 16.8518 |
| A9 IC14 to IC13 | 42.8430, 42.8715 | 42.8430 | 42.8715 |
| A9 IC13 to IC5 | 16.0482, 17.0000 | 17.0000 | 16.0482 |

KiCad split the ten reversed A9 IC13 to IC5 runs evenly between the two values.

## Replay

Run in the box-sh environment on c-3. Use a fresh scratch directory for each input. Substitute `tiny` or `small` for `reverse` to compare. For the full arena command copy the top-level board files and add `--save-board` to the KiCad call on a separate copy.

```sh
cd ~/finish/length
scratch=$(mktemp -d "$HOME/finish/length/replay.XXXXXX")
cp reverse/board.kicad_{pcb,pro,dru} "$scratch/"
cd "$scratch"
for i in {1..10}; do
    timeout 240 "$KICAD_CLI" pcb drc --format json --severity-all --all-track-errors --refill-zones -o "k$i.json" board.kicad_pcb
done
timeout 420 ~/target/debug/kelvin pcb drc --format json --severity-all --all-track-errors --refill-zones -o result.json board.kicad_pcb
python3 ../stats.py k*.json
python3 ../stats.py result.json
```

## Path choice

KiCad's `pcbnew/connectivity/connectivity_items.h` inserts neighbors by pointer address with lower_bound at line 243. Kelvin's `connectivity/items.rs` sorts by ItemId. Both from_to_cache implementations search breadth first, checking membership in the current path and queued paths. A second visit to the destination replaces the first path before returning multiple paths. Both retain that path for rule matching. The matched-length providers merge tracks and optimize vias and traces in pads. I found no port correction that could reproduce every KiCad run.

For a conservative routing check, require every edge of the endpoint path to be a bridge in the contact graph. That proves there is only one simple path. A unique shortest path alone gives no such guarantee. This check can reject valid copper with redundant contacts. No routing policy changed here.
