# Fast signals in Checks

The Signal tab keeps its existing width and spacing checks. Check fast signals runs board.check_signals on a background board snapshot. Edit nets starts with the detected names checked and keeps the rows still while the user changes them. Check selected sends the exact list, including an empty list. Detect again drops the override. The list and warnings belong to this check only. Leaving Signal or editing the board discards them.

## Evidence on kelvin-c-2

In /var/tmp/040sigui, bash snap before used the pre-existing debug app with a private copy of StickHub, --scene checks-signals --at 1. I inspected before-1440x900-light.png, before-1440x900-dark.png, before-960x640-light.png and before-960x640-dark.png. The scene assigns USB 2 to a pair and selects the first width finding. Nine places differ on two nets. Grade D for the requested task in all four. There is no automatic check or editable list.

## App build and first input

d58d035b62 compiled on c-2 in 45.97 s. The shared target is 69 GB and /data had 465 MB free. I left the shared cache intact. The private /var/tmp/040sigui/compiler wrapper sends only the app binary to /var/tmp/040sigui and disables incremental output for that crate. Use the executable kelvin_app-228bf2c3e13aeadf there for this revision. The shared debug executable is an earlier build.

I inspected entry.png and click.png at 960 × 640 light, scale 1. Entry shows the button above all nine existing findings, grade A for the entry point. Rune open.json clicks fast-check at 0.55 s. At 1.5 s the panel reports that board.check_signals is missing, grade D for the incomplete flow. click.json contains fast-error. The engine change has not arrived. No test count change. c-2 paused.

## Integrated proof

App d58d035b62 with the four engine paths from 34f252d434 staged on c-2 only. No engine files in this branch. The shared volume was nearly full. The stage wrapper sent changed libraries to /dev/shm/040sig and the app to /var/tmp/040sigui. Cargo could not find the app library in the redirected directory. I replayed its final rustc invocation with link.py, the corrected library path, CARGO_PKG_VERSION=0.2.6 and CARGO_MANIFEST_DIR set to the app crate. The resulting executable replaced the pre-query executable above.

Under /var/tmp/040sigui on c-2, run python3 proof.py fast-net-/D+ auto pick edit toggle apply reset back then python3 verify.py with the box-sh environment. The fixture is a private StickHub copy. Rune replayed pointer clicks by key in checks-signals at 15 fps and scale 1. Each capture starts afresh and replays the preceding steps. verified.txt records 28/28 expected accessibility states, seven each at 960x640 and 1440x900 in light and dark.

I inspected the PNGs named {auto,pick,edit,toggle,apply,reset,back}-{960x640,1440x900}-{light,dark}.png, including the full pick-960x640-light.png and pick-1440x900-dark.png. Matching .events, .log and .json files hold inputs, timing and the Rune tree. Grade A for this pointer task in all four variants. The list scrolls independently of the fixed actions. The selected row shows the net, layer, measured gap and coordinates together. The board stays visible and the check leaves the original nine findings available.

Check fast signals found 16 nets and 29 warnings. Picking the first highlighted the row and moved the board to the yellow marker on /U1D- at X 153.605 mm, Y 102.830 mm. In stickhub/StickHub.kicad_pcb lines 40385–40392, net 19 on F.Cu runs from Y 104.06434 to 101.594949 at X 153.605. Its midpoint is 102.8296445 and length 2.469391 mm, matching the displayed 2.47 mm. Edit nets showed 16 checked. Clearing /D+ left 15 selected with the row still in place. Check selected returned 28 warnings. Detect again restored 16 and 29. Back restored the original Signal list.

Keyboard-only use, an empty override, filtering and explicit rule rows were not exercised. This engine revision returns an empty rules array. The detector exam is separate. c-2 paused.

## Board rules and the empty selection

On c-2, the integrated build at af31225688 showed zero findings in `/var/tmp/040sigui/int/before-19-clean.png`. The automatic check was correctly quiet. The KiCad 11 rule should have flagged the 80 mm trace. The command reported it and the app omitted it. The board snapshot used by the background task copied the board but lost its rules.

After copying the rules into that snapshot the explicit error appeared alongside the automatic warnings. The first source check caught three violations in the panel. Use the same typed signal result in the app and command, the current coordinate units and the normal net display. All ten checks then passed on c-2. No budget or test count changed. The CLI and editor both use the same detection and rule code.

On 26 December I inspected `before-19-clean.png`, `after-19-clean.png`, `empty-01-fault.png`, `fixed-01-fault.png`, `fixed-select-01-fault.png` and `fixed-filter-01-fault.png` at 1120 by 720, light. Grade D before the rule fix, A for the corrected pointer and filter flow. The 80 mm error points at the end of the wire. The other board shows two amber warnings and one red rule error on the gap. Selecting the error centres the view at 32, 20 mm. Clearing the last automatic net leaves that rule error. Filtering for XYZ shows no matching nets. Filtering for ddr finds DDR_CLK, and Tab then Enter unchecks it. This exercises the keyboard from the filter, not every step from a fresh launch.

From the same directory after the staged Cargo build, repeat with the following commands. `check-final` holds the ten checks. Inputs are private copies of native cases 01 and 19. The stage wrapper `../stageint` sends only fresh Kelvin objects to private output directories.

```sh
python3 case.py fixed 01-fault fast-warning-2
python3 case.py fixed 19-clean fast-warning-0
python3 case.py fixed-empty 01-fault fast-edit fast-net-DDR_CLK fast-apply fast-warning-0
python3 case.py fixed-filter 01-fault fast-edit fast-filter text:XYZ
python3 case.py fixed-select 01-fault fast-edit fast-filter text:ddr key:Tab key:Enter
```
