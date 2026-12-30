# Editor workflow, released in 0.3.2

The owner approved the 12 before-and-after workflows on 29 December. Integration starts at b670284999 on ux/editor-feel-033. The shared main checkout is behind upstream and contains unrelated work. Leave it untouched. The approved scope, 80 released captures, 12 concepts, input events and plugin worksheet are in the original checkout under output/feel-033.

## In progress

- Integrated selection, command search, clipboard placement, value traversal, input fixes, labels, View only, grouped Checks, safe grid alignment, Undo, draft recovery, [wiring and copper feedback](feel033-wiring.md), [routing and refill](feel033-routing.md), [placement](feel033-place.md) and [board rotation](feel033-rotation.md). Evidence and known limitations follow.
- [Responsive panels and project view memory](feel033-workspace.md) work in single and split views. The title bar, coordinate parser and [first launch](feel033-start.md) have working passes. The [proposal review](feel033-review.md) pass covers the keyboard, mouse and stale results. Finish startup writes, setup values and plugin tasks, then replay the integrated candidate.
- Replay the saved inputs on b670284999 and the candidate using private demo copies. Record real screenshots, failed paths, accessibility output, checks and any platform limitations. A generated mockup does not prove behavior.

## Evidence

The released Windows 0.3.1 reference is 490a64003e. The app tree of b670284999 matches the inspected source 031b05b1b2. Reproduce the issues on that candidate before calling them fixed.

## First implementation pass

Rendered 27 of 27 unmodified scenes on Linux. The board and schematic, inspector, narrow context menu, overlapping VCC tracks, Undo across a jump, routing, placement, split Checks and proposal review all have a PNG and a tree. Find them in output/feel-033/implementation/before of the original checkout. The build has 1,513 registered scenes, two more than 0.3.1. The smoke runs use isolated copies of pic_programmer and CM5_MINIMA_3.

The first pass adds the short footprint menu, contextual action search, a track preview with cycling, grid nudges through the router, assignable fine nudges, selection traversal and explicit label completions. The review bar now opens findings before accepting a risky proposal. The first Windows source scan passed nine of eleven gates. Theme spacing, number contrast and two reduced file sizes need a recheck. The first Linux build exposed a schematic field lookup error which has been corrected. Both builds and interaction checks remain in progress.

## Windows replay, first build

The first native build took 8 min 17 s. All 11 source gates passed on the next revision. The first replay of 33 inputs on the Windows DX12 build b82e8eb0 wrote 31 images and accessibility trees in output/feel-033/implementation/pc-work1 of the original checkout. The long fine-nudge palette input timed out after 140 s. The next-issue target was absent. A completed render alone says nothing about whether the action worked.

- C1 moved from 110.4900 to 110.9900 mm and Undo restored 110.4900. Double-clicking the printed board value opened the editor. Enter changed the canvas and both inspector rows to 220uF. Cancel and Undo both showed 100µF on the canvas and in the inspector.
- The first key of “move” reached the context search. All eight commands fit the small window. The schematic replay committed R1 as 220k, focused R2 and returned to R1 with Shift+Tab. Selecting the third row jumped to R10. The V suggestion only became VCC after an explicit choice.
- Tab traversed the menu bar at an ambiguous VCC junction. Hover now passes nearby copper through the same candidate filter and order as a click. Review also threw away local findings because whole-board rules were excluded. A scoped report now retains the findings and labels its scope. These corrections need another replay.
- The 20 pinned archives match the catalog hashes and sizes. Seven include IPC manifests. Each archive references wx somewhere in its Python sources. This is a static observation. A clean install and actual operation must be verified separately.

## Picking, movement and review

Windows DX12 build 5e207ea4 passed all 11 source gates and rendered the 29 inputs in pc-work3. I checked the PNGs and accessibility trees. See the input events and file hashes in index.json in that directory.

