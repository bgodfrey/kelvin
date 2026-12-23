# 030-xray-ui

Branch `030-xray-ui`, from `030-xray` at 733455d43f. PC seat `seat-app5`. Evidence `~/kelvin-build/030/xray-ui/`.

## The task, on paper

Who: someone with a routed board, their own or an unknown one, who wants to know where it loses voltage or gets warm. How often: a few times per board, after routing and after a fix.

Shortest path: open the board, run "X-ray" (command palette or View menu), read one sentence, press "Show me".

Where it lives: X-ray is a way of looking at the board. The canvas keeps its place. The details use the right dock slot that Checks uses (X-ray borrows it and gives it back). One chip on the canvas says "X-ray · Esc closes".

Rejected:
- A dialog with tabs: it covers the board, which is the answer.
- A new button that stays in the toolbar: it is not a frequent action.
- A second dock beside Checks: two narrow panels shrink the board.

## Decisions

- Without currents, the picture is one chip's path at 0.1 A, and the text says "per 100 mA". No temperature and no total drop.
- With currents, the picture is the whole board: only nets fed by a supply above 0 V. Return and ground nets are left out, because they paint over the whole board.
- Without currents, parts fed through a resistor of 1 Ω or more that is most of their path (RC filters) go to their own group at the bottom, "Fed through a resistor on purpose". The solver's numbers do not change.
- With currents, rows are sorted by the drop, and the worst is selected.
- The worst part is selected and painted at the start. The camera moves only when the user asks.
- One colour scale with rising or falling lightness (light: pale yellow to deep purple; dark: purple to bright yellow), so that it reads without colour vision.
- "Where does power come in?" is a normal first step. Candidates are named on the board and in the panel.
- Answers go to `.kelvin/xray.json` in the solver's setup format. A saved file that was rejected is copied to `xray.json.old` before it is replaced.
- Stop asks the engine to stop (`xray::Stop`); the result is dropped.
- One `Xray` object per run; a chip picture is `Xray::field` on the same mesh (`xray/solve.rs::chip`).

## Wishes for the solver lane (not done here)

- Guess loads for a supply that the user chose (now `xray/supply.rs` adds 10 mA guesses on the app side).
- Candidates for "Where does power come in?" (now app-side).
- Progress for a long run (Stop exists).

## State before round 2 (step 6, first report)

Done: X-ray view in the app, merged solver object `0db43d6668` (not the branch head), supply question, currents and resistances answered in place, Stop, out of date, unfilled zones, light and dark.

Checks on `seat-app5`: `cargo check --workspace --all-targets`, xtask comments, dead-pub, dup-fn, swallow, test-bar, theme-check all pass; size check 0 over; app tests `xray` 5 pass, engine `--lib xray` 10 pass. Each new test was seen failing with its code broken.

Evidence: `~/kelvin-build/030/xray-ui/*.png`. `answered.png` comes from scripted clicks and typing on a copy of pic_programmer: 5 V typed, saved to `.kelvin/xray.json`, the `.kicad_pcb`, `.kicad_pro` and `.kicad_sch` compare equal to the originals.

Frame time, debug build, RTX 4070 Ti, pan script on Glasgow, p50 per frame: without X-ray 19.7 and 25.8 ms, one chip's path 22.9 and 23.6 ms, whole board 15.8 and 21.7 ms. Run-to-run noise is larger than any difference. Scene GPU time stays under 0.4 ms p95 in all three (first measurement). On the Intel UHD 770 the whole-board picture cost 10 ms p95 of GPU time against 1.4 ms without X-ray.

## Left

- Step 7, colours on the 3D board: not before the verdict.
- The camera does not allow for the panel: at fit zoom the right part of the board, and paths that run there, are under it.
- With one series resistor taking most of a path's loss, the copper after it is one dark colour; the picture does not show where along the copper the rest is lost. Hover gives the value.
- On pic_programmer the engine's guessed supplies are doubtful (a PIC socket, a 7805 output at 3.3 V). The panel marks them "Assumed"; the solver lane is working on this.
- At the narrowest point the name pill and the chip pill can cover the ring.

## Not proven

- No person has used it: hover readout, Esc, the chip's close button, Stop, "Open datasheet", "Fill zones", clicking copper to select a row, and typing a current are not exercised in a run (only the supply answer is).
- Very large boards (over 600 footprints) and release-build timings of the view.
- Whether a newcomer finds the worst spot within a minute.

## Round 2: rework after the reader's verdict (PAUSED 22 December on the orchestrator's order)

The orchestrator paused the lane: the user decides when building starts. Do not go on without its message.

