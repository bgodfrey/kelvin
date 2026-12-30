# Delay limits on the 463-open Zynq result

Try the six single-ended PL DDR control links between net ties first. Each has two pads on one layer, no skew rule and a 7 ps window outside the 199 listed length failures. A single detour meets each window on paper. None has passed an obstacle or refill check.

## Which joins can stand alone

On c-4 the judged board has 463 gaps on 437 nets. Of these, 368 gaps on 351 nets have an absolute delay window. Six more gaps on four nets have time skew alone. The remaining 89 comprise 40 with distance skew and 49 with neither timing nor distance skew.

| Absolute delay rule | Nets | Gaps | Gaps on a listed failure | Matching requirement |
| --- | ---: | ---: | ---: | --- |
| DDR net ties | 108 | 108 | 91 | Independent under the matched-length check |
| eMMC and QSPI | 13 | 30 | 30 | One whole net at a time, including all branches |
| DDR data and strobes | 88 | 88 | 88 | Eight groups of 11 |
| J2 | 62 | 62 | 0 | 31 pairs within 2 ps |
| J1 and bank 35 | 80 | 80 | 0 | 40 pairs within 0.15 mm |

Thus 138 gaps on 121 nets have independent timing windows and 230 need matching for full compliance. REFCLK and SYSCLK add two pairs with four and two gaps respectively, each within 2 ps. An independent window says nothing about differential spacing. In particular the four net-tie clock skew rules select N alone. In `pcb/drc/matched_length.rs`, `matched_rules` evaluates one item without B, and `check_skews` needs both polarities in the same rule. The A/B clock length selectors do not replace the individual windows here. Keep the clocks paired for routing.

The [report limit](040-finish-limited.md#the-last-available-place-in-the-report) matters more than the raw count. Of 199 listed nets, 192 have 209 gaps and seven have no gap. With the same judge and the isolated H16 pad unchanged, clearing any listed failure exposes another. That leaves **17 independent gaps outside the list**, all PL DDR, comprising eight S0, eight S1 and one TAP1. Twelve are single-ended S0 or S1. The four clock halves still have pair geometry. The tap misses the centre-to-centre bound below. This is a limit on clearing errors under this comparison, not on connecting copper.

For DDR bytes, 68 of 88 members already fail skew. Meeting any minimum forces all currently clean members of that byte to move to avoid a new skew failure. I reproduced the [member list](040-finish-limited.md#which-signals-must-move-together). Only PL0 DQ0, PL2 DQ20 and PL3 DQ27 could move alone by that weaker test. All three are listed length failures.

## Arrival bounds

I used the four allowed signal layers in order. Their heights are 0, 0.253238, 1.311148 and 1.564386 mm. The nominal 1.589786 mm includes both masks. See `pcb/board_stackup.rs::layer_distance`, `pcb/length_delay/length_delay_calculation.rs` and `tuning_profile_parameters_user_defined.rs`. Height is enabled and no profile overrides a via. A full traversal costs 10.694143 ps at 6.836 ps/mm. A via that only carries the signal to an inner layer pays for the used span.

For each layer, multiply straight pad-centre distance by its profile delay per mm and add the vertical cost from both endpoints to that layer. Take the minimum and add all pad die delays once. A through pad can start on any layer. This is the optimum in unobstructed continuous space because all horizontal travel can move to the fastest layer visited without increasing vertical travel. For a 45-degree path use the larger coordinate difference plus 0.41421356 times the smaller. For branched storage nets take half the shortest closed tour through all pads using those pair costs, then add package delay once. Doubling a tree gives a tour, so this is a lower bound. All 192 listed pad-only delays agree within 0.005 ps of the printed values.

| Group | Smallest margin to maximum, straight (ps) | With 45-degree turns (ps) |
| --- | ---: | ---: |
| PL / PS bytes | 17.403 / 21.118 | 11.862 / 18.018 |
| S0 / S1 | 89.181 / 23.563 | 86.823 / 22.566 |
| Storage | 41.008 | 32.168 |
| J1 / bank 35 | 114.858 / 74.304 | 111.194 / 66.161 |
| J2 | 42.613 | 33.635 |
| Four taps | −0.072 | −0.085 |

Only PL_DDR_CAS_B_TAP1 exceeds its maximum. The centres differ by 0.4046 and 0.4118 mm. Even at 6.188201 ps/mm the straight path takes 3.57248 ps against 3.50. A full trip from front to back and back also rules out PL_DDR_DQS1_P (259.986 against 256) and PS_DDR_DQ9 (255.270 against 255). These exclusions apply to continuous measured centre paths. KiCad can count off-centre contacts differently, clip track ends and truncate each measured item. Do not prune arbitrary copper by these estimates. The 45-degree column assumes the measured path retains those angles.

J2 package delays range from 92.488 to 190.3045 ps. Equal board delays alone would fail 17 pairs, exactly the 17 current skew findings. In each such pair, routing the slower member alone would leave the same faster member in violation and worsen its skew. That is no repair. All 31 pairs have room for equal arrival in the relaxed model. Only five meet both windows and skew at their respective shortest 45-degree distances, B12 L01, L02 and L15 and B13 L07 and L08. On B12 L04 the N package takes 10.5415 ps longer. P needs at least 8.5415 ps more board delay than N. The two shortest estimates are 316.365 and 306.809 ps, leaving P at least 7.556 ps to add if N stays fixed.

## One search change

Keep time values separate from the distance windows in `core/pcb_route_spec.rs::windows`. For an independent two-pad same-layer candidate, convert its remaining delay interval to extra distance on that layer before choosing a detour. Try both sides and slide the detour along the run. Remeasure the complete net with the existing calculator before the ordinary guard and judge. The earlier fitted trial covered bytes and storage. These six S1 links need neither group negotiation nor vias.

I used 2 mm straight leads and four 0.4 mm corner cuts. For longitudinal span y, lateral offset x and excursion h toward the offset, length is y + 2h − |x| − 1.6(2 − √2) mm. Solving for the middle of each window and rounding h to a nanometre gave these results.

| PL DDR S1 | Layer | Excursion mm | Arrival ps | Window ps |
| --- | --- | ---: | ---: | --- |
| CAS_B | L6 | 1.797350 | 101.56 | 98.06 to 105.06 |
| CKE | L6 | 2.060605 | 105.11 | 101.61 to 108.61 |
| CS_B | L1 | 2.855708 | 104.99 | 101.49 to 108.49 |
| ODT | L1 | 2.856516 | 105.00 | 101.50 to 108.50 |
| RAS_B | L6 | 2.052559 | 105.00 | 101.50 to 108.50 |
| WE_B | L3 | 2.021108 | 104.57 | 101.07 to 108.07 |

On kelvin-c-4, run `cd /tmp/delay-limits040 && python3 -B report.py` through `--peek`. The script reads the judged files under `/dev/shm/free040/turn-open/zynq7035-hardware` and writes `nets.tsv` with one row per open net, gap count, rule family, skew, listed status, package delay, window and both bounds. Only the Python calculations ran. The next experiment should compare accepted same-layer candidates with and without the detour against identical occupied copper, then check the uncapped length results and the full arena verdict.