- The first hover used the navigator's position during opening. Projecting the pointer into the current pane now shows 5.0800 mm, then 5.7150 mm with Tab. A click selected that segment, from Y 78.7400 to 84.4550 mm. A fresh click still showed both candidates. A second Tab returned to the first.
- The palette moved C1 from X 110.4900 to 110.5400 mm for a tenth of a step. Two ordinary steps reached 111.4900. A field kept its arrow key. Both 1/16 in and a decimal value showed 1.5875 mm. The long-input replay previously pressed Enter before typing finished. It now waits for all characters.
- The three selected schematic values finished at 220k, 3.3k and 4.7k. The long value fitted the narrow dark field. An empty label showed an error with the caret retained.
- Clicking Review 51 issues and using its shortcut each opened the list beside U2. The narrow view kept the board visible and the decision buttons reachable. Show next focused issue 2. The first targeted test run passed 1 of 3. I fixed the keymap conflict check and local report handling, then all 16 targeted tests passed, including stale acceptance and menu reachability. Logs are in implementation/logs.
- The native Windows package manager installed all 20 pinned archives, listed their versions and removed all 20 in private profiles. Missing and invalid files and cancellation have separate captures. This PC has KiCad and Python. These results do not verify running the plugins on clean systems.
- Both local Macs lack the free space required for compilation. Offstage refused a standalone Mac because the remaining credit only applies to CI. No sandbox started. Recheck local capacity before the final platform pass.

Next, verify input interruption and focus, cover board value traversal, integrate the other branches, then repeat the interaction checks against the combined build.

## Board value traversal and input

Windows build e2456854 rendered all 23 inputs in pc-batch2. Tab moved from R1 to R2 and Shift+Tab returned to 220k. Clicking R10 jumped to the third part. Done kept all three new values. Escape retained the first edit and dropped only the open draft. Undo restored R10 alone. The board editor says that the schematic stays unchanged. An empty value is legal in these files. The next iteration must avoid showing an empty result as a dangling separator. The old R1 toast was still on screen after R10 changed. Check this again with the Undo changes.

A real modeless-dialog test caught a 4.59-point shift under the pointer. The screen position now round-trips at (24, 24). Rune infers momentum from gesture phases. With phase-based events, disabling keyboard interruption changed the scale from 4.6962654e-6 to 4.7826738e-6 after Rotate. The correction stopped that change while allowing earlier coasting. The Windows run passed 17 tests, with one release-only check skipped. Evidence is in motion-before.log, motion-negative2.log and motion-after2.log. Physical trackpad and display transitions still need a Mac check.

## Keyboard menus and placement

On the Windows tests of 29 December, the two short menus fit 960 × 640. Shift+F10 opens at the selection with no pointer. Enter takes the first enabled action and typing goes straight to the full list. In pc-anchor all 38 scenes rendered. The series editor showed R1, R2 and R10 in that order, and the DB9-FEMAL value stayed visible during editing.

The same run showed a copy left on top of J1 after Escape. The keyboard path had no pointer position. copy-negative.log reproduced the same defect on U1. The first fix passed the synchronous test but left a board copy impossible to drag when the redraw was still pending. In pc-carry2 the copy followed the pointer once the geometry was ready. C1 showed (101.9900, 75.3670) mm both in the preview and after placement. The rotated preview and placement both showed (89.4725, 62.8845) mm. Undo or Escape returned to (110.4900, 78.8670) mm. The schematic kept J1 and dropped J2 on Escape. In redo-negative.log Redo could still resurrect the cancelled copy. The placement now keeps the preceding Redo until the user commits or cancels. The original case and preserving Redo for an earlier P1 move passed in redo-after.log, with 29 targeted tests passed, 3 release checks ignored. The engine still treats a reverted edit as potentially unsaved.

## Package persistence on Linux

Ran a native Kelvin debug build in a read-only Ubuntu 22.04.5 root with no network, no Python and no KiCad installation. Staged the app and the package schemas that ship with it. On each new profile, opened the manager from the project screen, installed an archive by file, closed Kelvin, reopened the installed list in a new process, removed the package, then checked the list, registry, installed files and original design hashes. All 20 archives matched the approved catalog hashes. All 20 versions persisted and all 20 removals cleared the files and registry, 3,035 installed files in total. The first result scanner matched version 1.6 against the board thickness. The saved tree showed the empty list. verify_clean.py checks the package row, exact version and registry instead.

