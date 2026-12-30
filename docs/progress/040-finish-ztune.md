# Zynq length tuning

On kelvin-c-4, `~/finish/ztune` holds the scratch build, scripts and logs. The source is a copy of `../zgap/src` with the same experimental pair selection and stacked-pad logic as the earlier draft tests. The checkout has no router edits.

The plan stores the chosen gap and discards the maximum. A preferred gap cannot stand in for that limit. The open board has rules with a 0.1500 mm preference and a negative maximum (unlimited), as well as Free IO rules with a 0.1800 mm preference and maximum. The scratch build reads the active maximum for each net and layer at the planner's ordinary location. It leaves the flat top in place unless the chosen gap plus the proposed height exceeds that maximum. It builds both legs from one rounded displacement to keep the tips on the original line. Local exceptions still need the geometry check.

Each run uses the open `zynq7035-hardware` board, four cores, 900 seconds and the arena's independent KiCad 10.0.8 refill and check. Run `python3 report.py ../runs/{stack-base,z-link,z-plus}` from the scratch directory. KiCad stops listing open connections at 499. The arena splits the nets into groups above that limit and checks the total against its own count.

## Final boards

Use stack-base as the control. Only constrained-link tied its 446 open connections. It closed eight of 109 pairs instead of one. Five of its seven closed Free IO pairs still differed by more than 0.1500 mm on the arena's pad-to-pad metric. The broader search added three errors and a warning. No source variant is ready to merge.

| Run | Open of 1,243 | Closed pairs | Side by side | New errors | New warnings | Wall s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| stack-base | 446 | 1 | 0.33% | 0 | 0 | 916 |
| z-link | 447 | 2 | 1.03% | 0 | 0 | 917 |
| z-plus | 530 | 3 | 1.74% | 0 | 0 | 915 |
| tri | 453 | 3 | 1.85% | 0 | 0 | 910 |
| both | 494 | 20 | 15.80% | 0 | 0 | 913 |
| small | 453 | 3 | 1.85% | 0 | 0 | 912 |
| large | 507 | 7 | 4.94% | 0 | 0 | 909 |
| constrained-link | 446 | 8 | 5.88% | 0 | 0 | 921 |
| constrained-plus | 492 | 17 | 13.33% | 3 | 1 | 919 |

All six trials hit the time limit. The second count agreed in every case. No trial broke a joined group, lost locked copper or dropped a shape. The independent check on constrained-plus flagged PL_DDR_CKE_S0, PL_DDR_CAS_B_S0 and PL_DDR_CAS_B_S1 for length and L1_SIGNAL for a copper sliver. Total length findings stayed at 199. Comparing individual findings caught the three changes.

## What the drafts missed

The two controls use the earlier binaries. `tri` tries triangles everywhere and `both` also filters entrances against the preferred pitch on the larger pair set. The rule-aware tuner alone (`small`, `large`) reduced the initial 70 and 166 gap warnings to 15 and 33. Checking overlapping parallel legs against the layer maximum at entrances (`constrained-link`, `constrained-plus`) reduced those to zero and seven. The small draft still had 146 clearance, one hole clearance, 34 width and 55 length findings. Only seven of ten proposed Free IO pairs survived. Of 60 initial proposals in the old z-link draft, 13 reached the mesh. With constrained-link, 52 proposals lost 36 to connectivity and six to preflight.

In constrained-plus, 103 proposals lost 35 to connectivity and 44 to preflight. The 24 links covered 22 pairs. Two warnings on PL_B35_L15 measured 2.4711 and 2.9655 mm against the same exit. PL_DDR_REFCLK crossed links 13 and 14 at 1.3242 mm. PL_B35_L10 had parallel diagonal exits at 0.6171 mm. PL_B13_L11, PL_B35_L18 and GTX_B112_TX3 measured 2.9185, 0.4087 and 2.4362 mm. The entrance filter cannot see the entire assembled path. The first mesh verdict took 326 seconds and still had 148 clearance findings. The final report attributed 231 failed attempts to no path, versus 122 on stack-base. The cause counts overlap.

All six results had zero acute joints on comparable nets. Across the judged boards, every segment was axis-aligned or diagonal within 1 nm. Triangles introduce right-angle tips. The scan found 91 right-angle two-segment junctions on constrained-link versus 64 on stack-base. On constrained-link the seven closed Free IO pairs matched summed track lengths within 1 nm, yet PL_B35_L17 differed by 0.240644 mm between pads. The arena counts layer changes and can shorten paths at copper contacts. KiCad reported no new skew violation there.

In both and large, the turn on PL_B12_L15_N at (121.482, 99.365) mm lies inside J2.75. Its two 0.023335 mm legs join points only 0.033 mm apart on a 0.09 mm track. Copper already joins them across the bend. Both also put a turn inside J2.71. Neither constrained run showed that pattern on the checked Hirose pads. Before accepting a detour, exclude copper already joined by the pad or track width and measure the connected path again.

## Reproduction

Use `--peek` on kelvin-c-4. In `~/finish/ztune`, run `python3 report.py tri both small large constrained-link constrained-plus`. Repeat with `measure.py`, `pads.py` and `draft.py`. The arena logs and judged copies sit under each run name. The scripts `edit.py` and `entrance.py` made the scratch changes. The five separate `*.rs.diff` files let the lead inspect the planner, rule lookup, style, tuner and entrance changes independently. The tuner needs the other three rule plumbing edits. The entrance change is separate.

From that directory use `bash run NEW_NAME "$PWD/bounded"` or substitute `constrained` for the entrance check. Prefix the broader runs with `MORE=1 CROSS=1 SOLOEXIT=1`. Use a fresh name and log in the background. The wrapper sets ADD, STACK and REASONS, runs the arena under a timeout and copies results from temporary storage. The private 11.9 GiB build target was cleaned after saving both binaries. The shared target and earlier evidence remain intact. The box is suspended.
