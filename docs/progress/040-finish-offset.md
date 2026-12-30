# Short pair contacts

The candidate keeps the 2.5 mm cutoff. It moves contacts only across a centred, axis-aligned surface pad. It leaves the track radius inside the pad. A saved tail or a chip escape on any of the four pads disables the change for that link. The route adds no holes. Each track runs straight where the inset pads overlap. Otherwise it turns 45 degrees just before the wider end and finishes straight at the pad edge. The existing direct check tests each segment against the world and the new lines against the layer pitch.

## Geometry on Thor

On running kelvin-c-1, use `cd ~/finish/offset-design && python3 -B proof.py`. The script uses the stripped board, close-cost proposal, and the Thor note's offline sampler. It first replayed the note's exact FTDI and Wi-Fi constructions at 3.326 mm and 100%, and 4.29739 mm and 86.138%. It then restored the proposal and measured the general construction independently. Inputs were the recorded widths and 0.18 mm outer gap. The Rust code reads both from the layer style.

| Two-pad nets under the cutoff | Proposal mm / together | Candidate mm / together |
| --- | ---: | ---: |
| USB_FTDI | 3.47719 / 15.384% | 3.326 / 100% |
| WIFI_BT_USB_D | 4.43325 / 0% | 4.26591 / 86.829% |
| USBSS1_TX_C | 4.45024 / 4.566% | 4.32453 / 80.736% |
| USBSS1_RX_C | 4.93292 / 34.422% | No outward turn fits |
| USBC2_TX1 | 5.02397 / 7.863% | No outward turn fits |
| C2_CLK | No proposal | No width measured |

FTDI runs at y 78.100 and 78.645 mm. Wi-Fi runs at y 120.824 and 121.259 mm, then N turns from x 112.001 to 111.895 and finishes at y 121.365. The first design rejected Wi-Fi when one inset overshot the straight line by 0.001 mm. Clamping the second contact to the first line fixed it. The three substitutions give 81.10% across 144 proposals, up from 79.38%.

This is a geometry estimate. The script does not model existing escapes, adjacent copper, or the dense planner. The lead will check compilation, actual accepted routes, gaps, skew, and KiCad errors on c-1. No tests added.

## Junctions and controls

On c-1 the same scratch binary `bin/squeeze` produced a463dbb64c and 71.17% on Stickhub with the ordinary direct path (`runs/solo-stick`), and 910cc10ea9 and 41.61% with `DIRECT=1` (`runs/offset-stick`). Both closed 128/128 on four cores. The second result also reproduced on c-4 at two and four cores. The experiments used the same drill protection, so the regression comes from moving the contacts.

Each of the eight pairs has two sections. The change moved the contact for just one section away from the centre of the junction. On U2D the gap between the centrelines fell from 1.10 to 0.85 mm, still well above the intended 0.30 mm. The router had to abandon the paired paths to close the last ordinary connection. Keeping shared contacts fixed and moving contacts only on pairs with two pads per side restored a463dbb64c, 71.17% together, 128/128, no errors or broken groups in 19 s on `runs/anchors`. Use the `record.json` under stickhub and the `logs/stick-before` and `logs/stick-offset` proposals to repeat the comparison.