The evidence lives in the original checkout under output/feel-033/implementation, including clean-linux.csv, isolation.log, clean-staged and clean-set. This verifies the installed files, restart and removal. These trials do not exercise the OS installer or prove the 20 plugin tasks. Keep runtime trials separate and repeat with the integrated UI.

## Interactive Html Bom

Ran the installed 2.13.0 command-line generator in a networkless Linux sandbox with a private Python 3.12.16 runtime. It wrote an assembly page but dropped the outline because Kelvin required the optional fourth argument to PAD.TransformHoleToPolygon. With KiCad's default ERROR_INSIDE, the generated board_clip has five points. The rest of the board data matches the earlier page, including all 63 footprints and C1 at (110.49, 78.867) mm. The source board hash stayed the same. The generator, reports and snapshots are in implementation/ibom. The launch from the plugin menu still needs verification.

The expanded --pyapi2 comparison on pic_programmer called both interpreters 5,025 times. With the original bridge (ecf8ac97d5), 4,904 agreed, 121 differed and none were missing. With the fix, 4,916 agreed, 109 differed and none were missing. Precisely the 12 new three-argument tests left the difference set. The same 109 pad and footprint geometry differences still fail. See logs/hole-negative.log and logs/hole-oracle.log.

## For the orchestrator

The PC user-files-check still reports 2026-12-28 08:37:26 for kicad_common.json against its 2026-11-24 22:24:35 baseline. The timestamp predates this session, with the same reading before and after the second comparison. It is a failed guard. There was no direct kicad-cli call or attempt to alter settings. Both comparisons used the private harness through `cargo xtask pcbnew-compare --pyapi2 "$KELVIN_REF/kicad/demos/pic_programmer/pic_programmer.kicad_pcb"`.

For the RF Tools runs, the same check recorded that unchanged pair of timestamps before and after the comparison. The harness ran `"$CARGO_TARGET_DIR/debug/xtask.exe" pcbnew-compare --pyapi2 "$KELVIN_REF/kicad/demos/pic_programmer/pic_programmer.kicad_pcb"` with `KELVIN_KICAD_CONFIG=C:/kelvin-build/kicad-config`. The guard still fails against its November baseline. I made no change to those files.

## Moving near the dock

Windows DX12 build 2b62fac3 rendered all 55 cases in pc-readout and passed all 11 source checks. C1 at (101.9900, 75.3670) mm and J2 at (22.86, 87.63) mm matched their placement previews. The collision suggestion and distance share one readout outside the part. A cancelled duplicate followed by Redo returned J1 to 31.75 mm or C1 to 110.4900 mm. With an earlier move waiting for Redo, the same sequence returned J1 to 33.02 mm or C1 to 110.9900 mm.

On pc-readout/pcb-lower the vertical gap label extended 36 points past the right edge of the canvas. The guide now omits an offscreen interval and keeps the remaining labels inside the pane. Windows build f854d49c passed 11 source checks and rendered 29 of 29 in pc-guides. check_bounds.py found 0 of 21 labels outside. Inspected pcb-lower, pcb-edge, pcb-rotate and the small, short, long, rows, 45-degree and pins guide captures at 1× and 2×. Recheck after dock and rotation integration. The later scale guard now precedes the inertial step so the prior screen cannot supply one last frame of coasting.

## Clean cancellation and saving

Cancelling a keyboard copy on an untouched project removed the copy but still prompted for a save. The new assertion failed on that step in logs/dirty-negative.log. On a disposable project I also disabled the save-generation guard. The engine then reported the board as clean after saving a copy mid-placement and cancelling it, although a fresh read of the file showed the extra footprint. That case failed in logs/saved-negative.log. The guard now restores only a board or sheet touched by the cancelled history entry, only when previously clean, and only with no intervening write attempt or explicit unsaved mark. With the guard in place, Windows passed 40 app tests, 0 failed, 3 ignored, 401 filtered out in logs/dirty-after.log.

## Details and action search

