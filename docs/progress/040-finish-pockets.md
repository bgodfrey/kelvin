# OpenRX pad escapes

The router now joins 134/136 on OpenRX. It closes NSS_A and leaves TXEN24 A and RXEN24 A open. A nine-net hand repair reaches 135 and a different routing order reaches 136 by hand.

## Final automatic run

Commit e44fd0942d on c-3. Run the commands in /tmp/pockets/build with a fresh output name. See /tmp/pockets/summary3, /dev/shm/pockets/3 and /tmp/pockets/gates. The box is paused. All 10 source checks passed. No tests added. The scratch target was 1.9 GB.

The router probes pad edges with the existing drill exclusion, identifies new traces crossing a via site and routes their connected segments together. It preserves widths and layers. It accepts a candidate only after the full check, connectivity readback and a refill that joins the target pads and retains prior pad groups.

OpenRX took 257.73 s, copper cc9d4864b6. The new vias are at (108.130, 109.365) and (109.300, 114.050) mm. The actual hole and copper clearances let the first site work by moving four surrounding nets, +3V3, TCXO_Out, DIO1_A and Net-(C25-Pad1). The minimum drill gap was 4.271 µm across 92 drills and 491 pad shapes. The separate KiCad 10.0.8 refill found the same two gaps, zero errors and all 92 baseline warnings with matching descriptions and item UUIDs.

Falera, PIC, sonde and mixer retained their baseline hashes, joins, warnings and drill counts in 79.31, 4.57, 0.64 and 4.40 s respectively. Mixer took 0.93 s longer in this sample. These single runs do not establish a speed change. All five passed full verification, refill and connectivity readback without a prefix check or stop. No lost joins, lost shapes, changed locked copper, new errors, new warnings or drill overlaps.

## First manual repair

Moving three traces together closed NSS_A on a copy of 45733c98aa. KiCad found 134/136 joins, zero errors and the original 92 warnings.

## Reproduce on kelvin-c-3

In /tmp/pockets, source /tmp/channel040/env and prepend /tmp/rxs to PYTHONPATH. Run `python3 manual && bash check ntrial`. The original stripped board is orig. It has 86 footprints and no tracks or vias. pic.png shows both sides of the routed board around the open pads.

The [single obstacle search](040-finish-rx-signal.md) ruled out removing any one segment or via. On the stripped input the opening beside U1.4 spans only 24 by 9 µm. The new via at (109.092, 114.051) mm displaces +3V3 and TCXO_Out on the front and DIO1_A on In4. The opposite via sits at (108.160, 109.390). The first trial crossed MOSI on In1, missed the supply via clearance twice and left a dangling clock segment. Going around SCK on In2 and extending the clock bend cleared all four findings. All 92 drills clear all 491 pad shapes, including custom polygons. Minimum gap 7.213 µm.

## Fresh baseline

Run `bash run` with fresh output paths, then `bash verify before`. The arena used /tmp/lp040/third-bin, two cores each on open and four each on loop, with a 900 s limit. All five had full checks, zone refill, connectivity readback and independent KiCad agreement. No lost joins, locked copper or shapes. No errors, new warnings or pad drills.

| Board | Joined | Seconds | Warnings | Vias | Copper |
| --- | --- | --- | --- | --- | --- |
| OpenRX | 133/136 | 265.69 | 92 | 90 | 45733c98aa |
| Falera | 235/235 | 86.98 | 143 | 155 | c7d4380cc3 |
| PIC | 86/86 | 7.60 | 63 | 0 | 1948740829 |
| Sonde | 48/48 | 0.92 | 25 | 1 | d211098089 |
| Mixer | 173/173 | 3.47 | 120 | 18 | 69b2d93e04 |

## Manual proof on the stripped input

The earlier /var/tmp/kelvin-040-rx-repair/finish copper closed all 136 joins but added five solder mask warnings under the rear RX lettering. Starting from orig, hybrid copies only segments and vias from that layout. It moves the R12.1 supply via to the baseline position. The five BOOT bends in sweep left one or two warnings. Moving the ground via down to (113.92, 104.55) shorted U7.13. Removing it left a ground island.

