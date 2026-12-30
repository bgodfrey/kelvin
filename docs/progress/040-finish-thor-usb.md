# Thor USB interrupt escape

On kelvin-c-1, start from the lead's full-artwork `/tmp/near75/right` board. Its only open connection runs from U56.23 to R283.2 on `/Recovery USB/~{USBC2_INT_R}`. The scratch directory `/tmp/kelvin040-usb` holds the original board as `base`, the extracted copper as `db`, the edit in `edit.py` and the result in `judged.kicad_pcb`. The coordinates below are in mm.

## How to find this repair

1. At the trapped pad, find the first via and parallel tracks that block the exit. Here the FAULT_N via and the nearer TX2 track leave 0.135532 mm of free copper gap. A 0.1 mm trace with 0.1 mm clearance on each side needs 0.3 mm. Round the 0.164468 mm deficit up to the next 0.1 mm grid step.
2. Try moving both tracks together that far. Keep their ends fixed, offset the diagonal bends for constant perpendicular spacing and shorten the adjoining diagonal where it meets the shifted straight. Check the entire swept route against the next pair. Here both TX2 tracks move 0.2 mm east and keep their 0.19 mm widths and nominal 0.29 mm centre spacing.
3. Sample via sites on the far side of the bottleneck on a finer grid. On the back, ID and FAULT_N run at y = 99.05 and 99.85. A 0.45 mm via between 0.1 mm traces with 0.1 mm clearance fits only from y = 99.425 to 99.475. Try the midpoint. Check every layer, including inner-layer stubs of neighbouring nets.
4. For a blocking through via, try joining its existing net on the opposite outer layer before searching for a replacement via. Drop the bypassed branch only if it has no other terminals. Route the open net between reachable via sites, then refill and compare all findings and connectivity with the input.

## Exact edit

Keep the FAULT_N via at (217.03, 100.55). Remove its In6 branch to (217.33, 98.65), that second via and the B.Cu chain from there to (216.23, 100.35). Leave the rest of the net. Connect the retained via on B.Cu through (216.93, 100.45) to the existing vertex (216.93, 99.85).

Replace the two F.Cu segments on each TX2 leg between the listed endpoints. All other pairs stay in place. The last three paths form the interrupt connection. Use 0.1 mm for both ordinary nets and 0.45 mm through vias with 0.1 mm drills at both ends of the In6 path.

```text
TX2_P F    (217.485532,101.849939) (217.485532,101.12) (217.685532,100.92) (217.685532,98.949939) (217.828002,98.80747)
TX2_N F    (217.775532,101.970061) (217.775532,101.240122) (217.975532,101.040122) (217.975532,99.070061) (218.033062,99.01253)
INT_R F    (216.43,101.35) (216.87,101.35) (217.43,100.79) (217.43,99.64) (217.24,99.45)
INT_R In6  (217.24,99.45) (217.65,99.86) (217.65,102.33) (213.13,106.85)
INT_R B    (213.13,106.85) (203.83,106.85)
```

## KiCad result

The private KiCad CLI ran `pcb drc --refill-zones --format json -o new.json judged.kicad_pcb` with a 440 s timeout. Compared with `check.json`, opens fell from 1 to 0. Both reports have 226 findings, including the same 3 courtyard overlap errors, 223 warnings and no dangling tracks or vias. No errors were added. The 5 connection-width warnings retain the same nets, layers and measured widths. KiCad named a different adjoining item at C156 (+5V, 0.0063 mm) and U28 (USBC3_CC_2, 0.0068 mm). Neither site changed. Project and rule files compare byte for byte with the input.

Each replacement TX2 leg has the same length as before to within 1 nm. KiCad found no open pair. The board-wide coupling score was not rerun. This is a scratch proof of the geometry. The automatic search above remains to be implemented.

Verified board SHA-256 `1852a9b14d18602784748e2ab20e6d1993e5cf05a848abc861e909d4c4e6d7dc`.