Windows build a3b571b5 passed 43 scenes in pc-labels. The selected J1 now has corner marks outside its text. The simplified C1 view preserves exact artwork under Display options. The earlier file-size failure is fixed. In pc-hover-hit, 5718da85 passed all 11 source checks and all 10 scenes rendered. The action search stays above C1 when narrowed to Move part only or Drag with tracks. The inspector matches the R1, R2, R10 traversal. Inspected pcb-more, pcb-only, board-group and hover. That last scene is a diagnostic failure. A temporary hover shortcut that kept CM5 responsive found C1 instead of the two VCC tracks. Keep that experiment out of the commit and restore precise picking off the pointer path.

## Pointer latency and precision

A circle of 241 input samples over CM5 at 120 Hz had 95th percentile CPU times of 10.813, 10.874 and 11.168 ms at b670284999. The first version of the preview reached 24.834, 24.870 and 25.395 ms. The same seven hitches recurred, including a frame above 700 ms on every run. Removing net tint alone still cost 751.289 ms in the worst frame. Omitting click geometry brought this to 16.000 ms but chose the wrong item. See pc-cm5-repeat, pc-hover-plain and pc-hover-hit.

The local outline now responds on a scene hit. After the pointer settles, hover and clicks share the board's background geometry work. Whole-board recoloring stays with deliberate net highlighting. The two VCC targets show the exact segment with a contrasting edge. Tab then click and pressing 2 both landed at Y 84.4550 mm. Pressing 1 landed at 73.6600 mm. Delete while tied produced the chooser without an edit. Verified hover, cycle, tab-dark, hover-still, tab-hold, ambiguous, early track and part frames, in pc-hover-settle and pc-hover-ring. C1 tips stayed off at 310 ms and appeared by 550 ms. The 35 ms capture close to initial load used an earlier camera. Repeat once the layout has settled.

On the native Windows debug build 9697ff75, pc-hover-ring passed 11 source checks and rendered all 30 cases. Each of pic_programmer, CM5 and StickHub stayed below 16.67 ms on all 241 pointer samples. P95 on CM5 was 11.226 ms, maximum 13.551 ms. These are CPU times from offscreen DX12 with the Intel UHD 770, not display latency. Repeat on the combined build.

## Protecting a design during review

[View only](feel033-view-only.md) now includes direct cross-probing and copyable values. Windows build f75edfbd rendered 65 of 65 cases in pc-lock4. I checked locked, menu, sheet-menu, sch, search, sch-search, cross, reverse, both, tiny-cross, small-edited, tiny-edited, agent-review and dark2. Search and cross-probing are A on the demo, including the small sheet view. The compact title is B because an edited file needs a shortened name and dot at 800 points.

Assigning an X-ray supply in View only still wrote the project settings in three cases in pc-lock5-before. The same input on Windows build 37660e09 left the settings untouched. Use, Enter and typing a draft before locking all kept the file absent. Editing still wrote the file. I checked typed, locked, later and write in pc-lock5. Seventeen of 17 scenes rendered, 11 of 11 source checks passed. The X-ray form went from D to B. The disabled field still looks a little like an empty one. The focus and the disabled action both need a physical keyboard check.

## Python plugin compatibility

Ubuntu 24.04 with Python 3.12, wxPython 4.2.1, kipy 0.8 and native Kelvin, inside a temporary filesystem without a network connection. Opening the same catalog archives under wx-live as under wx24 let KiVar show its rules dialog. Discovery reported the missing KiKit library without opening a blocking prompt. Eleven of the 13 Python packages completed an action call. Ten opened their real dialogs and were cancelled by the wx fixture. RF-Tools still needs FootprintWizardBase and KiKit needs its Python dependency. Seven packages use IPC. This is a compatibility check with dependencies installed.

Snap To Grid 3.2.0 previously stopped at GetStringSelection. The host now supplies the board grid in nm, exposed as a metric wx selection. With 63 footprints, the real plugin moved P101 and P102 and left the 61 others, including selected locked P103, in place. The files in grid-1 place the two at (77, 136) and (159, 136) mm. In grid-offset the 0.5 mm grid, (0.125, -0.125) mm origin and a negative half-step yielded (77.625, 135.875) and (-0.375, -0.625) mm. The expected values were calculated by hand. The real plugin in KiCad is still an independent check.

