# Routing through two vias

Windows headless D3D12 on the Intel UHD 770, private copies of pic_programmer, motion and button events plus X, V, Esc, Shift, B, Undo, Redo and Save. Files below are under output/feel-033/implementation in the original checkout.

## Picking the end of a route

The previous build left a 0.3316 mm gap when the pointer touched a track at (860, 530) but the rounded cursor fell outside it. KiCad 10.0.8 checks the raw mouse position first in pcbnew/router/pns_tool_base.cpp. The Windows replay now joins the track there and at (861, 530). The miss at y = 529 still misses. Held Shift bypasses the magnetic pick. Keyboard and command callers that supply only a grid coordinate keep their existing behavior.

I inspected pc-via-original, pc-via2, pc-via5/{first,next,via-off,via-imperial,via-dark,held-click} and pc-via6/{route-pair,route-head-xs,route-pair-small,guide-detailed,on,undo-on}. The via preview shows the destination layer, actual diameter and hole before the click. The tool keeps the width and route length visible. The inspector holds the less frequent measurements. Grade B. The original demo uses technical layer names and the compact preview still depends on the inspector for some measurements.

## Check the copper after saving

In pads_via.py I removed the 8.255 mm B.Cu segment between P3 pin 32 and C7 pin 1. With B.Cu active I started at P3 with X, used V before each of two clicks, clicked the destination pad and left the tool. The saved result has seven joined segments, 12.119753 mm total length and two 1.6 mm vias with 0.6 mm drills. They cross to F.Cu at (193, 69.5) mm and back at (194.383261, 72.383261) mm. A direct route without the detour restores one 8.255 mm B.Cu segment. Cancelling before the first via leaves the file alone.

Originally the filled ground zone stayed clean in the editor but intersected the new route on disk. The extended route session test failed before the correction in logs/zone-route-red.log. The separate raw-pointer failure is in pointer-negative.log on the Linux worker. After the correction 95 selected Windows tests passed, 3 ignored, in logs/zone-green.log. No increase in test count.

Manual refill by B and by the contextual Refill zones button, automatic refill enabled in Preferences, and Redo all saved identical boards (SHA-256 prefix e7f55f107102e07f). Automatic refill belongs to the route. One Undo restores the 643,236 input bytes (1914196d372ca746). Manual refill is a separate action. Undoing just the fill restores the route and the refill prompt. Undo during a pending refill drops that result.

I reran verify_refill.py pc-via6 against the saved boards. The Linux file check with refill disabled went from one open connection to none. Two clearance errors on the stale pour disappeared. The 41 existing library warnings matched the untouched demo. This checks the fixture, not a full oracle sweep.

I inspected pc-via7/{auto-undid,auto-show,manual-show,zone-undid}. The message names Routing or Fill all zones, Show goes to the affected objects, and Back returns to the previous view. Grade B. A large automatic refill can select the zone as well as the new tracks. Physical trackpad, pen and a live monitor change remain untested.

Windows replays completed 47/47 for pc-via2, 36/36 for pc-via5, 25/25 for pc-via6 and 14/14 for pc-via7. All 11 source checks passed on the last run.
