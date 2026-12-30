# VME debug clock, 27 December

Keep section 57 on L8. Changing three top-layer pad contacts cut BCLK_B1_DBG’s uncoupled length from 5.4082 to 4.8341 mm against KiCad’s 5 mm limit. Both legs still connect. The other 57 sections, all four clock vias and the order stayed fixed.

## Why first-v failed

The longer N leg spent part of its length turning inside the capacitor pad and running to the middle of the transformer pad’s near edge. P turned too late to share as much of N’s vertical run as it could. The edits shortened N by 0.445243 mm and added 0.128905 mm of parallel overlap. Summing each segment’s length truncated to nanometres gives N 107.239033 to 106.793790 mm and P 104.979498 to 104.834823 mm. These totals exclude via barrels.

Before discarding a connected pair, try clipping its last two segments to the pad rectangle inset by half the track width. Project the straight onto that rectangle first. Then slide the diagonal along the straight, keeping its slope and checking clearance to the other pad and leg. Score both legs together. Moving P’s turn all the way to the original contact left just 0.0341 mm to C482 and 0.0327 mm to N against a 0.125 mm minimum.

The following points reproduce the passing case in mm. They are measurements for replay.

- At C482 remove N’s first diagonal. Start the vertical at (177.297175, 215.397500) and keep its far end.
- On P remove the first vertical. Start at (177.922500, 215.505325), turn at (177.537175, 215.120000) and continue to the original vertical’s far end.
- At TR3 extend N’s vertical to (157.012322, 308.274822). Finish diagonally at (157.885000, 309.147500). Leave P alone.

## Evidence and limits

On kelvin-c-1, scratch directory `/tmp/kelvin-debug-clock` holds copies of `~/finish/logs/first-v` and the board, project and rules from `~/finish/runs/base/vme/router`. Run `bash run before`, `bash run after`, then `python3 diff.py before after` and `python3 graph.py`. Each directory gets its own board and a private `timeout 120 "$KICAD_CLI" pcb drc --refill-zones --format json -o drc.json board.kicad_pcb`. The separate `measure` copy has byte-identical after copper and a 4 mm reporting threshold on both layers so KiCad prints the passing value.

The log has 1,225 tracks and no via records. I reconstructed 94 through vias at same-net endpoints shared by distinct layers, one endpoint per layer. Diameters and drills were 0.4/0.2 mm under FPGA and DDR and 0.6/0.3 elsewhere. The replay gave 308 reports before and 307 after. Both include two DDR CK length errors at 19.2868 mm against 17.5 mm absent from the earlier 306-report run. The original via records remain unverified.

Comparing report multisets by type, severity, description and sorted full items including UUID and position removed only the debug clock warning and added nothing. Both had zero clearance reports, the same ten dangling tracks and the same 499 unconnected items. Neither clock leg had a dangling or open item. Each leg formed one continuous chain through two vias with both tips inside its pads. This proves the edit on first-v. Other orders and retention after ordinary routing remain untested.