## Search and queued input

On Windows the combined selection ran 115 tests successfully with six ignored and two failures, both also present before the work. One assertion expected a transient Delete notice. The other inferred command availability from declared bindings. The actual command opened the probe form and focused Nets in pc-repair1/test-points and locked-points. The assertions now redo the queued deletion and check the exact missing footprint in both runs, and exercise search for directly registered dialogs. Both pass together with the 14 Checks tests in logs/gate-picker.log. Find test points only returns suggestions and stays available in View only.

## Snap To Grid 3.2.0 compared with KiCad

On 30 December, the unmodified plugin action moved P101 and P102 and skipped locked P103. Both files reopened with the same reference, UUID, nanometre position, lock and angle for all 63 footprints in Kelvin's saved result and the reference run. The 1 mm grid moved the two connectors to (77, 136) and (159, 136) mm. A 0.5 mm grid at (0.125, −0.125) mm moved them to (77.625, 135.875) and (−0.375, −0.625) mm.

The reference used Debian's KiCad 10.0.8+dfsg-2 pcbnew, Python 3.14 and wxPython 4.2.5 in a network-isolated filesystem. The fixture supplied the open board, three selections and wx grid control and imported the action module directly because the standalone API has no editor to register its menu in. This covers the calculations and saved board, not discovery in an upstream desktop window. The Kelvin side used the installed plugin, its runner and the same initial boards. See `implementation/grid-{1,offset}/{stock.json,grid.json,execute.log,stock.log}` and `grid-stock.py` in the local evidence folder.

## Checks and library repair

[Repair evidence](feel033-checks.md) covers the panel, keyboard, editable and locked runs, project bytes, intervening writes and the remaining native picker check. Windows build cb885b90d0 passed 11 of 11 source checks and rendered 38 of 38 final cases. Earlier runs caught a Windows Restore problem, a clipped approval action at 800 × 540 and a board recheck that lost its groups. All three reproductions now pass.

## Grid preview

[Saved coordinates and images](feel033-snap.md) include 13 full board comparisons and eight rule-area and navigation trials. All ten delegated branches have returned. The shared Linux worker had an 8-core, 16 GB allocation after resizing the snapshot. It was cleaned and removed at 00:42 UTC. Its session list was empty. Continue on local machines.

Before the Undo integration, `pc-undo-base/at-object.json` showed 100µF in C1's heading and 220uF in the inspector after Undo from R1. The baseline rendered 19 of 19 scenarios.

## Undo and retained drafts

[Results and screenshots](feel033-undo.md) cover the original inspector disagreement, an intervening edit that erased a real draft, and four rapid Resume clicks that missed the control. The same final Windows batch rendered 93 of 93, with zero differing pixels in all three Back and Undo canvas comparisons. Next, distinguish returning to saved content from a new version written while editing.

## RF Tools

The original package could not load FootprintWizardBase. After discovery worked, the taper appeared on B.Cu but lost the /VPP_ON net and filled with 15 points instead of 53. Kelvin now keeps the net when a plugin sets it on a copper zone before adding it to the board. The action runner supplies the wizard base used by the package and the older smoothing name.

I ran the installed action on the R1 pad and its 0.5 mm trace in pic_programmer. The Ubuntu 24.04 plugin host and Debian KiCad 10.0.8 saved the same new zone after removal of its generated UUID, including all 26 outline and 53 fill points, net, layer, priority and thickness. Each file contains copper at all 23 samples from the pad centre to 0.78 mm along the trace. The earlier ground pour has a point 1 nm away on both axes and an additional vertex in Kelvin. Whole-board equivalence is still open.

See `implementation/wx24/14-list.log`, `wx-wiz/discover.log`, `rf-1`, `rf-2`, `rf-4` and `python3 verify_rf.py rf-4`. The offline fixture supplies the open board and selected pad and track to the plugin. KiCad's independent run also needs the smoothing alias, which the installed upstream API omits. The separate three RF wizards all stop at the old single-argument SetAnchorPadShape in both hosts. This does not cover placement of wizard footprints.