The reader's verdict was "not yet". Its seven points, copied from the orchestrator. Accepted as is: the painting, the light and dark scales, Stop, the saved answers, the honest marks. Do not start 3D.

1. **Say whether it matters.** With currents: "U31 gets 4.87 V of 5 V, 2.6 % less" and the plain limit beside it ("most chips accept 5 %"). When everything is inside the limit, the headline says so first: "Every chip gets enough voltage. The lowest is U31, 2.6 % under 5 V." Without currents: how much a chip may draw before it loses 5 %, lowest first, instead of mV per 100 mA. The solver lane is building that number and the next one; prepare the panel, and merge their commit when the orchestrator names it.
2. **Name the piece that loses the most, not the narrowest.** "95 of the 130 mV are lost in FB1", or "in this 62 mm of 0.5 mm track on B.Cu". "Show me" goes there and only there. The other pieces are a short list below, each one clickable. The narrowest point is a detail, not the headline.
3. **Colours mean the same on every board.** The scale ends at the limit (5 % of that supply), not at the worst value on the screen; 11 mV must not look like 130 mV. Heat runs from room temperature to a fixed warm end, and when nothing gets warm the panel says "Nothing on this board gets warm: 28 °C at most", and the board is not washed over in beige.
4. **The whole path in view.** Opening X-ray, choosing a row and "Show me" fit the path into the free area between the panels. The supply end and the chip end are always marked. In found and given the supply lies under the right panel.
5. **Where power comes in.** Merge bd67ee2be2; it carries the solver's own candidates. Offer only places where power can come in: no clock, data or programming pins, and sockets last. Each candidate says in words why it is offered. Nothing is preselected when the solver is not sure. One list, not "Power comes from" and "Assumed: power comes from" as two sentences that seem to contradict each other: each supply once, with its own mark given or assumed.
6. **Words.** Heat has its own list (parts by temperature, FB1 marked on the board), not the millivolt list. Use the board's own layer names ("top_layer", not "F.Cu"). "Uses the numbers you gave" shows the numbers or opens them. Say "part", not "chip", where it is a transistor or a connector. Replace "Copper only".
7. **Use it.** By scripted clicks in the real app on a copy of Glasgow and of one demo board: hover readout, Esc, the close button, Stop during a run, choose a row by clicking copper, type a current, wrong input in each field, "Fill zones" on a board without filled zones, "Open datasheet". Write what happened for each, with a picture where something is visible. Fix what breaks.

Then the same snapshot set again plus a board where nothing is wrong, and REPORT 2. The test stays: the worst place found within a minute, and why.

### Done in code

