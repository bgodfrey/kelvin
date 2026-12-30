# Long clock branch, 27 December

On kelvin-c-2, KiCad 10 checked a private copy of the 58-link proposal with the original project and rules. The original had 45 errors, 253 warnings and 499 unconnected items. CK ran apart for 7.4815 mm against a 5 mm limit. With the Rust long arm and the lead’s short-arm sketch, KiCad reported 45 errors, 252 warnings and 499 unconnected items. No report named CK. The open count alone cannot prove connectivity.

## What fit

Keep the original 0.225 mm pitch. Move the common U along its approach and move the exit along the outgoing diagonal in half-width steps. Restore P’s length by extending both sides of the U. Fit one outward fold on N for the remaining difference. The first clear candidate moved 0.15 mm and dropped the exit 0.60 mm. The N fold was 0.279533 mm high.

With no shift and a 1 mm drop, KiCad reported three extra errors, including a short to DQS_N0 and a clearance violation at DQS_N2. A 0.20 mm shift and a 0.70 mm drop left 0.0871 mm clearance to DQS_P0 against 0.10 mm required. Shifts of 0.15 mm passed at drops of 0.60, 0.65 and 0.70 mm.

Four N diagonals shorter than the track width account for 0.266152 mm of raw length. Excluding sub-width segments, the original inner paths measured 41.287269 mm P and 41.287268 mm N. The replacements measured 41.287268 and 41.287267 mm across 14 and 23 segments. Both ended at the original vias.

## Replay

In `/tmp/condense040` on c-2, `sh build` compiled the module with rustc against the cached engine library and copies of the engine’s private distance functions. The harness read `old/board.kicad_pcb`. Reversing the item order and omitting vias from the edit list both produced identical tracks. A second pass declined the repair. The final harness output matched the checked geometry byte for byte.

Run `python3 verify.py` with the box environment to combine the Rust tracks with the short-arm sketch and run the private KiCad CLI under a 105 s timeout with zone refill. Reports are in `old/r` and `rust/r`. The box is paused. Its shared 69 GB target predates this task and was left intact. No new repository tests.

The lead owns the module declaration, integration, full connected lengths and screening with both Rust arms. The via search only chooses a candidate. The normal checks still decide whether to keep it.