Windows pyapi2 on pic_programmer made 5,029 calls. Before the fix, 4,916 agreed, 113 differed and none were missing. Now 4,920 agree, 109 differ and none are missing. The four new checks cover copper and silk assignment before adding a zone and the clearance source argument on tracks and zones. The remaining failure names match the prior 109 exactly. Logs are `logs/rf-negative.log`, `rf-after.log` and `rf-final.log`.

## Saving to the original format

[Undo and draft results](feel033-undo.md) now cover the independent save points of a board and its sheets. On WSL Ubuntu, 37 of 40 tests passed after the first fix. All three board-project comparisons found the same two extra severity keys at lines 111 or 118. Commit 61d48d0d5e had registered both newer net-chain checks in the list also used to supply missing KiCad 10 settings. I kept the checks available and excluded them only from the defaults that Kelvin supplies for missing fields.

All 42 selected tests passed after that change. The three project and local settings comparisons, a test with explicit chain severities and undo, and a test for preserving present parameters all passed. See `implementation/partial-after.log` and `implementation/saved-settings.log`. This checks the fixtures. The full project corpus has not been rerun.

## Routing through two vias

[Route, refill and undo](feel033-routing.md) records the track pick, layer preview, affected zone and byte comparisons. Both automatic and manual refill cleared the two new clearance violations. Automatic refill takes one Undo with the route.

## IPC action results

I ran the unmodified Python packages identified by the SHA-256 digests in plugins.csv under Ubuntu 24.04 with wxPython, Xvfb and a private desktop and filesystem. They used a live Kelvin IPC server and isolated projects. The harness set the dialog options and ran the package callbacks. This covers the action and the saved result. Setup and first launch through the installed editor still need separate evidence.

- ViaFence 2.2.6 previously placed vias and reported that the group was missing. The original handler rejected every new board group. Kelvin now resolves existing IDs once, transfers membership and returns the group ID. I checked KiCad 10.0.8 in api_handler_pcb.cpp, pcb_group.cpp and eda_group.cpp. The existing API case failed before the change. Two selected tests passed after it. See ipc-group-red.log and ipc-group-green.log.
- ViaFence made a named group containing exactly the eight new GND vias. The other 16 candidate positions on the closed contour hit obstructions. All eight centres fall within 0.008 mm of their predicted stations around the 31.75 mm trace, using 3 mm requested spacing, 0.75 mm gap and 0.85 / 0.4 mm vias. Its compatibility mode takes two Undos. The first leaves all eight vias. The second restores every input byte. These via and drill sizes violate the old demo's design rules and its single plane leaves dangling vias. This run establishes geometry and grouping only.
- Silk Reference Tools 2.1.0 centred C1, R14 and U3 on their front courtyards. The saved diff changes those three reference positions only. Via Stitching 4.1.1 put 18 GND vias on the 3 mm grid inside the common area, skipping the two points in the keepout. One Undo restored the original bytes in each case.
- Localize Dependencies 1.1.0 moved R1's symbol, footprint and model under the project. I copied it into a separate filesystem without the previous library roots and checked the two tables, local IDs and model paths. DRC found zero violations and zero open connections. ERC found zero violations.
- Board Revision Report 1.1.0 reported only C1 moving from (110.49, 78.867) to (112.99, 78.867) mm in the CSV. The HTML identifies C1 and 2.500 mm. The current file stayed byte identical.

Recheck with `python3 verify_ipc.py host-group host-pdf` in output/feel-033/implementation. I inspected host-group/{16-run/ViaFenceDialog,17-run/SettingsDialog,18-run/ViaStitchingDialog,20-run/Picker} and host-pdf/19-run/LocalizeDialog. These are third-party dialogs at opening, before the harness changed defaults. The geometry checks use the final settings and saved files.

## Placement and library lookup

