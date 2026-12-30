# VME pair retention, 27 December

Retry the three routes lost at refill before starting ordinary routing. They were connected and worth 7.00 points together. Keep the other pairs fixed and vary the middle layer and via sites separately. Then repair missing leads before screening. Even if all 58 initial sections survived and the missing connections cost no extra length, their geometry scores only 93.2955%. The closed pairs need work too.

## What tend saved

On kelvin-c-1, `~/finish/runs/tend-full-v/vme`, copper prefix `74cad46639b`, the judge counted 153 opens, 30 on the 12 open pairs, and zero new errors. The last offer's 185 open jobs and the later search's 111 open jobs measure different states and units. The run timed out. Use the saved board and record.

I sampled both legs of each pair on the saved board at the midpoints of ceil(segment length / 0.1 mm) equal intervals, weighted by interval length, using the individual reaches from gauge. All 30 closed shares agree with the record to 0.0001. All 12 others have two open legs. The result is 28.158965 pair equivalents divided by 42, or 67.045154%. The closed 30 average 93.8632%. Perfect scores on the missing 12 give 95.6166%. Keeping today's 30 would require the other 12 to average 97.842%. Even one zero would make that impossible.

Tend lacks per-section geometry. I used `logs/first-v` before screening and `logs/glide2-v` after. Their ordered duo and label lines match. Glide2 and tend have identical harbour, earlycheck, partial and cut lines. After mapping layer names, all 808 tracks on the closed pairs match both companion logs by net, layer, endpoints and width. The other 30 pair tracks on the saved board give no credit. The rejected geometry below is reconstructed from those companions.

| Stage | Sections left | Pairs lost | Points if the lost geometry counted as closed |
| --- | ---: | --- | ---: |
| Initial | 58 | None missing from the plan | 0 |
| Early rules | 54 | CK 22–24 and BCLK_B1_DBG 57 | 4.40 |
| Connectivity | 42 | GTH_BCLK_B2 1–3, USB 11–12, SFP1 RX 17–18, MAIN 27–28, HELPER 30, SansDAC B1 37–38 | 12.74 |
| Refill | 39 | SFP0 RX 13, TX 15 and PCIE REFCLK 39 | 7.00 |
| First mesh check through both offers | 38 | SansDAC B2 section 35 | 2.11 |

Indices in the table refer to the original zero-based order. In glide2, `tearing {24}` after the first 16 removals maps to REFCLK (15 earlier removals). The guard then reports four isolated copper islands and drops both optical routes. In tend, the first `look` rejects compacted index 20, the long SansDAC B2 section. Both short 1.76 mm tracks from section 34 survive, the other 33 disappear. No `paired` line appears. All 54 `foreign` reports are isolated copper. In `pcb_route_mesh/judge.rs` the nearest pair can take the blame when no ordinary path is close enough. Confirm causality with a refill with and without the suspect section before removing it. Later `removed` lists include ordinary retries, not another round of lost pair trunks.

## Which retries can coexist?

I measured minimum same-layer segment distance minus both radii against the 808 retained tracks and earlier rows of this table. Each candidate showed zero opens in its own prepared pair. None had an individual logged pair rejection there.

| Source under logs | Pair | Tracks | Share | Minimum gap to other pairs, mm |
| --- | --- | ---: | ---: | ---: |
| water-v | PCIE REFCLK | 53 | 98.59% | 0.75145 |
| dike-v | BCLK_B1_DBG | 48 | 96.89% | 1.426095 |
| leanin-v | SansDAC B1 | 27 | 83.09% | 0.6708 |
| first-v | SansDAC B2 | 35 | 88.68% | 0.155 |

Together these would give 75.7891%. This is a pre-mesh segment check only. The logs omit vias. Check pads, holes, all rules, connectivity and pours again, then compare the full run with 153 opens. B2 already failed once after the mesh. B1 debug exceeded the 5 mm uncoupled limit by 0.4082 mm in tend. Dike approaches the transformer from the opposite side and uses L3 instead of L8. Water moves part of REFCLK from L8 to L10. Its average leg length rises from 150.21 to 151.13 mm.

Dike kept all three refill losses at 97.72%, 98.63% and 98.38%. Its optical trunks move from L3 to L5 but cross both retained CLKSYS legs. Its REFCLK crosses both PER_AC legs. Rim MAIN at 97.72% also crosses CLKSYS. Water MAIN crosses SFP1 TX. Replan around these specific blockers first. The original optical tracks clear the other 30 pairs by at least 0.7864 mm. Use the fill damage locations to move only the offending exit or span. In `pcb_pair/plan.rs` the harbour fallback blocks every via on a rejected route. A route with no new via gets no such retry. Tend's round zero count stays at ten across REFCLK.