The island in g2 has a 32 µm band for a via beside U7. Moving the ground via and its attached track to (114.215, 104.580) and bending BOOT below the lettering closed the island with 92 warnings and no errors. The closest drill cleared U1.4 by only 0.701 µm. Moving that drill to the n134 position broke the RST_B hole clearance by 12 µm. A bend on In3 at (108.82, 114.30) cleared it.

Run `bash check ground5` in /tmp/pockets. SHA-256 78faf73d72e0c0021b92eea64498a0ec043660c4dd336ad10f91efd79aad2964. KiCad 10.0.8 refill found 136/136, zero errors, 86 library warnings, four edge warnings and two courtyard warnings. All 97 drills cleared the 491 pad shapes by at least 5 µm. Project bytes matched the stripped input. This proves feasibility with a different routing order. It does not prove automatic closure, manufacturing tolerance or RF performance.

The compare script checks each warning by type, description and sorted item UUIDs. ground5 and n134 both matched the baseline exactly. Removing segments and vias from ground5 left the original input S-expression unchanged. KiCad reported that Tokyo was absent and substituted Noto Sans. The project and mask text stayed unchanged.

The mixnets experiment starts with the three open nets from ground5 on 45733c98aa. Each time a new route conflicts with baseline copper, it replaces the entire conflicting net too. The four rounds added 14, 18, 5 and 1 nets. The resulting merged board (b94cc313b9) passed refill with 136 joins, zero errors and 92 warnings, but replacing 41 of 68 routed nets makes this unsuitable for local repair.

## Automatic trial

The first build routed 134/136 in 261.90 s, copper 0ed379d9e1. The search found seven blocked sites beside U1.4. The first failed to move a back-layer trace. The second joined NSS_A with vias at (109.100, 114.050) and (108.130, 109.365) and a path around MOSI on In1. KiCad refill and the arena agreed on two gaps, zero errors, the original 92 warnings and 92 drills clear by at least 4.271 µm. Falera, PIC, sonde and mixer kept identical copper in 83.23, 5.24, 0.87 and 4.54 s. No lost input joins, shapes or locked copper. See /tmp/pockets/summary1 and /dev/shm/pockets/1 on c-3.

The search found no via beside either enable pad with all existing vias in place. A southern exit would have to displace BUSY_A, RST_A or CHIP_EN and keep the back-layer connections to all three. Removing the west branch of MOSI between U1.9 and its via at (105.415, 115.030) lets CHIP_EN reach C28.1 directly. The two remaining MOSI vias can reach each other on each inner layer. This is a geometry probe.

## Southern exit for TXEN24 A

The local hand repair reached 135/136 on a fresh copy of orig. Only RXEN24 A remains. The board in /tmp/pockets/s11b has SHA-256 25bdbac4dac7b024df138778418879c0dd11cb303a5973f127ce0480c54a3749. Run `bash check s11b`. KiCad 10.0.8 found one gap, zero errors and the original 92 warnings. All 92 drills cleared 491 pad shapes by at least 7.213 µm.

Starting from n134, s7 replaces 26 MOSI segments and vias with three segments on In2 between the existing vias at (110.65, 110.25) and (114.19, 114.175). The back-layer corridor it frees carries RST_A to (104.92, 114.94). BUSY_A moves to (106.33, 114.01). TXEN24 leaves U3.19 on the right, passes between the pads and oscillator, then reaches (106.768, 113.66) and joins the existing via on In2.

The first BUSY_A bend missed hole clearance by 48.1 µm. The next trial s7b closed TXEN24 but split ground at U3.13 and C20.1. Sending TXEN24 left in s8b kept the split and added one clearance error. Moving the CHIP_EN via to (102.57, 115.8) closed ground but left CHIP_EN open. The s10 script uses (105.11, 116.3) and routes CHIP_EN on In3 from (106.85, 114.16). The exact script transfers only tracks and vias onto orig. This solution changes nine nets including the NSS_A repair. The automatic search moves traces around a new via. It cannot yet reassign existing vias or change the layer of a branch between two of them.