[Placement](feel033-place.md) covers local values, package sizes, explicit import, focus, repeated copies, stable viewports and cancel, Save and Redo while a board footprint is still attached. The narrow editor now keeps the drawing visible. The two Zoom and Escape controls returned identical 1440 × 900 pixels.

## Freerouting on a two-net board

`python3 verify_jar.py host-local-jar` passed using the SHA-256 pinned 2.6.0 package, its own headless IPC entry point and bundled JAR on Ubuntu 24.04, with OpenJDK 25.0.5.1 and kicad-python 0.9.3. The isolated router used loopback only. The real message server received one command group. Four through-hole pads at (102, 104), (119, 104), (102, 112) and (119, 112) mm became two independent 17 mm F.Cu segments, each 0.3 mm wide on the correct net. The check reopened the saved board. Open connections fell from two to zero. The same four warnings reported the test library was absent. One Undo wrote exactly the saved board with both new segments removed. Results, logs and both DRC reports are in `host-local-jar/9-run`. This verifies routing through the IPC host. It does not establish that a clean package supplies Java or that the GUI can install it.

Picker follow-up on Windows. After a library repair, Enter places again. The five pointer versus keyboard drop comparisons now have equal coordinates. Double-clicking a package row starts placement on the board and schematic. See [placement proof](feel033-place.md) for the six saved-file checks.

## Board rotation and inspection

[Board rotation](feel033-rotation.md) records the Windows inputs, saved-file checks, five Linux rendering checks and the defects found while measuring and returning from changes. The first integrated run covered 201 inputs. Follow up on notice placement and the short ruler before closing this group.

I reproduced a project forgetting the R1 viewport across two complete Linux processes in linux-reopen-ready/{first,focus,second}.png. The normal window opened on an isolated virtual display with no access to the desktop or the network. A fresh profile also showed “Open a board to begin” while the title bar already named the open project. See linux-reopen-base1/first.png. Next verify the restored camera and the direct-open path separately. The first harness runs linux-empty-0 and linux-empty-1 showed a missing X library in the isolated runtime and a capture before the first full frame. They do not count as editor results.

## Compact workspace and reopen

Windows pc-narrow0 kept just 480 of 960 points for the drawing. The current build leaves 716 with a navigator and 640 with Checks. On a split, Checks leaves two 320-point canvases and the divider. Pinning both panels on a single drawing leaves 440 points with Checks and 480 with Properties. pc-narrow2 rendered 109/109 scripts at 960, 1099, 1100 and 1440 points. pc-narrow3 had 8 pixel reversibility failures in 19 drawing comparisons. The saved camera matched. A temporary frame trace (pc-narrow-trace) exposed the parent rectangle spring, still travelling underneath the camera. After removing that travel, pc-dock-after restored the same drawing pixels in all 17 round trips including split panes. The final pc-dock4 replay passed 26/26 comparisons and 12/12 picks. A draft reading 4x# moved C1 to 4 mm, reproduced in pc-entry-before. The extended coordinate test fails on that input in pc-entry-red.

Linux native runs used disposable profiles with no network, a private X11 display and exit through Alt+F4. linux-dock-ready retained the R1 center and scale in a second process. linux-dock-angle2 retained the flipped side and −25° orientation, restored the schematic then honored an explicit board file. linux-child reopened U1 on pic_sockets at the same coordinates and scale. Opening the root schematic directly returned to the root. No design or project hash changed. linux-dock-final passed two restarts with split panes and Checks. linux-dock-stale recovered the drawing despite invalid cameras. The support prompt covered the drawing and a new profile offered to open a second board. Both need attention.

## Measurement entry

The Windows pc-entry-before replay exposed 13 incorrect files among 20 saves. Typing 4x# in C1 Position X, then switching panels, moved it from 110.49 mm to 4 mm. 35ps set it to zero. An incomplete expression, a trailing typo, a wrong angle unit and division by zero also wrote unintended edits. The existing coordinate test failed on 4x# in pc-entry-red. pc-entry-green passed 32 tests. The [deviation](../deviations.md#a-malformed-measurement-must-leave-the-drawing-alone) covers only interactive input.