## Pad access and lead repair

Five sections have one loose end in first-v. All five loose ends are on the front, even when the other endpoint offers six layers. The affected ends are the capacitor side of GTH B2 (3) and SansDAC B1 (38), IC3 on USB (11), the SFP1 RX pads (18) and IC60 on MAIN (28). In `pcb_pair/gate.rs`, loose gates carry one point per side. `End::inset` replaces the contact for single-layer dense ends. Keep both centre and inward contacts, and try landing on an already joined sibling track before falling back to a loose gate. MAIN's section 27 already connects IC60 to the capacitors. Score access to that entire group on each side.

HELPER has no loose gate. Its P net has a third, back-side 0.62 × 0.58 mm pad. The other two P pads are on the front. `ends.rs::matched` uses each point once and requires a common layer. The sole HELPER link serves IC18 and IC14. Queue the unmatched pad separately from loose ends. `couples::tips` only finds single exposed track ends outside pads and via centres. `stubs.rs::Surveyor::stubs` fans rays from those tips and pad centres. A branch to an interior segment needs an explicit landing candidate.

Tend has no lead pass. In aid's `pcb_route_mesh.rs`, `LEADS` calls `couples::join_leads(plan, original, inputs, spec, &mut couples, job)` before EARLYCHECK. It uses the mesh Spec and skips only timed nets among missing proposed connections. It appends every lead to the first matching section. Attribute it to the actual joined groups for retries. The global `!plan.windows.is_empty()` makes `screen` require completeness even for untimed pairs. Keep that publication check and retry incomplete pairs before it. There is no evidence of a missing pair designation or wrong track width here. All 473 outer and 752 inner first-v tracks match the board's 0.115 and 0.100 mm rules. The judge's reach is separate from KiCad's 1 mm maximum edge gap and 5 mm uncoupled limit.

Leanin joined 10 of 11 missing legs. MAIN P remained open. GTH B2 failed clearance at 0.1085 instead of 0.125 mm, USB failed at 7.7381 mm uncoupled, and SFP1 RX and HELPER then failed refill. Only SansDAC B1 survived, adding two sections and a potential 1.98 points. Leadin measured a 1.4087 mm B1 gap against the 1 mm limit. Retry the lead and its sibling together against these failures before changing the trunk.

## A small spread correction

The biggest closed losses in points are GTH B1 0.480, TURNCLK2 0.437, TTC DATA1 0.412, TRAFO1 0.357 and TTC DATA0 0.320. The four strobes together cost 0.865. The earlier contact note's TURNCLK2 and DATA1 starting shares still match tend.

On saved GTH B1, replace the two front verticals at x 177.5775 and 178.0725 from y 227.18 to 228.78 mm. Keep both ends. Move inward by 0.1275 mm over the first 0.1275 mm of y, hold x 177.705 and 177.945, then reverse over the last 0.1275 mm. This changes 79.8301% to 85.7226%, worth 0.1403 points. Against 10,584 front segments and 3,714 vias, excluding both nets, the changed P and N segments clear by 0.785 and 0.709675 mm. Opposite tracks stay at least 0.125 mm apart to nanometre precision. Pad clearance, refill and full DRC remain unchecked. The same construction on first-v SansDAC B2 and B1 raises their raw shares from 88.68 to 93.19% and 89.20 to 95.31%. B1 still needs its leads. In `direct.rs::shifted`, rank the pinched middle alongside the straight candidate even when the straight fits.

## Reproduce on kelvin-c-1

From the Mac use `~/kelvin-build/box-sh kelvin-c-1 --peek` with the following command as one quoted argument. The scratch script uses the parser and sampler from `pairs2.py`. It reads the saved board and companion logs. The mix and neck lines are counterfactuals.

```sh
cd ~/finish
for f in first glide2 leanin dike water rim; do
  python3 retention/check.py runs/tend-full-v/vme logs/$f-v runs/gauge/vme
done
grep -E '^(earlycheck|partial|cut |preflight|look |offer )' runs/tend-full-v/vme/router/log.txt
grep -E '^(lead |earlycheck|partial|tearing|cut |preflight)' logs/leanin-v
tar xOf aid-src.tgz crates/engine/src/core/pcb_route_mesh/couples.rs | grep -A40 'fn join_leads'
```