- bd67ee2be2 merged.
- New modules: `numbers.rs` (limit 5 %, may-draw, pieces; app-side stand-ins until the solver lane's commit), `results.rs` (voltage view), `heat.rs` (heat view), `ask.rs` (supply question).
- Points 1, 2, 3, 5, 6 written; point 4 written (`Want::Path` / `Want::Area` framing in `mod.rs`).
- Seen in snapshots: verdict with and without currents, "nothing is wrong" headline, percent rows, piece list, part labels, one "Power comes from" list, supply question with reasons and nothing preselected, heat list with "Nothing on this board gets warm", layer names `top_layer` / `bottom_layer`.
- Tests `xray`: 7 pass before the last fixes; the two new ones were seen failing with `numbers.rs` broken.

### Half done

- Last fixes after the first snapshots (they compile; `fine`, `given`, `found` and `demo-supply` snapshots were retaken with them), not yet judged by eye: supply candidates list connectors first; "Nearly all of the X lost is in Y" and "under 1 mV"; no wash on a whole-board picture where loss is under 0.5 % of the supply; the "does not know where the power comes from" notice moved below the headline.
- Snapshot folders on the PC: `C:/kelvin-build/tmp-v02-seat-app5/x/{glasgow,given,fine,pic,ans}`; `fine` is `given` with every current divided by 20.

### Exact next step

1. Snapshot the full set and judge each by eye, light and dark: xray and xray-dark on glasgow and given; xray-heat and xray-heat-dark on given; xray and xray-heat on fine; xray, xray-supply, xray-supply-dark on pic; xray-running, xray-stale on glasgow; the scripted answer on ans.
2. Point 7: the scripted clicks. A board without filled zones must be made first.
3. Run all checks (size check, `cargo check --workspace --all-targets`, xtask comments, dead-pub, dup-fn, swallow, test-bar, theme-check). None has run since the rework.
4. Merge the solver lane's commit when the orchestrator names it, and replace `numbers.rs` `may_draw` and `pieces`.
5. Copy snapshots to `~/kelvin-build/030/xray-ui/` (it still holds the set from before the rework) and report.

## Resumed for 0.2.3 (22 December, evening), then moved to a new lane

Briefs: `~/kelvin-build/briefs/023-common.md` and `023-xray-ui.md`. Local `main` (ccf95be0ec) is merged in (`c92a1f82e7`; only `Cargo.lock` conflicted, taken from `main`). `021-size-check.py`: 0 over. No build or test has finished on the merged tree: the first cold build on `seat-app5` was stopped when the lane moved. "Exact next step" above still stands. The brief adds, after point 7 and the report: X-ray colours on the 3D board, the "add copper here" button for the solver's fix finder, update after an edit once the solver offers it; merge the solver's 4a/4b commit only when the orchestrator names it (branch `030-xray` had it as WIP `5017743f96` when last looked).

### Learned, for the next agent

- `--script` events accept `"key":"<element key>"` in place of `x`/`y` (for example `{"t":0.5,"type":"click","key":"xray-close"}`; also `xray-stop`, `xray-show-worst`, `xray-part-N`, `xray-amps-N`, `xray-use-amps-N`, `xray-datasheet`, `xray-source-row-N`). Keys are pressed with `{"type":"key","name":"Escape"}`. Parser: `rune/src/tooling/script.rs`.
- `--scene xray` solves synchronously, so a script starts with X-ray open; a rerun caused by the script is on a thread, so give it frames (`--fps 60 --frames 900`).
- "Open datasheet" opens nothing when headless (`open_web`), so a script can only prove the button.
- A board without filled zones does not exist in the PC folders yet: strip `filled_polygon` from a copy of pic_programmer.
- Killing the Mac `pc-sh` did not stop the run on the PC: kill the PC process tree (`ssh win-pc 'taskkill //PID <pid> //T //F'`, pid in `pc-sh-run/lock-<seat>/winpid`, then check for orphan `cargo.exe`/`rustc.exe` whose command line names the seat).
- Snapshot set and PC folders: `C:/kelvin-build/tmp-v02-seat-app5/x/`. The scene-and-folder list is in "Exact next step"; dark variants are `xray-dark`, `xray-heat-dark`, `xray-supply-dark`.

## 0.2.3, third agent (23 December): build, point 7, report

Built and tested the merged tree on `seat-app5` (drive C filled once during a check: 2 GB free; I removed only this seat's incremental cache).

Fixed, each seen in the real app first:
- X-ray closed itself (and left its colours on the board) whenever the engine was busy with a command in the background, for example "Fill zones" or an edit. Test `x_ray_stays_open_while_the_engine_is_away_with_an_edit_and_then_says_it_is_out_of_date`, seen failing with the fix removed.
- The hover readout showed `B.Cu` where the board calls the layer `bottom_layer`.
- "1 copper zones are not filled"; the unfilled notice no longer shows on an out-of-date picture.
- "X-ray found no source for VCC_PIC, and it touches it" reworded.
- When every loss is under 0.5 % of its supply the whole-board picture paints nothing; the legend now says so.

Point 7, by scripted input in the real app (pictures in `~/kelvin-build/023/xray-ui/p7/`):
- hover over copper: value, net and layer shown (`hover`).
- Esc and the panel's close button: X-ray closes, board back to normal (`esc`, `close`).
- Stop during a run: "Stopped, nothing was changed", with "Run again" (`stop`).
- click copper: a via gives the usual which-item menu; after choosing, the row of a part on that net is selected (`copper`).
- type a current: 250 mA saved to `.kelvin/xray.json`, "1 of 2 currents given" (`amps0`); `abc`, `-5` and empty refused in words (`bad-*`).
- supply volts: `abc` and `0` refused, `5` accepted, "P1 at 5 V, given by you" (`volts-*`).
- "Fill zones" on a copy of pic_programmer without fills: fills, says out of date; "Run again" gives the new picture (`fill`, `fill-again`).
- "Open datasheet": the button shows for a part with a link (URL added to a scratch copy); headless it opens nothing (`datasheet`).

### Solver merged (030-xray 4d98231b32)
- The stand-ins (`may_draw`, `Piece`, `pieces` in `numbers.rs`) and their two tests are gone; the panel reads `Path.pieces`, `supply_volts` and `limit_amps`.
- A voltage nothing states is said ("voltage not known") and asked for.
- The first view frames the whole path; the copper mark is left out when it would sit on the part or supply mark.
- pic_programmer's U3 now reads 5 V.

### Checks on 7b14aa91fb (23 December)
`cargo check --workspace --all-targets` and `cargo check -p kelvin-engine --all-targets`: pass. comments, dead-pub, dup-fn, swallow, test-bar, theme-check, size check: 0. `cargo test -p kelvin-app xray`: 6 passed. `cargo te xray::`: 14 passed, 1 ignored. The engine test build ran out of memory on this PC earlier in the day; it passed on this run.

All point 7 scripts were run again after the solver merge. `copper`: clicking the +5 V track selects the U31 +5V row; a track on no power path leaves the row as it was.

Snapshot set, each judged by eye, light and dark: `~/kelvin-build/023/xray-ui/set2/`.

### Left
- Waiting for a reader test of the snapshots.
- "Add copper here" and update after an edit: the solver does not offer either yet.
- 3D colours, heat first, after the reader's verdict.
- Choosing copper on the canvas selects the row but does not move the camera.
- Click scripts aim at screen points: a change of framing moves their targets (scripts in `C:/kelvin-build/tmp-v02-seat-app5/x/scripts`).

## Reader test, round 2 (23 December)
Verdict: with currents it passes on "where" and "does it matter"; without currents it did not ("cannot tell", 4 of 10). The eleven points that followed are done:
1. The current is in the headline, the current box shows the present value ("1 now"), and the basis line says for how many parts and from what source.
2. A resistor on purpose is named with its value ("probably a filter"), with "check the current you gave" when the part is short.
3. Without currents: "Nothing is known to be wrong yet", the room of the weakest part, and what to do. The path colours, legend and hover use that part's limit current, not 100 mA.
4. A tie names both pieces and says what each is. 5. The buttons say "Show FB1", "Show R32", "Show that track".
6. With currents, the chosen path is drawn to its supply even where nothing is lost. The see-through bins were erasing it, so they are no longer inserted. A second short part of the path list is labelled.
7. "100 mV of the 101 mV". 8. "U31 makes 3.3 V from 5 V"; no dot or diamond on supply rows; a `Net-(...)` name is said by its parts.
9. Heat says why nothing is coloured; no test points, connectors, holes or netless footprints in the warm list.
10. A board where all is fine marks no filter and shows no colour scale when nothing is coloured. "Power comes from" is below the results.
11. "Give the voltage" or "Pick the source".

Also: clicking copper moves the camera to the row's path (not while a gesture is running).

Snapshots: `~/kelvin-build/023/xray-ui/set3/`; click runs, with `showworst` and `showhot`, in `p7/`. The `design-slop` skill was not run.

## Reader test 3, widen and update (23 December)

Done in 463b70ec5c, on top of the solver merge bca758b28a:
- "Make these tracks wider" calls `board.xray_widen`; undo puts the tracks back. An edit starts the solve again by itself (`Xray::rebuild`); the old picture is hidden until the new one lands. Stopped or asking: it says it is out of date instead.
- Reader's nine points: a limit column "fine below"; share of the loss and share of the supply kept apart; the legend says "If U31 drew 928 mA"; sockets behind "Power comes in somewhere else"; nothing warm means no button and no board mark; both tied parts marked.

Evidence (PC, seat-app5): build exit 0; `cargo test -p kelvin-app xray` 6 passed; `cargo check --workspace --all-targets` exit 0; comments, dead-pub, dup-fn, swallow, test-bar, theme-check 0; size-check 0 over. Snapshots `~/kelvin-build/023/xray-ui/set4/`. Scripted click on glasgow (`widen.png`): 269 mOhm became 255 mOhm, U31 limit 928 mA became 982 mA, "Edited" shown.

Gaps: the widen command has no cancel (design bar asks for one over 100 ms); widen is offered only for a part's first route; no test pins the widen click.

## Widen tracks: what guarantees it (measured 23 December, glasgow copy)

- Clearance: `board.xray_widen` runs Kelvin's design checks on the board before, and on each widened and refilled candidate. A candidate is refused when any pair (rule, items) is reported more often than before. Limit: the run reports the first error per track (`report_all_track_errors: false`), so a second violation on a track that already had one can be missed.
- Independent check with KiCad (`kicad-cli pcb drc --severity-all`), before and after widening U31: 383 violations both times, the same count of every kind, 0 unconnected; the same with saved fills and with `--refill-zones`.
- Undo: one Undo, then save, gives the same bytes as the save before widening. glasgow is in an older format, so any first save upgrades it; the comparison is against that upgraded file.
- Time, debug build: 15.7 s alone, 24.2 s with snapshots running beside it. So it has a Stop button (the engine's run job; checks, fills and the steps between them end early and nothing is applied).
- Stop mid-run on glasgow (engine, debug): pressed at 1, 5 and 10 s, the command ended 2.2, 1.7 and 0.3 s later with nothing applied and no undo step. Test `a_stopped_widening_leaves_the_board_as_it_was`, seen failing with the stop checks removed. The button itself was not clicked: headless runs the command in place, so the panel has no time to show it.
- "1198 board updates from the schematic": main's board check after any edit. `crates/app/src/shell/workspace/` has no change in this branch. Read from the diff, not run on main.
- The Stop change is in `crates/engine/src/core/xray_widen.rs`, the solver lane's file.

### 3D colours (paused for the reader points, no code yet)
Draw them as an overlay in the 3D composite pass, so one path serves all three renderers: position `(x, -y, layer_top_z_pos) * biu_to_3d_units`, camera `projection * view`, no depth test, layers ordered far to near, clipped to the 3D slot in the shader.

## Six last wording points, merged tree (23 December)

Done in 6fb50412ec, after merging local main 741068484c (solver and KiCad 11); `xray_widen.rs` keeps the Stop version. The wording is closed by the orchestrator: no more reader tests.

Evidence (PC, seat-app5, at 6fb50412ec): build exit 0; app xray tests 7 passed; engine `--lib xray` 21 passed, 1 ignored; `cargo check --workspace --all-targets` exit 0; comments, dead-pub, dup-fn, swallow, test-bar, theme-check 0; size-check 0 over. Snapshots `~/kelvin-build/023/xray-ui/set6/`, judged by eye in light and dark. Click runs exit 0 except `fill-again`: its script clicks `xray-again`, a button that is gone because X-ray now updates by itself after a zone fill.

Next: 3D heat from branch `030-xray-3d-wip` (never built).

## 3D board (23 December)

The X-ray colours are drawn over the 3D board (`render/src/model3d/marks.rs`, one overlay for all three renderers, no depth test), for voltage and heat. The panel stays beside it, rings mark the supply, the chosen part or the warmest place, and "Show" goes back to the 2D board. Scenes `xray-3d`, `xray-3d-dark`, `xray-3d-heat`.

Evidence (PC, seat-app5, at 7b4864c9e0): snapshots and two click runs (Heat tab, "Show U36") in `~/kelvin-build/023/xray-ui/3d/`, judged by eye. Whole app suite: 1521 passed, 3 failed, 94 ignored; the three (two agentbar tests, "file in use by another process"; one api_host test, "Kelvin is busy") each passed run alone. `cargo check --workspace --all-targets` exit 0; comments, dead-pub, dup-fn, swallow, test-bar, theme-check 0; size-check 0 over; user KiCad settings unchanged.

Gaps: no name labels in 3D, only rings; no test pins the 3D column or its close; the 3D view was not turned or flipped in a snapshot, so the overlay from below is unseen. The solver has not yet given the field for which parts' heat is uncertain.

## Last round (23 December)

- Stop on a widening never worked in the app: `AppSpec::hold` runs no click or key handler while the engine is away, so the click waited for the command to end. The search now runs on its own thread from `XrayWidenInput` (`core/xray_widen.rs`), the app keeps taking input, and the result is applied as `item.set` widths plus `zone.fill` in one undo step. A board edited during the search gets nothing applied. `board.xray_widen` uses the same search.
- The button also works from 3D (it returns to the 2D board first).
- `board.xray_widen` without a part moves on to the next chip that has tracks to widen.
- Heat says which parts may be cooler or warmer than shown (`Report.heat_overstated`, `heat_left_out`), warmest first, and marks their rows.
- 3D board turned over (`xray-3d-bottom`, pic_programmer): bottom copper colours sit on the pads, not mirrored against the board.

Evidence (PC, seat-app5, at 95ae46e67e): app suite 1527 passed, 0 failed, 94 ignored, plus desktop_ack 3 passed; engine lib suite 3385 passed, 0 failed, 174 ignored; `cargo check --workspace --all-targets` exit 0; comments, dead-pub, dup-fn, swallow, test-bar, theme-check 0; size-check 0 over; user KiCad settings unchanged. New tests seen failing with their behaviour broken: the Stop click, the 3D column, the next chip. Snapshots `~/kelvin-build/023/xray-ui/round3/`.

Gaps: the Stop click is in a headless window with real frames and clicks, not on a desktop; no name labels in 3D; the "board changed during the search" refusal has no test; the heat sentence for left-out parts was not seen on a real board.