pc-entry-after produced 48/48 captures. verify_entry.py compared 35 saved boards. All 19 refusals showed feedback and retained the original board bytes. All 14 valid cases reached the expected position, angle or free text. Cancel and Undo each restored the original bytes. Inspected junk, bad-covered, bad-hide, bad-resume, bad-error, bad-fix, bad-undo and angle-input. Grade A for the field and error placement at 960 and 1440 points.

The first schematic script tapped a row beyond the visible navigator and selected the drawing instead. Exclude bad-sheet from that run. In pc-strip1 the compact script opened Properties first. verify_strip.py checked 12 saves at 960 dark and 1440 light. Errors left J1 at 31.75 mm. A valid expression and correcting an error moved it to 100.25 mm. Escape and Undo returned 31.75 mm. Apart from the existing automatic 20260101 to 20260306 format upgrade and line endings, every character in the eight refusal, cancellation and Undo files matches the untouched input. Inspected sch-error-960 and sch-error-1440, grade A.

## Reviewing agent edits

[Review and acceptance](feel033-review.md) now keep the proposal pending on double-click, key repeat and Esc. The list sits beside the board and shows a marker at each chosen issue. Windows passed 94 plus 70 scenes and 12 comparisons of the drawing area. The 78 selected tests passed, with three ignored.

## Setup calculations

[Board and schematic input](feel033-settings.md) covers live results and validation on the edited pages, 19 successful reopens and 26 refusals that left the board and project intact. [First launch](feel033-start.md#fewer-writes-while-starting) now saves related preferences in one update.

## Plugin installation and recovery

[Installation and recovery](feel033-plugins.md) records 120 separate Linux launches for 20 pinned archives, 110 Windows captures, trust and rollback, and the two Board2Pdf pages. The missing runtime and execution of each package remain separate from installing it.

## Header, text and plugin follow-up, 30 December

The owner rejected the new header and approved the rest. The released header is back: the sidebar button at the edge of the open sidebar, then the project name, no padlock. View only is the first row of the board and schematic View menus, and its chip appears only while it is on. pc-head6 rendered 11 of 11: both widths, both themes, the sidebar open and closed.

- Shift+Enter starts a new line in a text item (#276). In lines-saved the board drew both lines and the save changed pic_programmer.kicad_pcb. In lines-undone one Undo restored +8/12V.
- Plugin copies of footprints, pads, arcs, shapes, text, tracks, vias and zones match stock KiCad (p4-copy.py). Kelvin also accepts FOOTPRINT.Duplicate() and ZONE.Duplicate() without an argument.
- KiVar passes. KiKit panelizes through its window once the user installs it with the command shown; its result was not compared with stock. ReplicateLayout matches stock in file mode. In live mode 7 leftover tracks that touch no part take the net GND, and teardrops differ (266 against 239).
- App tests 22 passed, 1 ignored. API tests 31 passed. Registry tests 4 passed, 1 ignored. Source checks 0 of 11 failed.
- a_supply_pad_facing_its_capacitors_same_layer_pour_gets_a_real_rail fails here and on main. The cause is not known.

Not merged and not pushed. A release needs the owner's word.

## Two faults before the merge, 30 December

ReplicateLayout left 7 of 516 tracks on another net than KiCad. Each API commit gave tracks their net again while the script was still laying copper, and KiCad does that once, after the script. A live plugin's requests now hold the nets, and one settling commit at the end joins the plugin's single Undo step. The replay in the Linux lab (`p5-live.py`, `p5-cmp.py`) gives 516 against 516 tracks with 0 differences. With the hold switched off the same replay gives 7. The 85 edits undo as one step.

`a_supply_pad_facing_its_capacitors_same_layer_pour_gets_a_real_rail` failed on main since 08b525a692. The short feed ended with its centre on the edge of the pour at x = 103 mm, so half of its tip lay outside the copper. It still connected. A pour exit now takes an end whose whole tip lies in copper when there is one. The assertion no longer names one exact end point: it checks the width, the start at the pad and a tip that lies in the pour. The check on open connections is unchanged.
