# Agent mode and bots

## Check it before I order, 27 December

The owner asked for a check before ordering, with the person making every decision.

- "Check it before I order" stands under the message box of a new chat with a project, and on the finished sheet. The first press asks before Kelvin sends part numbers to LCSC or gets datasheets.
- The bot lists faults first (`kelvin.check.*`), then stock and prices (`kelvin.order.check`), then replacement parts (`kelvin.order.swap`). It changes nothing.
- The sheet shows Fix first, Parts to change, Not checked, and a parts total that follows the ticks and the number of boards. Kelvin works out every price, shortage and saving from LCSC's price breaks; the bot supplies only the replacement and its reason. A fault without a datasheet quote and a part in another package start without a tick.
- One button sends the ticked changes. With nothing ticked it makes the order files in `<project>/order`: Gerbers, parts list, part positions, an optional panel, and what to enter at JLCPCB. A board that fails the fab checks is shown as "Not ready to order".
- The chat opens at the start of the answer, not at the end of the sheet.

Code: engine `fab/{parts_order,ready}.rs`, plugins `order.rs`, ax `crew/{copy,prompt}.rs`, app `thread/order.rs` and `thread/order/`. Scenes: `desk-order`, `-clean`, `-ask`, `-files`, `-new`.

Evidence is in `~/kelvin-build/041/ui27/` (`po`, `p2` to `p6`), headless snapshots of the native Windows build. On the RoyalBlue54L Feather demo the order files took 6.5 s and a panel of 3 took 20 s; the fab checks rightly refuse that board. In `p6` a press of "Make the order files" made the real files of the PIC programmer demo. One public LCSC reply was read by hand and has the fields that the parser reads. `cargo check --workspace --all-targets` and 10 of 10 source checks pass, as do the kelvin-ax, kelvin-plugins and kelvin-app library tests.

One engine test fails and did not come from this work: `every_registered_operation_has_one_row_of_phrases_beyond_its_own_name` has no phrases for `board.distances`, `board.set_distance` and `board.release_distance`.

Not proven: a check by a live model, the whole lookup against LCSC from inside Kelvin (the build seats are offline), the panel button in the app, and a Mac or Linux build.

## Permissions and the finished sheet, 27 December

The owner asked that "permissions UI, decided for you UI should feel well built too".

- The finished work is one sheet: board, replay, checks, Fell short, Decided for you, Left for you to check, then a footer with Undo all, Files and Open the project. When no picture shows, the same sections stand in their own plate.
- Each decision shows a close-up of its part, cut from the board picture. Change appears when the row is pointed at or chosen.
- "Nobody could check" is now "Left for you to check", with ticks that are saved for each chat in the desk layout file.
- The access menu draws the run as Plan, Build, Your project. An open ring is a stop that waits for the person; a filled pad goes ahead. The button in the message box and the bot page use the same drawing.
- Every prompt above the message box says who asks and for what, with the quiet answer first and the main one on the right. The project prompt names the bot and the project. A clash offers "Keep mine" and "Use the bot's".

Code: `composer/{access,above}.rs`, `accept.rs`, `delivery.rs`, `thread/{finished,reply}.rs`, `store.rs` (`Layout.looked`). New scenes: `desk-put`, `desk-put-clash`.

Evidence is in `~/kelvin-build/041/ui27/`: `before`, then `v1` to `v4`, headless snapshots of the native Windows build, light and dark, 1440 × 900 and 960 × 640. Scripted input covered pointing at a decision, changing one, ticking by pointer and by keyboard, Files with Down and Escape, and Down in the access menu. On the final code `cargo check --workspace --all-targets` passed, 10 of 10 source checks passed and all 115 kelvin-ax and kelvin-app library tests passed. No test was added.

Not proven: saved ticks across a real restart, the project prompt with a real model run, its done state, the "Save as a project" row in the sheet, and a Mac or Linux build. Files and Undo all are still filled only by scenes.

## Work you can watch, 27 December

The owner asked for the finished block to "feel like AGENTIC UI" and "WELL built". The chat now shows the work itself:

- A run is a copper trace. Each step is a pad, helpers branch off it, and older steps fold into one line. A finished run folds to "Worked for 7 min, 6 helpers".
- While a bot builds, the board it works on is in the chat, marked Live, with an outline on each part that is new or moved. The same strip replays the build: play, drag, arrow keys, Home and End.
- The result is one block: board, replay, then the check results, part count and size, read from the saved board.
- Each decision has a number, on the list and on its part. Pointing at one lights the other. Pressing it puts "Changing ..." above the message box, and Send tells the bot which decision to change. Escape cancels.
- Chat pictures use Kelvin's own palette, without zone borders, with labels above the copper.
- The line above the message box appears only for other bots. Stop stays beside Send while you type.

Code: `thread/{run,pins,finished,reply}.rs`, `thread/reply/replay.rs`, `preview.rs`, `ax/picture/reply.rs`. `scenes.rs` has a new scene, `desk-live`, and one new line in `frame_touch_budget.txt` (5 file uses, scene only).

Evidence is in `~/kelvin-build/041/ui27/`: `base` is before, `r3` to `r7` are after, all headless snapshots of the native Windows build. Judged: live, livedark, livesmall, typing, done, donedark, donesmall, top, hover, change, escape, play, played, keys, working, short, research, one, crew in `r4` or `r3`, and finish, finishdark, early, run in `r5`, and drag, sheet, sheetplay in `r7`. Scripted input covered pointing, changing a decision, Escape, play, dragging and the keyboard on the strip.

Results on Windows: `cargo check --workspace --all-targets` passed and 10 of 10 source checks passed on the final code. All 115 kelvin-ax and kelvin-app library tests passed just before the last small edit (the tab follows the replay, and the scene loads a schematic). No test was added.

Not proven: the live board and its replay with a real model run (the scenes stage saved boards), the 3D tab in the new block, and a Mac or Linux build of this change. Replay steps are kept in memory, at most 24, and are gone after a restart. Files and Undo all are still filled only by scenes.

## Keyboard review, 27 December

People reviewing a plan can expand the extra facts and collapse them again with Enter. In the finished example, Files focuses Gerbers and Escape returns to Files. Moving to the last entry keeps the menu visible above the composer.

Evidence is in `~/kelvin-build/041/focus25/`. Before the fix, expanding the facts focused Power and opening Files focused the composer. See `keys/m4e.json`, `before/mback.png` and `before/fkeys.png`. I took the stable row key from 1c2378ed75 and used Rune’s autofocus for the first file so keyboard focus stays visible. The first pass left the menu inside the scrolling conversation. Down then moved the Files button from y=740 to y=880, behind the composer. See `sizes/fnavigation.png` and `old-failure`. Moving the anchored menu outside the scroll view kept the button at y=740 when focus moved to Parts list.

- The locked offline Linux app and CLI build and 10/10 source checks passed in `second.build`. The initial script used the unsupported key name ArrowDown. Rune accepts Down. All 16 final focus and position checks passed in `audit.log`. Shift-Tab from the composer, Enter, Down and Escape covered expansion, collapse, selection and dismissal. Taps opened both controls.
- Inspected `second/{fkeys,fesc,mshow,mback}.png` and `final/{fdark,fsmall,fsmalldark,mdark,msmall,msmalldark,fpointer,mpointer,fnavigation,fchoose,flastsmall,fclosesmall}.png`. Light and dark, 1440 × 900 and 960 × 640. Grade A for the focused controls. The narrow view scrolls earlier plan text out of view but keeps the focused control visible.
- The Files list and saved version in this example come from `desk-plan-done`. The headless check does not launch an external application. Only the example populates these fields. Its Undo all button asks Chief to restore a version and does not call restore. Real project acceptance and editor Undo are separate. No live model call or new Mac or Windows check in this pass.

## Chief finished on the first attempt, 27 December

Chief built a new 32 × 22 mm indicator with a 1.5 kΩ resistor. Kelvin received the live answer and saved the board on the first attempt. KiCad independently confirmed the wiring and found no errors or warnings under the project rules.

Evidence is in `~/kelvin-build/041/live24/` on the Mac. This was one synthetic request on 684aa29109, using the existing local sign-in for Astra 6.3 low. The Linux box ran the headless native app and Kelvin tools in private settings. The test relay streamed the model’s messages and usage as they arrived. It had no saved response as input. The earlier `live23` script ended the capture at frame time 52 and tried to write after the process had closed. Only the harness changed for this check. The new capture ran to 165 with a 120 s provider limit.

- The provider finished in 50.99 s. `usage.json` records 205,819 input tokens including 189,110 cached, plus 1,149 output. Total 206,968, or 17,858 excluding cached input. No retry, Continue or second provider invocation.
- `tool-results.json` and `review.log` show 11 calls. Kelvin refused a trial build before planning. Chief looked up parts, submitted a note and plan, routed both connections, added polarity labels and inspected the board and 3D views. The journal in `live.log` records one launch, attempt 1, then a single completion with both check results.
- `sent.jsonl` and `received.jsonl` match byte for byte. The journal’s final text exactly matches the model’s last message. `audit.log` checks all five paragraphs and the board view in order in the native accessibility tree, allowing for Markdown styles and direction marks. The five files in the open 30 × 20 mm fixture stayed unchanged.
- Inspected `live.png` at 1440 × 900 after scripted taps on Chief, Full access and Send. Grade B. The final scroll position leaves the heading and top of the board above the viewport. The resistor value, wiring, limitations, two check results and Open the project are visible. The full answer is in `live.json`. Inspected `proof-11-1.png` and `proof-12-1.png`, the images returned to the model. The 3D view shows the board and pads without detailed component bodies.
- `independent.log` and `verified.log` record KiCad 10.0.8 opening separate copies of the delivered project and the private save. ERC and DRC after zone refill found zero violations, open connections or schematic differences. Four electrical and five board checks are ignored by the project. All five file hashes matched. The exported netlist connects J1.1 through R1 to D1’s anode and J1.2 to the cathode. See `chief-32x22.zip` for the project, tables, reports, hashes, log and netlist.

This covers one uninterrupted single-agent job over a test relay. Direct provider sign-in inside the native app, reconnection after a real disconnect, concurrent providers, physical operation and LED brightness remain unverified. No sourcing or order. All three assigned boxes are suspended.

## Chief built the indicator with a live model, 27 December

Astra chose the Kelvin commands, routed both connections and saved the board. KiCad found no errors, warnings, open connections or schematic differences in the saved copy. The timed capture closed before the answer arrived, so the test relay supplied the original reply on Continue.

### One signed run

Evidence is in `~/kelvin-build/041/live23/`. On 3fbe074103, scripted taps selected Chief and Full access in the headless Linux app and sent a synthetic indicator request. The existing signed-in Astra 6.3 low ran locally through a test relay. The box received no sign-in. See `chief.txt`, `tool-results.json`, `review.log` and `usage.json`. The one 53.2 s invocation used 212,891 input tokens including 196,816 cached, plus 1,050 output tokens. That is 213,941 total, 17,125 excluding cached input.

- Kelvin refused the first attempted edit before planning. The model researched parts, recorded its sources and plan, built the design and inspected the board and 3D renders. Nine tool calls, one expected refusal. The board measures 30 × 20 mm with two copper layers, J1, a 1 kΩ resistor, an LED, two M3 clearance holes, polarity labels and a front ground pour.
- The saved private project survived the capture ending. After reopening the same job and pressing Continue, the relay returned only the pending response and usage on attempt two. The journal matches `final.txt`, the app ran both checks and saved the project. No second model call or further edit. See `live.log`, `recover.py` and `resumed.log`. The separate `live24` run above verifies uninterrupted delivery.
- KiCad 10.0.8 checked separate copies of the private save and the app delivery with stock libraries under project rules. ERC and DRC after refill passed, with all six contacts on three nets accounted for. All five project and library table hashes match. See `verified.log`, `independent.log` and the ten entries in `astra-indicator.zip`. No hardware test, assembly check, sourcing or order.
- Inspected `live.png`, `return.png` and `recovered.png` from the native app. Grade B for recovery. The paused state offers Continue, the answer shows the actual board, both check results and Open the project. Inspected the exact tool images `proof-10-1.png` and `proof-11-1.png`. The fixed-angle 3D view shows the board and pads without detailed component bodies.

### Findings from independent checks

- A fresh permissions review found no additional change needed. In `refusals`, all nine restricted saves left the three design files unchanged, and a task render could not write a file.
- The script API hid 41 library warnings. Compare `before-report` with `final-report`. After 3fbe074103 the same calls report 33 electrical and eight board warnings with no tables, zero with stock tables and two footprint mismatches on the altered copy. In the scripted Layout request, Chief and the helper now have identical tables outside their merge snapshots. See `before.named`, `final.named` and `final-helper`.
- A regulator with local libraries was clean at the source but gained nine warnings in the helper. Copying the referenced native symbol and footprint files cleared all nine at 37af448479. A nested symbol table still produced 25 warnings. At f0622a394a both copies passed, all six library input hashes matched and the unrelated text file stayed out. See `local-before`, `local-after`, `nested-before` and `nested-after`. Only newly created copies get these inputs. Existing tasks keep their own working files.
- On f0622a394a, `final-build` records 10/10 source checks, Linux app, CLI and xtask builds, a locked offline workspace check across all targets and 13/13 crew cases in 48 s. The Mac mini passed the same workspace check in 64 s in `../native-mac23/nested.log`. The first archive command named an absent site directory, so the retry used the full tracked tree. Rune and dependency warnings remain. No Windows run. All three assigned boxes are suspended.

## Checking a finished board, 27 December

After each build the person needs to decide whether to open Checks. Show electrical and board warnings beside the saved board in the reply. Keep the existing project action and keyboard path. An incomplete report must never count as a clean check.

### Chief and the saved design

Evidence is in `~/kelvin-build/041/verify22/`. The provider replay used the real app, crew journal, MCP server, build script, router and checked save on Linux. A local script supplied the provider responses and the earlier single-agent indicator specification. This proves the default assignment and execution path. It cannot show how often a live model will choose delegation.

- `before-board` rejected a plan with no named helper. `after-board` accepted the plan but refused Chief's own design save because the job had a folder for notes. After 04e9f000e0, `deny-final` still rejected all nine restricted saves with unchanged file hashes, and a task render could not write a file. The automatic read-only render now returns a PNG.
- `final-board` exposed a missing stock path. Setting that path for the provider allowed placement, but the checker lacked tables. At 81487c861e, selecting Chief, Full access and Send with a 30 × 20 mm indicator request in `build-stock.out` launched only the lead, recorded the dimensions, assigned the sole plan part to Chief, routed both connections and saved the design with two stock tables. `named` explicitly requested Layout and launched the lead, Layout and then the lead again. No personal settings changed.
- KiCad 10.0.8 on a copy of that saved folder, using its own project tables, reported zero ERC and DRC findings, zero unconnected items and zero parity differences after refill. All six contacts on three nets match the specification. All five file hashes stayed unchanged. `indicator-verified.zip` contains the design, tables, reports and netlist. See `indicator/log` and `indicator.log`. Existing project exclusions still apply to this indicator.
- Inspected the native snapshots at 1440 × 900 and 960 × 640 in light and dark. `old-summary.png` showed a pass despite missing tables. `build-bare.png`, `build-missing-small.png`, `build-dark.png` and `build-small-dark.png` show 16 electrical and five board warnings. The first short compact replay `build-bare-small.png` caught work in progress and `build-dark.png` caught the preview loading. A longer replay captured the saved board in `build-stock.png`, `build-stock-dark.png` and `build-stock-small-dark.png` with clean checks. `build-bare-look.png` shows the tool image. Grade A for the check row, both counts and the project action remain visible. The four `locks*.png` snapshots show the unsupported lock and Close action. Grade B for the long wrapped identifiers. Inspected the earlier `../resume/tour/{schematic,pcb,models}.png` as references. No new shortcut, animation or keyboard interaction.
- `tables5` on 81487c861e passed 10 of 10 source checks, the app, CLI and xtask build, locked offline workspace check for all targets and 13 of 13 crew cases in 49 seconds. The log reports Rune warnings and future incompatibilities in nom and quick-xml. This revision has no fresh Mac or Windows build.

### Independent checks

- The KiCad 11 demo has 12 driving distances. Kelvin now enforces nine orthogonal distances and both 4.55 mm radii. The remaining 50.9 mm constraint `b117dae3` names both endpoints of `a77c4e4c`. The file has four references to that ID and no item declaration. Kelvin names the constraint and missing item on open and in fabrication preflight. The remaining geometry constraints still have no general solver.
- Under `~/kelvin-build/041/`, see the upstream KiCad 11 sources in `k11/constraint_builder.cpp` lines 1003–1049 and `k11/board_constraint_adapter.cpp` lines 541–554, 730–738, 1074–1086, 1210–1259 and 2484–2534. `verify22/geom2` exercised both radii, a Bézier endpoint and handle, the shared 30 and 65 mm dimensions, ambiguous targets and a wrong rim. Moving one footprint failed, moving both worked, Undo restored both, and a second move survived save and reopen with the lock intact. `verify22/independent.log` recomputed nine distances and two three-point circumradii and measured the reopened pad spacing at 5,000,000 nm. The KiCad 11 host returned `host_unavailable` on three attempts. No KiCad 11 executable result is claimed.
- `libs22/{original,enabled}` compares copied regulator designs in private settings. The missing library tables accounted for 8 footprint lookup warnings, 8 link warnings and 25 symbol warnings. Adding the stock tables cleared all 41. The second copy enabled all nine ignored rules as errors and also passed. All five nets and 19 pins agree in all four netlists. `verify22/regulator-stock-verified.zip` retains all three source files and 14 manufacturing files byte for byte, includes portable project tables, and records both configurations. No parts needed replacement.
- `verify22/{before-libs,after-libs}` reproduces the hidden warnings in the old delivery record. Kelvin now reports all 41 with no tables, zero with stock tables and two genuine footprint mismatches when both resistor links change on another copy. Delivery status describes file export. It does not certify the board for ordering, physical fit or live stock.

## Eight-section ledger, 26–27 December

The signed two-board trial tied again, with the single agent using half the tokens. On the eight-part regulator, Kelvin removed a clipped placeholder and added two labels in one undoable edit, then produced a drawing and fourteen verified factory files. After both forced crashes, Kelvin kept the cancelled project private and offered a manual save.

Evidence lives under `~/kelvin-build/041/`. Pass applies only to the stated exercise. Unverified means an outstanding check. Blocked names a dependency outside this run.

| Brief | Status | Evidence and open work |
| --- | --- | --- |
| 1. Tasks | Pass for the three-board, restart and CPU exercises | `task21/{second,final}.log` covers 9 accepts, 12 undos, five resumed chats and 40 F9 switches. GPU presentation time remains unverified. |
| 2. Accounts | Blocked | The signed local Codex provider worked. Multiple accounts, native sign-in and a mixed-provider crew remain unproved. The crew brief defers the latter until 1 January. |
| 3. Bots | Unverified | Permission refusals, editable memory and settings keyboard replays passed. The saved prompt comparison in `prompts/runs` evaluated wording without tools. It cannot rank models per job. |
| 4. Planning and crew | Unverified | 13/13 crew cases in `live23/final-build`. In `live24`, Chief planned, built and inspected a new indicator, then delivered the answer and project on attempt one. Concurrent providers and the ten-build trial remain open. |
| 5. Pins, sources and package | Unverified | Supported load 7/7 in `logs/dc2.log`. The corrected SHT40 DC fixture passed 7/7 and rejected seven negative inputs. The regulator passed KiCad 10.0.8 ERC, DRC and parity with zero warnings against stock libraries, including a second run with nine previously ignored checks enabled. All four trial packages passed. Saved stock is not a live quote. The large external benchmark has no authorization. |
| 6. Custom bots | Unverified | Created, edited, shared, stripped grants and saved a weekly schedule. No week-long trial with five outside users. |
| 7. Distances | Unverified | `logs/ruler2.log` covers 10,000,000 nm, reopen and release. 41/41 save and distance checks passed. Kelvin enforces 11 of 12 KiCad 11 demo distances. The twelfth lacks a referenced item. The timed novice exercise remains open. |
| 8. Case, drawing and firmware | Blocked | Drawing and supported firmware fixtures passed. CAD reopened two solids but none of three real cases had full fit proof. No physical print or hardware upload, and the one firmware kit cannot establish general bring-up. |

### Review, recovery and native verification

- `task21/second.log` on cd2f8540f0. Three jobs apiece on pic_programmer, interf_u and complex_hierarchy, nine accepts, nine individual agent undos and three user undos. No new errors relative to the opened boards. One error identity on interf_u changed during initial loading. `task21/final.log` recovered five prompts, drafts and sessions across processes. The corrected F9 replay on Jetson AGX Thor took 4.43 ms median entering chat and 6.79 ms returning to the editor. The slowest CPU frame of 40 took 27.86 ms. GPU presentation was not measured.
- Mac mini at cd2f8540f0 passed the offline locked workspace all-targets check in 67 s and a heartbeat shutdown exercise. See `native-mac21/{check,smoke,run}.log`. Just 2.2 GiB free prevented a full test build. Offstage returned HTTP 402 for a non-CI sandbox.
- `native-win21/{compact,crew,cleanup}.log` on cd2f8540f0. The first MSVC build briefly crossed the disk floor. The delegate retried without incremental build data or debug symbols, stayed above 11,637 MiB free, built app, CLI and xtask in 6m33s, then removed its scratch files. Cleanup left 18,233 MiB free. The four-member handoff and changed-goal approval cases passed on Windows. Neither native host proved the later changes or an interactive sign-in.
- `resume/{barrier,crashbarrier,flow.py}` add a rendezvous only to the disposable Linux build. The worker stops on entry to publish while the UI selects Asks you. The original binary wrote a folder anyway (`revoke-old/log`). A mutex fixed the ordering but failed the frame check in `logs/highlight21`. 168363239a uses an atomic claim immediately before rename. The worker that wins can finish that rename. Cancellation prevents any new claim. The UI stays responsive. `revoke-both/log` shows the empty destination through restart. A manual save preserved the owner's file and used the next folder suffix. In `crash-revoke-old/log`, exit 42 after the click, before the queued access change, still published on restart. d3fd65e6b2 waits for the recorded access change before acknowledging it and treats an interrupted publication as manual for that result. The same exit in `crash-revoke-fixed/log` left no folder and offered Save.
- A fresh review found a window before the worker wrote any receipt. `resume/earlybarrier` stopped the worker at entry to the automatic save. The UI cancelled, the worker reported the refusal and the process exited with code 42 before the access command ran. On restart `early-before/log` found Bench-label on disk. 1526094b97 records the refusal for that result in the locked journal before returning. `early-after/log` then failed because the assertion tried to list a folder that had never been created. Inspected `early-after/after.png` at 1440×900. Asks you, Save as a project and Choose folder were visible. Grade B. The corrected repeat in `early-confirm/log` required an absent destination and a manual save action after restart. Both passed.
- The run in `logs/all21` failed 1/13. Killing the lead at journal line 9 left both helpers done and the lead dead. A 600 ms project lock during relaunch reproduced the same failure. The original server error was unavailable, so the original cause is inferred. 51ae53d1fb allows up to a second for the prior server to drop the private project locks on relaunch.
- On Linux at 1526094b97, `logs/complete21` records 10/10 source checks, app, CLI and xtask builds, the locked offline workspace check for all targets and 13/13 crew cases in 49 s. Of 61 attempts at different journal lines, 59 interrupted a process and two arrived too late. The app filter for bots and agentbar passed 13, failed 0, ignored 3 interactive provider cases and filtered out 420. This build had no injected pauses or exits.
- For issue 148, inspected `resume/{cursor-old,litlight21,mark-ended}/marks.png` on the regulator board in the running app. Taps open the working copy. The original pointer only named the bot. The new cursor says which bot changed 5V, a ring marks the spot and the renderer highlights all changed item IDs for two seconds. `expiry21/log` recorded no tag or ring once the change expired while the bot remained active. Grade B at 1440×900. A cluster of tiny labels still benefits from zoom. Deletion-only focus and simultaneous cursors have code but no separate live replay here.

### Held distances

- `distance21/log2` ran out of disk space on kelvin-3 before tests began. I repeated the same probes in a fresh archive of the final Rust sources on kelvin-2 with incremental compilation off. In `distance21/{run3,log3}`, 41 passed, 0 failed, 0 ignored and 2,133 engine tests were filtered out. The three temporary probes exercised the parser, rejected a move of just one locked endpoint without changing the board, accepted a joint move and injected save and recovery failures. No probes were added to the repository.
- Before 4122e763d4, the count of twelve confused finding a record with enforcing it. In the demo `k11/constraints.kicad_pcb`, six of twelve measured lengths matched exactly at 44, 40, 9, 21, 35 and 45 mm. Two radial dimensions, three unsupported or missing endpoints and one ambiguous binding lacked enforcement in that run. `distance21/measured` independently matched nine orthogonal values using the dimension coordinates, including three whose geometry Kelvin could not bind. That arithmetic does not prove a lock holds through an edit. No KiCad 11 solver ran.

### Independent board proof and DC checks

- In `resume/control-clean/fabrication.log`, the local provider supplied the regulator design in the paired trial. A scripted bot then used Kelvin commands to remove the literal REF** silk placeholder on SW1 and add BTN and 5V. The first UI run proved the two labels but left clipped text. Moving the reference field did not change that finding. The offending UUID identified a separate footprint drawing. The second run removed only that drawing and added the labels. Inspected `resume/control-clean/{marks,opened}.png`, 1440×900. Taps on Put into the project, F9 and Save, then an independent reopen. Grade B. The check in `control-clean/log` found the board unchanged through reopen and no second proposal.
- A separate replay pressed Undo once and saved. Saving changed the segment order. `resume/control-proof/verify.py` compared all top-level board records with multiplicity, finding zero added or missing after undo. The accepted version changed only SW1's placeholder and two labels. Independent KiCad DRC including schematic parity and zone refill found 0 errors, 0 unconnected and 0 parity issues with 8 library warnings. ERC had 0 errors and 33 library warnings. The independent netlist matched all 19 contacts on five nets. Kelvin read back the Gerbers and drills. Verified all 14 file hashes, eight BOM parts and eight placement rows. Inspected the single 40 × 30 mm drawing with four drill hits and layer stack in `resume/control-proof/desk-resume-control-clean/independent/{factory.pdf,drawing.png}`. The 22 entries in `resume/control-proof/regulator-verification.zip` passed the ZIP integrity check. No physical board, live quote or order.
- `weather21/{before,after,verification}.log` reproduced an unsolved R1.2 after the earlier R1.1 issue had gone. 5f63f7463e models a 3.3 V bus with both lines pulled low by an ideal host at J1.3 and J1.4, 35 µm copper and the sensor heater off. The saved documents matched all eight pinned hashes. Both pull-ups measured 0.70922 mA in the worst-case calculation. `weather21/extended-before.log` then exposed false passes for 13.3 V and reversed pins. f3dc057fb6 requires the specified 3.3 V supply and return. `extended-after.log` rejected both, the other five invalid cases and passed all seven checks on the valid fixture. This is one static load case.

### Signed paired trial

Replayed the frozen two-board method in `trial21/` on local signed-in Astra 6.3 low. Each arm had 120 s and 48,000 tokens per board, one Kelvin build and no repairs. Only validated JSON design specifications went to kelvin-5. The pair used a separate planning context and a JSON handoff. This measures a split design task. The two contexts ran in sequence.

- Single indicator 12,749 tokens in 8.65 s, regulator with push button 13,061 in 13.42 s. Pair 25,563 in 15.52 s and 26,370 in 24.20 s. Totals include cached input. See `trial21/trial.log`.
- `trial21/proof.log` shows four successful builds, each with the exact expected outline, holes, pour, pin map, 0 unrouted, no electrical or layout errors, passing factory check and a PDF drawing. Every indicator has 18 electrical and 5 layout warnings. Each regulator has 33 and 9, including clipped SW1 silkscreen. Nobody wins on quality. Keep one context by default on small jobs. No purchase or factory order.

## 26 December, resumed integration

- Preserved J's pending acceptance work and joined J and O on 5b1c7122b9. The pending P worktree is untouched. The plan and access actions use the journal. Linux app check passed. See `~/kelvin-build/041/resume/before/{review,approved}.png`, 1440×900, light and dark, taps on Send, restart, Build it. Review A, result D because Open the project has no target. Full access produced the same private-only result in `before-full/automatic.png`.
- First merged `~/target/debug/xtask crew` passed 12/13. The deep run logged 43 followed by an empty line among counts of 1–6. e9b53c16c0 appends count and newline together. First source checks passed 9/10. Frame scan found the new worker's directory read, its shutdown join, and five extra migration operations. The combined run below clears both failures.
- Five Astra 6.3 low workers covered live copies, schedules, mentions, existing-project acceptance and readiness. This branch owns new project delivery, talk level, planning, real app verification and the final gates. Never run cargo on this MacBook. Linux box kelvin-5, `~/kelvin-build/041/resume/run` for the new replay. The signed trial and Mac results came later and appear in the ledger above.

### Native views and the combined crew

- Linux box kelvin-5. `~/kelvin-build/041/resume/run raw-view "preview(more=False)"` showed a code block in the old binary. The same input in `embed1/inline.png` now shows R1. A bot writes a fenced kelvin-view block with one line, `schematic R1`, `board` or `3d`. It can name one reference on either 2D view. The UI resolves the selected member's project, never a path in the reply. Only the active preview renders. Older views can be reopened against the current working copy. One view per message, root sheet by default. A named part can select another sheet.
- Inspected `~/kelvin-build/041/resume/{raw-view/inline,embed1/inline,embed1/board,embed1/angle,embed1/large,compact1/inline,absent1/inline}.png`. Taps in the real app, scripted provider. 700–1440 px, light and dark. First crop C, too tight. After 2ca03a263a, `scope1/{inline,ref,whole}.png` show R1 and its neighbors, then the whole sheet with Find R1. Grade A. Unknown R999999 shows an error with suggestions. Read-only angled 3D rendering uses installed and project model paths. The picture is fixed-angle. The main editor still owns orbiting.
- `~/kelvin-build/041/logs/view3` on 8eb1668726. Source checks 10/10. Linux debug build of kelvin-app, kelvin-cli and xtask passed. Crew 13/13 in 48 s. 36 + 24 recovery runs, 59 kills landed. 24 members at depth four and six active processes. 9 permission requests refused, 3 writers stopped, 6 incomplete plans stopped, 8 premature steps refused. The new approval cases also require that early edits fail before reaching memory. The two old approval checks had allowed a failed save after an edit.
- The final `coupon1/automatic.png` replaces the outline-only example as a delivery proof after tightening checks. The scripted Layout helper built a board with text and a copper track, reported evidence and handed back three changes. Full access saved and reopened it once. A coupon is no proof of manufacturing readiness.
- `~/kelvin-build/041/resume/run level0 "talk(0)"` and `level2 "talk(2)"` sent the Preferences shortcut, selected AI and agents, chose experience, saved and sent the same prompt. Both actual launch prompts matched the chosen level and included the view protocol. The default was observed in coupon1.
- Merged live copies df4e3654cc, acceptance eb1dbf2f5c, component models fcb5b32a6b and plan checks 625340e008. Independent review found new project follow-up, interrupted save and revoked automatic save issues. 9b85f2d68c and 8974fafa97 address these findings. No macOS, Windows, real-provider or manufacturing validation in this phase.

### Final Linux replay

- Under `~/kelvin-build/041/resume/`, inspected `tour/{schematic,pcb,models,zoom,back,focus}.png` and `side3/other.png`. The seven shots in `tour/log` exercised taps and Escape at widths from 700 to 1920, in both themes. R1 appears between VPP_ON and the diodes on the sheet and between R2 and R6 on the PCB. The 3D image includes the project's own socket and knob. Expand, zoom, fit, Escape, Show all and Find R1 worked. Six project and model files retained identical hashes. Grade A for finding a part. Grade B for 3D because it shows a fixed angle and omits unavailable models. The side panel and reply show the bot's own working copy when the editor has a different project open.
- `~/kelvin-build/041/logs/joined4` for the code in 8974fafa97. Source checks 10/10, debug app, CLI and xtask built. Crew 13/13 in 48 s, 59 kills landed in 61 attempts. 24 members, depth four, peak six processes. Of 500 messages, 20 were kept and 480 refused. All nine disallowed requests were refused. Three stopped writers made no further writes. Eight premature steps and six incomplete plans were blocked.
- A new save records its destination, result and document snapshot. A pending save can be recovered on restart. Turning Full access off cancels an automatic save before publication and rechecks approval for follow-up saves. The overnight replay above forced the race at publication and before staging. A legacy path-only record cannot identify earlier unmatched changes, so Kelvin takes the current private copy as its baseline to preserve the user's edits on disk.
- `~/kelvin-build/041/logs/verify4` on 8974fafa97. The offline locked workspace check passed for all targets. The Linux app filter `bots agentbar` passed 13, failed 0, ignored 3 interactive provider tests and filtered out 420.
- `~/kelvin-build/041/resume/run manual-final "followup(False)"` found one project, no change to the original on the second request and an approval card. Inspected `manual-final/{second,accepted}.png` at 1440×900. Tapping Put into the project brought up Undo. Grade B because the summary calls a label “1 text”. Review applies the edit in memory. `recover-final "coupon(True); interrupted()"` reproduced the state after publication but before the receipt was finalized. Restart cleared the pending marker and preserved every byte. A legacy receipt plus a manual change from BENCH to MINE kept MINE on disk.
- The first automatic follow-up assertion counted the hidden `.history` undo checkpoint as a second project. Inspected both paths on the box. The corrected `auto-reopen "followup(True); recheck()"` passed from scratch, found one visible project with BENCH and AFTER exactly once after another restart and no stale approval card. Inspected `auto-reopen/last.png`, dark, 1440×900, grade A for continuing work.

### Follow-up from this checkpoint

The overnight trial above used a signed-in provider to design the board and a scripted agent for the in-app edits. The later `live23` indicator run covers live design actions through save and inspection. No account goes on a box. Repeat on macOS and Windows before release. No claim of order readiness follows from the scripted coupon, and the interactive provider tests remain open. The fixed-angle 3D preview uses available local models only. Keep previous path-only receipts conservative because the original baseline cannot be reconstructed.

### Project delivery and recovery

- 64187526ba delivers from the crew into a new directory, records the destination and restores it on reopen. On kelvin-5, `~/kelvin-build/041/resume/run manual3 "verify(False)"` and `full3 "verify(True)"` found one project each with all three files, BENCH and the outline intact after restarting and opening. Inspected `manual3/save.png` and `full3/reopen.png`, 960×640, taps, grade B. Both runs used a scripted provider.
- c6e33d8aea fixed a duplicate edit after the stand-in was killed during a checkpoint write. `~/kelvin-build/041/logs/resume4` on 0d9b6c82da records 10/10 source checks, 13/13 crew cases in 48 s including 61 crash runs, 24 agents at depth 4 and peak 6, 9 refusals and 3 stopped writers. a92c0b94b7 passes the chosen experience level into the running crew. The headless fixture ignored the on-disk preference. The later level0 and level2 replays set it in the app.
- Integrated schedule 00fc85e91d, readiness c93cbacd5b, mentions ca1dc57d7c and the first renderer 5840102a37. See the combined run above for the later integration.

## Earlier checkpoints
Pictures (26 December, 1440x900, light), all judged by eye: `~/kelvin-build/041/all2/desk-{first,list,one,crew,page,new-bot,models,accounts}-1440x900-light.png`.

Real bots, accounts and chats in the running app: `~/kelvin-build/041/desk-i/{make,edit,again,order,back,fail,acp,held}.png`, every scene in both themes in `desk-i/sheet-*.png`. A crew that was paused by closing Kelvin: `~/kelvin-build/041/all3/desk-held-1440x900-light.png`.

Evidence for the record: 200 rounds with 1,225 `kill -9` and 160,307 acknowledged calls, none lost or doubled (helper's run of 26 December); the crew's rules over 10,000 random orders of events and the ten cases of the model pass again after a stopped bot may be continued by the person or the bot above it. Tool text: 518 tokens.

Not seen on a real machine: sign-in, the live state of an account, the import of old conversations, the macOS menu over the desk.

Not proven: a crew of real agents, two providers in one crew (the Codex and Droid quota returns on 1 January), recovery after a kill, and every screen with real data.

## State, 26 December 2026, 10:08

- Merged: the runner, `kelvin crew`, private copies and `take`, and the rules of planning (`crates/ax/src/crew/plan.rs`). `cargo xtask crew` on Linux with everything merged: 10 of 10 cases in 48 s, 39 kill rounds (runner 11, agent 11, server 15, too late 2).
- Merged: Chief first in the list, bots that make lasting bots, bots that rewrite instructions with versions and Undo. A made bot never has full access or the right to make bots. App 13 passed and 3 ignored, ax 3, cli 22. I judged `~/kelvin-build/041/desk-m/{desk-first dark, desk-taught, desk-page-versions}` and `~/kelvin-build/041/m-merged/{desk-made,desk-page-made}` at 1440x900. Not seen in a live run: Show, Use, Open, Undo.
- Merged: a crew without a project makes a new one and `crew::deliver` puts it into a new folder; with full access the lead repairs until ERC and DRC pass (at most 8 returns, only once a plan exists, so a question repairs nothing); the lead hears the person's level; `kelvin crew run --full --talk`, `agree`, `full`. `cargo xtask crew` on Linux: 13 of 13 in 48 s with 63 kill runs, 59 of them landed. `cargo checks` clean. Tool text: 1,095 tokens (helper's count, characters / 4). Known: with full access on a design that had errors before, the lead is sent back for those too.
- The gate found two faults, both repaired: `wait` came back early for a message without saying that the wait was not over, and a helper started only from a part of the plan was never launched.
- Merged after it: the first run (agent mode, editor only or none; how much electronics you know) and questions that explain themselves. I judged `~/kelvin-build/041/desk-l-proof/{first-run-2,first-run-talk-new,ai-off-preferences}-1440x900-light.png`, `desk-question-1440x900-dark.png` and `~/kelvin-build/041/l-merged/{preferences-agents-1440x900,desk-question-new-700x800}-light.png`. 36 app tests passed, 4 ignored. The level is stored; the prompts take it; job J passes it on from the app.
- The app's tests are in its binary: `cargo test -p kelvin-app --bin kelvin-app`. With `--lib` nothing runs and it still says ok.
- Running (briefs in `~/kelvin-build/briefs/041-desk/`): O the plan and full access on the screen, J the desk on the crew.
- macOS: nothing has run there. offstage refuses a sandbox (402: its credit covers CI only) and the Mac mini has 0.9 GB free. The cases no longer need `/proc`; brief `q-mac.md` is ready for the first Mac with about 15 GB free.
- Running too: P, a fresh attack on rights and messages (`p-attack.md`).
- Not proven: macOS and Windows builds of the runner, any real model in a crew, two providers in one crew (quota returns on 1 January), sign-in from the desk.

## One trip through Kelvin

This is the intended journey. The evidence below records what actually works.

I open Kelvin with no project and type “I want a tiny weather sensor” in **Projects**. I can put the laptop away before I have named a file. Projects asks where the sensor will live and how I want to read it. I say it goes by a window and plugs into a laptop. It points out that a warm computer could spoil the reading. We settle on a cable.

Projects attaches a one-page brief to the conversation. It says what to measure, how big the board can be, which edge the cable leaves, how it gets power, the price per board, the quantity and whether to include a case. I change the quantity in place. When I type “build it”, I see the work in order, the account paying for it and a separate spending limit for agent work. **Build it** approves that version once. Changing a line before I press it updates the plan. Nothing gets ordered.

Projects replies with the board outline ready to inspect. I can reopen the brief without hunting for a message. In the left margin I can see what needs me and what is still running. I can open a task, stop it or leave it alone. The chat on the right is the one I started with. I click **Board** beside the reply and turn on **Follow** to see the connector move. When I pan, the view is mine again. Closing the drawing gives the conversation the full width again. F9 takes me to the editor without disturbing my view. I move a hole while the layout runs on a copy.

The connector and the hole now compete for the same space. Kelvin shows both positions on the drawing. Projects asks which one can move. I choose the hole. My answer stays with the brief and only the work it affects runs again. A second failed attempt, missing proof or an exhausted limit brings the specific problem here too. A different account is always my choice.

I ask for a second opinion. Reviewer gets the brief and the proposed design, without the builder's explanation. I can pick a missing requirement to see the evidence or ask for a fix. I compare old and new copper before I accept. If I changed the same item Kelvin asks how to combine it. Accepting gives me one undo step. Rejecting leaves my drawing alone.

I open the package. The board, circuit, priced parts list, factory files, drawing and any requested case or firmware belong to this revision. If a check is missing the package names it and stays incomplete. Loading firmware needs a separate click. **Open order page** goes to the factory. I choose what to send and place the order.

The stock check was useful. I choose **Make a bot** from that conversation and call it “Shortages”. I keep the job sentence, choose the account and leave it read-only. I can also start from a blank job or copy Parts. I type `@Shortages` in another chat. I set it to run weekly while Kelvin is open. A shared copy carries the job and requested tools. The recipient chooses access before the first run.

Tomorrow I find my unsent sentence in the same task. The conversation, last checked version, decisions and outstanding question survived the restart. I can resume interrupted work from that point. An interrupted run never looks complete or spends twice because I reopened Kelvin.

## The crew: how bots work together

Owner, 26 December: the person arranges bots however they wish. A main bot on Gemini starts three Astra helpers to look for parts. Every project has its own bot with its own specialists. One bot leads the bots of several projects. None of these may be a feature with code of its own; all are the same three ideas.

### Three ideas

- **Job.** One bot, one piece of work, one private copy of one project. A job can start jobs, also in another project. The person's chat is the job at the top, so a chat with one bot is a crew of one.
- **Message.** One bot or the person tells or asks another. It can point at parts, nets, sheets and places.
- **Note.** Something the crew decided or checked, with its source.

A crew is a list of what happened to these three, in one file. Every screen, every answer that a bot gets and every recovery reads that list. The @ call, the schedule, the second opinion and the Projects build become jobs.

A **bot** is a saved job description: name, face, instructions, memory, what it may change, the model it thinks with, the models its helpers may think with, its **team**, and its home (one project, or anywhere). A team is a list of bots that it can start by name, each with its own model and a highest count. A team member can have a team.

**Any agent program** can be behind a bot. Claude, Codex, Droid and OpenCode (with it every local model) have their own launch. Every other program that speaks the open Agent Client Protocol is added with its command line. All get the same Kelvin tools through MCP, so none of the crew's abilities depend on the provider.

### What an agent sees

One more tool beside `open`, `do`, `render` and `search`. The first four fields write and go together, completely or not at all. `take`, `stop`, `wait` and `see` each stand alone.

```json
{"note":  [{"key": "rail", "text": "3.3 V from an AP2112K, 600 mA", "source": "C51118 datasheet p.5"}],
 "start": [{"name": "parts-1", "bot": "parts", "model": "codex/gpt-6.3-astra/high", "job": "Find a 3.3 V buck under $0.40",
            "give": ["m4", "rail"], "done": ["In stock at LCSC, 500 or more"], "checks": [], "share": 0.2}],
 "say":   [{"to": "schematic", "ask": true, "text": "May I swap U1 pins 3 and 4?", "about": ["U1.3", "U1.4"], "choices": []}],
 "answer": [{"to": 12, "text": "Yes, both are open drain."}]}
{"take": "layout", "choose": {"c1": "theirs"}}
{"wait": ["parts-1", "parts-2", "m13"], "any": true}
{"stop": "case"}
{"see": "crew"}
```

- `see: "crew"` also lists the team, the models that helpers may use, the time and the tokens left. Another project is `"project"` in `start`, and only a project where the person put one of the team's bots.
- A repeated `start` with the same name and job, or the same `say` before its number was seen, returns the first one.
- `wait` returns within 45 seconds, below every provider's limit for a tool call. Then the bot ends its turn, and Kelvin wakes it when the thing arrives, a minute or a day later. A question from another bot also ends a wait.
- `take` merges a finished helper's copy into mine, and loads the result. A clash returns both versions, each with a name to choose. `take: "lead"` brings the lead's present design.
- Any reply of any Kelvin tool ends with new messages and results. So the person can steer a bot in the middle of its work, on every provider.

A bot finishes by ending its turn. Its last message is the result. Kelvin runs the named checks on the copy itself, and the result shows for each `done` line what the bot claimed and what Kelvin found. One failed check wakes the bot once to repair it. The next failure goes to the starter as **short**, with the gap named.

### States

| State | Meaning | Leaves it by |
| --- | --- | --- |
| ready | started, waiting for a free slot | launch, stop |
| working | its process runs | turn ends, stop, failure |
| waiting | its process runs inside `wait` | the thing or a question arrives, 45 s |
| parked | no process, an answer or a job is outstanding | the thing or a question arrives, stop |
| done | every check that Kelvin could run passed | its starter or the person writes to it |
| short | finished with a named gap | as done |
| stopped | the starter or the person stopped it | its starter or the person continues it |
| failed | died, hung, limit reached, or account lost | its starter or the person continues it |

### What is on disk

`work/crews/<crew>/journal` holds one JSON line per call, with its number and a checksum over itself and the line before. A writer takes the operating system's lock on the file, reads what is new, checks the rules, writes one line and syncs. `work/tasks/<run>/` holds the private copy. The program that launches bots holds `runner.lock`, one at a time: the app, or `kelvin crew`.

| Killed | What the next start finds |
| --- | --- |
| before the line is complete | the last line has a wrong checksum: it is cut off, the call never happened |
| after the line, before the reply | the call happened; repeating it returns the same names and numbers |
| after a reply, before the bot read it | a message counts as read when the same launch makes its next call or ends well; until then it is shown again under its number |
| between writing `launched` and the process | no process with that launch exists: the launch is marked died and tried once more |
| the bot's process | the runner writes `failed: died` and resumes the session once |
| the runner | the next one takes the lock, ends processes of the old one by group and start time, and offers to continue |
| during `take` | the merged files stand beside the copy; the next open or save finishes the swap first, under the lock |
| damage in the middle of the list | nothing is guessed: the crew opens read-only and names the damaged line |

### Rules that Kelvin holds, not the prompt

- A job's access is what its starter has, cut to what that bot is allowed. Models come only from the ones the person allowed for that bot's helpers.
- Shares are reserved from what the starter has left, also when a job continues. What a job did not use returns when it ends. A killed job whose use is unknown is charged in full. At most four levels, 24 jobs and six processes; a parked or ready job holds no process.
- Every launch has a number. Kelvin refuses a call and a save from another launch, and holds the crew's lock from that check to the end of the save.
- A turn cannot close over unread messages: Kelvin wakes the bot with them. A job that ends closes its open questions with "no answer, <name> finished". A question to a finished job wakes it.
- The circle of waiting is looked for at every wait and every park. The bot that closes it is told the names and must decide or ask up.
- Silence of three minutes from a process that is not inside a Kelvin call is `failed: hung`.
- Kelvin writes who sent a message, whose question is passed on, and who wrote a note. All text is quoted as data, at most 4,000 characters. A note can be replaced only by its author or a job above it, and the old one stays readable.
- 20 unread messages from one sender to one bot is the limit.
- The top bot asks the person. A member asks its starter, which may pass the question up unchanged with its author's name on it. The person may answer any open question for any bot; the answer says so.
- Stopping a job stops all below it, before any of them can write again.
- A change that is accepted or taken and touches an item that another working bot changed or was asked about is told to that bot.
- An agent outside Kelvin (Claude Code in a terminal with `kelvin mcp`) can lead a crew too. It has no launch, so it only waits and is never parked, and its `kelvin mcp` starts a runner when none holds the lock.

- A bot that ends its turn while helpers still work is parked on them; its last words are not a result yet. If that closes a circle, the bots in it that owe an answer are woken. A finished job below a stopped one cannot be written to.

The rules for waiting, reading, launching and stopping are checked by a model, `docs/formal/crew`: three bots, two launches each, a death, up to three messages, every order of events. It found the last two rules of this list: the first version could put three bots to sleep for ever. Seven deliberate breaks of the rules each fail the property that they should.

### Taken and set aside

- From Erlang: a parent hears about every end of a child and its reason. Set aside: automatic restarts beyond one. A model that failed twice at a job spends the third share too.
- From durable workflow engines: one log, state only from replay, names as the key for repeats. Set aside: replaying the program. A model's turn is not repeatable; its session and copy are kept.
- From T3 Code: a parent does not poll and gets woken. From Capy: one wake for several results. From Claude Code: a separate copy for each worker.
- Set aside, a board of cards that bots and people move: someone has to keep it true, two bots race for a card, and nobody owns the result. The jobs already know their own state.
- Set aside, a mailbox file for each agent: a message and a result cannot be written together. Set aside, free chat between everybody: it costs tokens for all, and the person cannot follow it.
- Set aside, one tool for each verb: ten descriptions in every run.

A fresh reader attacked the first version and found twelve faults with a failing sequence each. The largest: waiting jobs could fill all six slots; a child could not ask a lead that waits for it; a message could count as read before the model saw it; long waits exceed the tool limits of some providers; `take` could be overwritten by the engine that still held the old design; nothing noticed a hung provider. The rules above contain the fixes.

## The person's own way

Owner, 26 December: "i might just start out with 1 chief bot, and the chief bot handles everything for creation", "sometimes i wanna talk to my individual project bots", ask at the start "do you want agents mode at all? if not hide it", and whether the person knows hardware, so that a question such as "13 V at 50 mA" explains "the impact and why and what its asking me".

1. **One Chief to start with.** The first bot in the list is Chief (the stock bot that was called Projects). It plans, makes bots, gives them work and reports. Nobody has to use it: every other bot can be written to directly at any time, and it is the same bot with the same memory, whoever gave it the work.
2. **Bots can make bots.** `make` in the crew tool creates a lasting bot in the person's list: name, job, what it may change, project, model, team. A bot may do so only when the person allows it on its page ("May make bots", on for Chief, off for every other). A made bot never gets more than its maker has, joins its maker's team, says who made it, and can be opened or undone where it was made. A bot cannot remove or change a bot of the person.
3. **What it may pass on.** A job with access to the whole project (`Job::Whole`) can give any part of it to a helper: before, a bot for schematic and board could give a Parts, Case or Firmware helper only reading.
4. **How much AI.** The first run asks: Agent mode, AI in the editor only, or no AI. What is off is not shown anywhere, and Preferences changes it.
5. **How bots talk.** The first run asks how much the person knows about electronics: new to it, built a few boards, designs electronics. The middle one is the default. Beside the choices the same real question is shown as that person would get it. The level changes words and what is asked, never the design or the checks, and bots follow the person's own words when these show something else. Preferences changes it, and so does telling a bot.
6. **A question explains itself.** What is asked, why it matters, each choice with what it changes, and the advised one marked. Under it "Explain more" and "You decide". An agreed fact can carry its meaning in everyday words beside the exact value.

7. **A bot improves its own instructions.** Owner, 26 December: "the system prompts the bot should be able to edit themselves". A bot can rewrite its own instructions, and a bot that made another can rewrite that one's until the person has edited them. Each version is kept. The chat says "Changed its instructions" with "Show" and "Undo", and the page lists the versions. Instructions never carry rights: access, model, project, team size, spending and the switches are outside the text and stay the person's.
8. **Full access.** Owner: "it doesnt ask me anything, does what is best for the end result, and gives me the final stuff built". A choice beside the model in every chat, and a default on the bot's page: **Asks you** or **Full access**. With full access:
   - no question reaches the person: Kelvin refuses it and tells the bot to choose what is best for the result and write down why. The same holds for every helper it starts;
   - changes go into the open project by themselves, as one undo step for each accepted piece, with a saved version before the first one;
   - it goes on until every check that Kelvin can run passes and the package is complete, or until its time or tokens are used. A failed check starts another repair, a repair that fails twice starts another approach with a fresh helper, and Reviewer reads the result before it is delivered;
   - it ends with the finished thing: the board in 3D, the files, the price, and two short lists: what it decided for you, and what nobody could check. Each decision can be opened and changed, which starts only the work that depends on it.
   With full access a bot also searches the web. A bot that asks first searches only in a project where the person has allowed downloads.
   Full access is about the person's projects in Kelvin. It places no order, spends no money outside the agent account, flashes no hardware, changes no account and touches no file outside the project. A bot cannot switch it on for itself or for another bot.

9. **Research, then a plan, then the work.** Owner, 26 December: "it should first plan everything and research on how to build, and then take that plan and push it on all the subagents". With full access this order is a rule that Kelvin keeps, not advice: until the crew has a plan, a bot can read, search and start helpers that only read; it cannot edit the design or start a helper that can.
   - *Research.* Helpers look side by side for what decides the design: reference designs and application notes, the key parts with their datasheet pages and stock, size, connectors and enclosure, power, and what usually goes wrong with such a board. Each finding is a note with its source.
   - *The plan* is one thing in the crew, not a text in a prompt: what the person gets, the agreed facts it rests on, the parts of the work (who, what it must reach, which facts it needs, which facts it must settle for others, what comes first), the risks with how each one will be checked, and what cannot be checked here.
   - *A second reading.* With full access a fresh Reviewer looks for what would make the board fail before anybody draws. The plan is changed or the finding is answered.
   - *Pushing it out.* A helper is started for a part of the plan. Kelvin gives it the goal, its part, the facts it needs with their sources, and the names of its neighbours, so the lead does not retell them and cannot leave one out. A part starts when the facts it needs are there. When the plan or a fact changes, exactly the helpers whose part uses it are told.
   - *What the person sees.* The plan stands in the chat as a short document: what you get, the choices with their reasons, the parts of the work, the risks. While the crew works the same document shows how far each part is, and a part opens the helper's conversation. "Asks you" waits once with "Build it" and "Change something". "Full access" goes on by itself, and the person can change the plan at any moment by writing.
   A small wish ("make this track wider") needs no research; its plan is one line that the bot writes itself.

## The interface, complete

The owner's order of 26 December: the whole agent mode, plain, pleasant and arranged as the person wishes. The bots' results get better as they come.

1. **The list of bots is the person's own.** A project is a heading with its bots; other bots stand under "Anywhere". A bot opens to show its team and, while they run, its helpers. An open project without a bot offers one in the list, in one click: it carries the project's name, its face is the outline of the project's board, and it brings the specialists.
2. **Many at once.** Chats run on projects that are not open. The list says what each bot does now, and what needs the person comes with a dot and the words.
3. **One conversation is the whole surface.** Other bots enter it when they matter. A message from another bot carries its face and name; its parts and nets are links that show them on the drawing.
4. **Crew line.** While others work, one line stands above the input: their faces, then the one thing that matters most ("Layout is routing, Parts waits for Schematic"). A crew of one shows nothing.
5. **Crew view**, in the pane beside the chat that also shows Board, Schematic and 3D. The crew is drawn like a small circuit: each bot is a part, copper runs from a bot to those it started, and a question that waits for its answer is an airwire, the thin line that a board shows for a connection still to be made. A stopped branch is a cut trace. Under it stand the crew's notes with their sources.
6. **Joining.** Choosing a bot in the crew opens its conversation in the same chat. The person writes to it as to any bot, answers for it, or stops it.
7. **One question to the person** sits above the input with the face of the bot that asks, the affected items, the choices as buttons, and the input for another answer.
8. **Coming back.** After a restart the conversation says how many were working and keeps their work: **Continue** or **Leave stopped**.
9. **Models.** One picker for account, model and effort, in the chat, on a bot's page and on each team member. A second row in the same picker is for helpers.
10. **The bot's own page** replaces Details and Settings: face, name and job as text to edit in place, what it may change shown as the parts of a project, model, team, when it runs, what it remembers, what it did.
11. **Making a bot** starts from one sentence about the job. A face from board outlines and silkscreen marks can be chosen.
12. **Cursors.** On a drawing each working bot has its own pointer in its colour, with its face and name. It moves to the item that it edited, and the item is lit for a moment. Only real edits move it.

## States to exercise

The designer checks work many times a day. The short path is one key, the task that needs a decision, the affected object, then one answer. A new designer can take the same path by clicking. These are acceptance criteria, not results.

| State | What I see | Next action or recovery |
| --- | --- | --- |
| AI off | Editor with no active agents | Turn AI on from Search |
| First idea, no files | Projects and a draft | Describe the board or reopen an idea |
| No agent installed | Draft kept and setup available | Install an agent, then rescan |
| Scanning or one installed | Stable account label and availability | Use the detected agent or add another |
| Signed out, expired or absent account | The selected account stays named | Sign in in its own app, then recheck |
| Model unavailable or limit reached | Last answer, draft and reason | Wait or explicitly pick an account and model |
| New task or empty board | One input with the author and allowed changes | Ask or select a bot |
| Brief incomplete, edited or ready | Open questions and the current answers | Edit a line or review the plan |
| Approval pending | Work, price limit and account | Edit or approve once |
| Working, queued or ten tasks | Selected task stays put, latest useful step per task | Inspect, follow, type ahead or stop one |
| Waiting for me | Question beside the affected object | Answer once, keep other work running |
| Checks running, failed or unavailable | Check name and last result for this revision | Inspect the finding or run the missing check |
| Blocked, over budget or failed twice | Last good step and the exact reason | Adjust the plan, increase the limit or stop |
| Offline, failed, stopped or closed mid-run | Saved turn, copy and interruption | Retry deliberately from the last checkpoint |
| Proposal, stale edit or conflict | Both versions with their source | Compare, choose an item or reject |
| Finished with a gap | Each request and what is missing | Ask for a repair or a second opinion |
| Finished, accepted or rejected | Check evidence and decision | Accept once, undo the merge or reopen the task |
| No matches, long text, many steps | Distinct empty search, scrollable transcript | Clear filter or return to the latest message |
| Save failed or history unreadable | The unsaved work and failing file | Keep the original, retry without overwriting it |
| Bot setup, imported or scheduled | Job, requested changes and local grants | Edit, grant, run once or pause |
| Missing model, stale case, unbuilt firmware | Unchecked part or build error | Supply the model, update the opening or rebuild |

## What informed the design

- [Grok Bot](https://docs.x.ai/grok-bot/bots) and the local 1.7.0 study in `~/kelvin-build/041/refs/grok-bot.md` suggest keeping the job, correction and next run together. Give each job a small circuit symbol. A waiting row names the decision. A draft belongs to its conversation. Access and the next scheduled run belong to the bot's details.
- [T3 Code](https://github.com/pingdotgg/t3code/tree/67cbebd6bbc3713fe48a4263532a1aeb3a53895c) is MIT licensed. Read providerInstances.ts, ProviderInstanceRegistry.ts, CodexProvider.ts, AddProviderInstanceDialog.logic.ts, threadProviderInstance.ts and useComposerSelection.ts. Separate the program from the named account, scope the model list to that account and check session compatibility before continuing. Keep an unavailable selection visible. No code or artwork copied.
- [Capy](https://docs.capy.ai/captains) collects decisions and asks for one budget. [Cursor](https://cursor.com/changelog/3-0) and [Antigravity](https://antigravity.google/docs/overview/) make multiple tasks visible. Kelvin keeps the view switch, Checks, review controls and side chat in the editor. In Agent mode the drawing opens on request.
- Task selection preserves the drawing and the draft. Opening a task is navigation. Only acceptance changes the live design. The product rules are `rule/preserve-mental-model`, `rule/preserve-user-input`, `rule/navigation-vs-action`, `rule/undo-only-when-honest`, `rule/cover-reachable-states` and `rule/keyboard-complete-flow`.

## Earlier directions, set aside

Use the same real design and proposed change in all three. Compare the space left for the board, how quickly the next decision reads, and the cost of moving among ten jobs. These are tasks a person started. No crew screen precedes the paired trial.

1. **Task list.** Replace Layers with a quiet list of conversations. Show the last useful step under each title. Keep the full thread and review on the right.
2. **Drawing first.** Collapse the navigator into a slim strip of circuit marks with the selected decision on the drawing. Expand the names on request. Keep the thread on the right.
3. **Review desk.** Use the left side for the selected request and its evidence. Put a compact task switcher above the right thread. Check whether the extra review detail earns the space it takes.

## Evidence and next work

- Started from `0217ecba9e` on `041-agent-mode`. The full brief is `~/kelvin-build/briefs/041-agent-mode.md`. Roadmap 0.3.3, 0.4.1 and 0.6.0 are on `030-roadmap`. The later brief limits the paired trial to two boards per approach. No large benchmark or publication.
- The existing New conversation clears turns and sessions. The current attached agent follows a tab. A separate working directory alone cannot isolate a task.
- Next, record the baseline, render the directions and select one. Then prove chat restoration, isolated work and acceptance, accounts, restricted tools, the paired trial and the build checks. The case, distances, factory page and firmware follow. External-user retention, a physical print and a real quote require separate evidence.
- Use `~/kelvin-build/box-sh kelvin-2 041-agent-mode` for the working tree. Keep evidence in `~/kelvin-build/041/` and pause the box after every batch. No local Cargo or Kelvin runs, no credentials on boxes, no pushes to a forge or merges to main.

## First implementation pass

- Linux baseline in `~/kelvin-build/041/shots/before/{before,after,review}.png`. Clicked New conversation in the chat scene using Rune's tap by key. The old thread vanished, with no switcher to get it back. The review scene reports 51 new violations on the sample move, while the separate historical scene says six. Use the live check.
- History now keeps the original project's chat fields readable and adds other conversations, draft and ID. No truncation at 50 turns. The existing warm-process test now starts five chats with a stand-in on a copy of pic_programmer, drops the application state, reopens the project and verifies the five prompts, drafts and resumed provider sessions. Linux binary test passed 1, failed 0, filtered 441. Log in `~/kelvin-build/041/logs/history-bin.log`. This exercises a new state in one test process. A separate process restart and crash check remain.
- Each private-copy merge needs a review revision as well as choices. The first probe passed, then a second reader identified active routing, stale choices and filled zones to check. Account review identified differences between login and launch settings, status, and catalog scope. Both are in revision. Nothing has been pushed.


## Direction change at 23:47 UTC

The owner clarified that Agent mode opens with only bots and chat. The editor stays available with side chat. This replaces the roadmap's always-visible drawing and the initial task-list decision. Keep the same native window, real proposal, review authority, camera and saved chats. Hide editor controls completely in Agent mode. Let a person inspect a board, schematic or 3D model on demand. Closing the inspection returns to the same conversation. F9 restores the exact editor.

The three early native directions are in `~/kelvin-build/041/shots/m1/early/`. At 1440 the list left 804 points for the drawing. Rail left 996 but made three finished jobs indistinguishable. Desk left 776 and exposed raw check names. None meets the updated opening state. The new comparison uses the same pic_programmer change and no visible canvas until the person chooses it.

1. **Contacts.** Bots in the left column with a small circuit mark, name and last useful line. The conversation takes the rest of the window. A result carries its own inspect and review actions.
2. **Journal.** Recent tasks lead. Choose a specialist from the row above them. Replies read as short notes with an inline work record.
3. **Focus.** The bot names run across the top. Hide the sidebar and centre the conversation. A switcher reopens saved chats.

Reference images inspected from [Flavio Copes](https://flaviocopes.com/grok-bot-vs-cursor-projects/), [a public desktop screenshot](https://cdn.topbusinesssoftware.com/con/app/proj/grok-bot.s/screenshots/Screenshot%202026-08-11%20at%2011.59.20%E2%80%AFAM-687251e8.png/1000/auto/1) and [the desktop issue report](https://forum.cursor.com/t/grok-bot-mac-mobile-computer-stuck-connecting-messages-get-no-reply-ticket-t-f81493/171747). Use the stable roster, one obvious text input and results that stay with the conversation. Draw original marks from copper, pads, traces and board outlines.


## Milestone 1. Contacts

Keep Contacts. A bot stays in the same place while its last answer becomes a draft or a decision. A person who starts with one sentence can recognize Projects without knowing which files make up a board. Journal makes a long-running job easy to find but replaces the names a newcomer needs with tiny marks. Focus is appealing for one chat. Its strip loses every work preview and leaves no room for the next bot a person makes. Keep the collapse control for people who want that space.

I looked at all four 1440 × 900 light captures in `~/kelvin-build/041/shots/m1/`. Each uses the native Rune tree and the pic_programmer design. The conversation is a scene fixture. Moving U2 3 mm to the right runs Kelvin's proposal and checks. The overlap with R12 and 51 new findings come from the result. Tapping View design showed the board beside the same answer, with the move marked in place. No canvas appears in the opening tree. The first render lost the white trace detail on each bot because Rune masks icons. Drawing copper and silk separately fixed it. The project title also fits in the drawing header now.

- `contacts.png`, `journal.png`, `focus.png`, `inspect.png` and their matching trees. Run log in `~/kelvin-build/041/logs/bots-second.log`. Earlier passes in `initial/` and `early/`.
- This compares directions. The result is provisional at the other widths and in dark mode. Keyboard travel, restart, closing the design, side-chat continuity, live agent isolation and creation from a first idea still need proof.
- A separate reader identified failed-save retries, a rename collision, check sessions replacing chats, partial responses and draft replacement on project open. Correct these before relying on recovery. Distance lock review also found split saves and draft recovery problems. The author is correcting those on kelvin-3. The job permission review found lost scope on plugin permission intersection and a helper grant that still needs to be connected.
- The initial macOS all-target check passed on Offstage. Three later sandbox jobs returned `409 sandbox-closed (credit-exhausted)`. That leaves those changes unverified on macOS. Use Linux for the pending probes. No authorization or credentials travel to a Linux box.

## Milestone 2. One conversation

The owner's clarification takes precedence over the early board-led layout. Default Agent mode shows only bots and chat. The optional drawing opens beside it. The editor keeps its side chat. Neither mode creates a second project or silently accepts work.

Ran the indicator and button supply briefs with Astra 6.3 low, 48,000 total tokens and 120 seconds per approach per board. Both approaches used one Kelvin build and no repairs. The pair used a fresh second context with a JSON handoff. The single runs used 12,776 and 12,960 tokens in 7.88 and 10.60 seconds. The pairs used 25,694 and 26,395 in 16.55 and 23.62 seconds. Each approach preserved all six and nineteen pin contacts, three and five nets, and the specified outline. Four factory package checks passed. The indicator had 18 ERC and five DRC warnings. The button had 33 and nine, including a silkscreen clearance. Disabled checks count as incomplete. One agent gets the steps. Only an explicit second opinion starts another context.

- Reproduce from `~/kelvin-build/041/trial/`. Read `method.txt`, `study.py`, `build.py`, `score.py`, `trial.log`, `score.log` and `logs/trial1.log` in the parent. The models ran locally. Only specifications went to Linux.
- Linux checked the workspace and passed 20 scoped MCP probes. Restricting permissions and reopening the project keep the selected job. The journal now retries saves and preserves drafts, account identity and partial replies. Linux passed 18 agent bar tests with three ignored. Nine of ten source checks passed with two unused fit functions pending UI integration. See `logs/job-scope.log` and `logs/integration1.log`.
- The parts plan caught 15 mismatches. The sources probe used example seller data, a real Device library and a generated PDF. Live stock still needs proof. Case intersection found 20 planted failures and cleared 20 controls. Independent solid checks covered 16 placements. The fixed Uno and Adafruit BME280 bring-up image has 123 instructions. No device has been flashed.
- Distances passed 15 Linux probes before the second recovery fix. Kelvin read 12 demo length records. The later probe above found six enforceable lengths. The command guard and second recovery patch need a new run. See `distances/`, `fit/`, `sources/` and `k11/` under the same evidence directory.
- Next connect task copies, independent process lifetimes, conflict decisions and review to the conversation. Then verify creation, accounts, custom bots, schedules, brief, delivery and optional inspection. Scope and delivery checks stay incomplete until tested together.

## Milestone 3. Private work and checked files

- Linux checked all targets through the first private-run integration. A bot starts on a snapshot of the drawing in memory, with its project limit and job. Its process has no editor token. The open drawing gets a proposed merge only after Review changes. The receipt comes from Kelvin applying the parked transaction. A changed revision clears conflict choices. A stale preview is now released. Reviewer gets a separate copy and the original request as data. Run current end-to-end proof in `~/kelvin-build/041/conversation-proof` with `--bin kelvin-app`, not the library. The fake executable only transports messages and launches Kelvin MCP.
- Linux `logs/integration3.log` passed the bot library probe, a two-connector planned board with four pin assignments and the source fixture checks. Both `integration3.log` and `distance4.log` passed 39 save, recovery and held-distance tests. The latter includes Keep Both and distance-only recovery. The fault-injection test restores sources in a finally block.
- `logs/integration4.log` passed all four factory receipts, the refusal cases, the board checks report probe and the workspace build. The package fixture supplies example CSV. The disabled ERC, DRC and parity checks are unavailable. Source checks passed eight of ten with five unused APIs and the file-touch count now lower after the autosave fix. Lower the budget to four. Use the APIs as the UI is wired.
- In progress, with final evidence still pending, are named bot profiles, shared files, per-bot grants and memory, mid-chat accounts, saved history and the @ picker. An unrecognized login stays unavailable. A bare launch with AI enabled starts in Contacts after onboarding. A file launch opens the editor as usual. Press F9 from either. Agent mode now has its own accounts page and full-height creation flow.
- Continue with visual inspections in `shots/m3`, independent task replay, scheduling bound to one project, and brief approval through checks. Bring the case, firmware, distances and proof of actual purchased parts to the same conversation. No hardware transfer, purchase or publication is authorized.

## 26 December, full-window conversations and schedules

The owner chose chat first. The empty thread centers a draft, three starter ideas, an account selector and an @ picker. With no account the same draft has one Connect action. The input stays at the bottom in an active thread. Choosing View design shows a native board alongside the same chat. F9 returns to the editor. This replaces the earlier board-first direction for Agent mode.

I reviewed native captures in /Users/hridyaagrawal/kelvin-build/041/shots/. The 1440 × 900 opening in m3/idea.png left the input several hundred pixels from the question. In m4/idea.png the two are together. I checked m4/no-agent.png, m4/mention.png, m4/pick.png and m4/compact.png at 540 to 1280 pixels. The @Parts selection kept both sentences of the dark-mode weather draft. m3/peek.png, m4/back.png and m4/proposal.png show the real U2 change and the review decision before and after closing the optional drawing. m3/details.png exposed an unhelpful 58-pixel history column. I replaced the text search there with an exact bot filter, removed empty conversations and gave it a full-width list. Inspect the next build of that screen, the settings account choices and search results. The native scenes use test accounts. No live provider is implied by the pictures.

The off-repo routines-proof replay passed on Linux with one real Git commit, two scheduled runs, a read-only @ helper with a wider personal grant, a missing account, a saved draft and an imported definition without grants. logs/routine2.log passed workspace check and one integrated replay, including the stale activity edit that must leave memory alone. The 369 ms Rune warning includes work performed by the disposable replay itself. The independent reading found four other risks. A missing schedule baseline now arms on first observation, a saved bot keeps its project, only a launched process advances the last-run stamp, and a helper on another account receives no previous turns. Schedules check the latest commit every 30 seconds while the matching project is open. Multiple commits between checks can coalesce. The watcher is offline in scenes.

logs/grade1.log caught 4 of 4 planted errors. That older checkout failed compilation on Record.bot visibility, fixed before routine2, and dead-pub on fit::load_case and fit::stale_openings, pending UI callers. logs/routine2.log verified 65 Linux wheels, Python and the fixed CAD source. Both sample plans produced a base and lid, each in STEP and STL. The 306 MB download kit now lives only at ~/tmp/041/case-tools on kelvin-5. The tests used a temporary tool directory. The shipped installer, macOS and Windows remain unproven. I removed 17 clean merged helper worktrees and kept their branches.

## A board from the conversation, 26 December

The replay at ~/kelvin-build/041/logs/pair6.log exercised three independent provider stand-ins using Kelvin MCP and three private copies per board. On pic_programmer, interf_u and complex_hierarchy the 9 accepts, 9 independent undos and 3 user undos passed. The disk source stayed unchanged. KiCad found 0, 3 and 1 existing errors on the first Kelvin save and identical error records after the edits. Opening the old interf_u file in Kelvin changes the edge cited by one zone report before any edit. Counts stayed at 3. The first two failures were different ordering of new drawings and of generated teardrops. 3eba6cb576 compares the exact new items, retains existing order and compares all zone text.

On the 84,806,775-byte Jetson AGX Thor board, 40 switches kept focus, draft and zoom. Median first Rune frame was 2.824 ms into Agent mode and 6.241 ms into the editor, worst 13.109 ms. This measures CPU, without presentation or native key latency.

In ~/kelvin-build/041/shots/m5 I inspected brief.png, edit-small.png, new.png, details.png, side.png and m4/medium.png. The first edit form scrolled to the end. Its own page and fixed controls need another capture. Two scripts addressed the settings model button from chat, so they have no picture yet. The optional design split shows the affected geometry, review and undo authority. The plain launch still has no board panel.

IDEA 1 used a local Claude protocol stand-in for the chat and one bad plan, then a corrected plan and an independent reviewer. The native test edited the brief by keyboard, approved once, checked four pins and found a missing requirement, with no order offered. It passed assertions and then the binary exited with signal 11. The same binary exited cleanly in four subsequent runs (logs/idea2.log). Investigate shutdown before treating it as reliable. The two synthetic cached resistors do not prove live sourcing. The first board passed 2/7 checks. After registering stock libraries in the new project and turning on ignored rules, logs/config1.log reports 5/7 passed. No supply load or simulation was available. An independent export probe verified 9 Gerbers, 2 drills and 2 mounting holes. The app withholds the package on these findings.

## Restoring work and tuning the bots

The two disposable native replays in ~/kelvin-build/041/logs/flow3.log passed. Restoring the completed board after a simulated interruption did not run the builder again. Disk edits and changes in the editor made the report stale. Tab and Return opened the design and F9 kept the chat and draft. The second replay covered saved bot defaults, import with no permissions, project scope and weekly and post-commit jobs. Two earlier process exits after passing the project assertions gave signal 11. Ten subsequent direct runs and two debugger runs exited normally. The cause is unknown. In shots/m6, edit-small.png keeps Save and Cancel on screen, drawer.png keeps account and bot creation reachable and model.png shows the per-bot choice. I inspected those and compact.png, mini.png and chosen.png.

Six small signed Astra 6.3 low prompt trials used 79,164 tokens including cached input. The prompts, replies and usage are in ~/kelvin-build/041/prompts/runs. I kept the first revision for Schematic, Parts and Firmware and the second for Layout, Reviewer and Case. The useful changes were a precise source for the pin, the first sensor test, both parts that bound a move, an unsupported load assumption and the extra clearance for a plug sleeve. Projects v2 assumed a battery and price early. The third version asked one question and gave a default. The plain answers solved some of the same problems. These matched tasks compare reasoning and wording with no tools. They do not rank models or prove a board works.

I inspected m7/intro.png, case-hello.png, measured.png and fit-dark.png. The last two use a 30 by 20 mm board, two holes and actual resistor STEP geometry on kelvin-5. The old greeting remained after measurement. Replace it with a dimensioned drawing. All ten Linux source checks passed after using the shared length formatter, removing hidden starter controls and recording the existing worker checkpoint write in the theme budget. Checkpoints run in the board build worker. Verify case output and overlay before moving to held dimensions, firmware and full board checks. No order approval or real hardware claim.
## Native case output and recovery checks

The keyboard replay in ~/kelvin-build/041/case-proof built a base and lid using the pinned CAD tools. Both STEP solids reopened in Kelvin without missing models or reported part intersections. Model triangle counts changed from 436 to 148 and back to 436 as the user hid and showed the case. The documents in memory and the design files on disk stayed byte-identical. The first probe compared the board mesh, which correctly never changed. The corrected probe reads the separate model mesh. See logs/caseproof1.log and caseproof2.log. The solids were not printed.

A fresh file-lifetime review found two faults. Both failed before the fix in logs/switch-red.log. The first runtime lost the interrupted draft on disk and in the composer. Restoring the chat before saving the recovered review keeps the draft intact. A second project also inherited the first case report. Each case task now belongs to one open engine, including outstanding reads. The same two replays passed in logs/switch-green.log, along with all ten source checks. The pin scan found no paired Uno and sensor example among 374 boards and 468 schematics. One unpaired board uses an ATmega328.
On the same board, logs/jointcase1.log passed both replays in 13.51 seconds. One built a standalone case. The other requested a case in the brief, generated it against the saved board, restored the project and opened the report in Case. A change to the copied lid changed the file digest. The agent transport used a local stand-in, with real CAD output. This board still falls short of ordering. The package includes case files only when the checks pass.

I inspected shots/m8/shape.png and shape-side.png at 1280 and 540 pixels. The dimensions follow the CAD inputs. In m8/print.png and fit.png the lid looked too dark in the 3D view. I kept automatic lighting bright for cases only. The new m9/fit.png and open.png show the same assembled board and the base with the lid removed. The normal editor lighting preference stays unchanged.


## A ruler that holds, 26 December

Projects can now return a base and lid with the board. In Case you can remove the lid and inspect the fit in 3D without changing your layout. The trial caught an edited print file and kept the order step closed while the electrical checks were incomplete.

In the board editor, measure between two pad, via or footprint centres or straight edge midpoints. Select the distance, horizontal or vertical separation. The first stays fixed. Setting a lock moves the second, provides an undo record and saves the constraint beside the design under .kelvin. Pick the same pair in either order to change or release a lock. The panel belongs to that exact project and revision.

In shots/m10/hold.png the ruler covered the values with its ticks and its button missed the click. I moved the button into the editor's tool layer. I inspected m11/hold.png, m11/distance.png and m11/axis.png in light and dark. The first input probe ran without a viewport and clicked outside the canvas. After setting the same viewport as the renderer, logs/ruler2.log passed one full interaction on a private board. The first hole stayed still, 23 mm became exactly 10,000,000 nm, reopening retained the lock, and Tab and Return released it. Reopening again showed the new distance with no lock. The lower-level run in logs/distance4.log covered 39 cases. KiCad 11 and the timed first-use study remain unverified.

The stock-trial manifest names 18 verified STEP files from KiCad 10.0.8. In logs/ruler2.log Kelvin saw 3/3 lamp models, 68/68 for complex_hierarchy and 23/25 for sonde xilinx. Lamp passed the part check but has no measured mounting holes or openings. The second outline failed the rectangle rule. Two DSUBs have no supplied STEP file. This makes zero of three complete real cases. Never infer access or how a board stays in place from a clean part check alone.

## Drawing and electrical fixtures

An independent comparison of three drawings to the private KiCad drill reports in ~/kelvin-build/041/factory matched 26 holes including one slot. Both solder masks were missing from the two default 1.6 mm stacks. The new draws use the same thickness-bearing layers as the KiCad stack reporter. I read and inspected factory-v2/lamp.png and preview.png from the new PDFs. Both total 1.600 mm with the two 0.010 mm masks. The outlines still measure 35.560 by 25.400 mm and 36.850 by 25.060 mm, with 6 and 14 drills. The slots source was unavailable for an independent outline and slot length comparison.

In logs/power1.log an independent fixture on a 5 V rail and 5 mA electronic load passed ERC, DRC, open nets, schematic parity, X-ray and a DC operating point in ngspice. A passive resistor control passed five. X-ray correctly reported that it had no measured chip load. This exercises the checks directly, separately from the idea-to-board path. Real parts, a fresh review, priced stock and approved factory output remain separate checks.


## Firmware startup test

The local compiler accepts exactly the supported module pair and real routed wires. It compares schematic pins to board pads, checks for disconnected copper and a free LED output, checks the address and confirms the wiring in the open design and the saved design. An AVR Clang assembler produces 266 bytes. Save firmware writes the pin plan, assembly, binary and guide. A transfer additionally checks the current design digest, saved program and USB serial port, and requires a manual confirmation in the desktop app.

In m12/first.png and bad.png I saw the expected entry state but an incorrect claim that two newly opened documents differed. The editor and a new engine reserialise the fixture differently. The new check uses the electrical evidence in each. An editor snapshot has no cached copper graph. Rebuilding connectivity when absent fixed the other misleading error. A fresh functional reader found that interrupted writes could leave partial output and that a subsequent user message could retain the old port. The second-file failure in logs/fwred.log reproduced the partial folder. The new save stages and publishes without replacing existing files. The port is cleared on a new turn, project or conversation, or a stale revision. Unsupported platforms get a separate explanation.

On kelvin-5 logs/fwgreen.log passed both replays, 21/21 unchanged source files and 10/10 source checks. I inspected shots/m13/program.png, files.png, upload.png, source.png and fault.png. The source expansion jumped to the last line. The port button looked available while empty. A scrollable source pane, an explicit disabled state and a wiring diagram replace those treatments. No transfer was performed. The checks use a synthetic pair built from stock symbols and footprints. No physical Uno test, macOS toolchain run, or general firmware support is claimed. The functional proof is in ~/kelvin-build/041/startup-proof.

## Following up on an answer

Kelvin breaks a request into numbered lines, sentences and semicolon-separated points before sending it. This works for design conversations with two to 64 points. It does not try to infer every clause in a sentence. The chat attributes the evidence to the bot. Missing or ambiguous records leave the point open. The report has no say in design checks, accepting edits or releasing files.

On the lamp board, a plain reply and a reply with the evidence format both named the one impossible request in all 20 three-part tasks. The structured replies also declined two questions about plated holes because the supplied description only counted through holes. This is a gain in visibility, with no measured gain in accuracy. Astra 6.3 low used 13,841 and 15,060 tokens respectively, 28,901 total. The inputs, both outputs and usage are under `~/kelvin-build/041/prompts/runs/coverage-*`. No additional signed runs were needed for the replay.

The offline app replay in `~/kelvin-build/041/logs/receipts1.log` passed 20 of 20 through the provider reader, saved history and reopening. Asking about one point kept the existing draft and sent nothing. Bad evidence left its point open. Judged `~/kelvin-build/041/shots/m15/{request,report,why,compact}.png` at 540, 1280 and 1440 wide. Follow in the optional drawing view and a complete build from real stock remain next.

## Follow on a private copy

The Linux replay in ~/kelvin-build/041/follow-proof kept three live Kelvin MCP sessions open. Each changed a different copy of the same board and paused before saving. The Rune app saw the edits at 30, 20 and 10 mm on X with the same 25.4 mm Y. The camera stayed still until Follow. Tab and Return chose a bot and toggled the view. A wheel zoom, a pan and changing conversations each stopped following. Deleting the target cleared the marker. Closing the drawing restored the previous cameras. All three accepts and three individual undos kept a concurrent edit by the user. The user undo restored the original state. The independent KiCad report had 0 new errors. See logs/follow7.log under ~/kelvin-build/041. All 10 source checks passed. The providers were local protocol stand-ins.

I inspected shots/m16/moving.png and small.png. They followed a recalculated ground pour instead of the component. In m17/waiting.png, dark.png and small.png the correct component was framed, but the tag covered its pins. In m18/move.png and wide.png it sits above the part, and the line measures the move on the copy. I also inspected m18/report.png and report-mini.png. The project name now appears beside the bot at desktop widths. The narrow version keeps the follow-up button legible. The display uses the editor’s length formatter.

The first headless test missed the marker because the test runner had no compositor to step the moving camera. It now advances the same camera function as the compositor. The independent review also identified navigation history loss and a stale marker after deletion. The temporary sheet view now leaves Back and Forward alone. A multi-sheet replay remains to be run. Follow tracks actual edits on a task copy, without inferring an agent’s attention from its prose. The next work is manufacturer drawings, stock and electrical checks on a real pin plan.


## Real parts, 26 December

Verified the manufacturer drawings for C21190, C94869 and C2905434 against their stock KiCad symbols, pad sizes, spacing and the header drill. Their PDFs are pinned by digest. The J1 page has no extractable text, so its evidence names the drawing and leaves the line empty. The other two cite the section on the drawing page. The pin numbers come from the matching KiCad part. Kelvin rejects a different package, file or polarity. The saved project records the pin evidence alongside the quotes, pin plan, parts list and checks. Chat reads the evidence in a background task after checking the saved design.

In ~/kelvin-build/041/catalog-real the offline fixture maps the JLCPCB product pages to saved quote data with the page URL and digest. The first run in logs/real1.log rejected six invalid inputs before drawing but failed to reopen both valid boards. Exporting the schematic netlist in logs/realdiag.log showed KiCad's root prefix on local nets. The plan now keeps that prefix for local connections and reserves bare names for rails. In logs/real2.log the same two plans passed outline, ERC, DRC, schematic parity and open connections with zero warnings. The six invalid inputs still failed. Both valid boards rejected a changed pin evidence file. Parts alone for ten units were 0.448 USD for the indicator or 0.23 USD for the load. The prices are saved, not live.

The workspace check passed. The theme gate flagged a raw net in the first pin view. It now uses display_net. Next are the native pictures, power and simulation on a supported plan, the sensor inventory in ~/kelvin-build/041/weather-research and a two-sheet Follow replay in follow-sheet-proof. A real factory order, physical case fit and a hardware upload have not been tried.

## Reopened packages and Follow across sheets, 26 December

On kelvin-5 I replayed the previous audit and its replacement against the saved 1 kΩ load with a new factory package. I supplied green checks, review and quote time to isolate the order decision. The old audit passed a board-only package with a case requested. The new audit refused missing and failed fit reports, allowed the board-only brief and kept inspection available. A record with no quote time identified the missing pin evidence. No browser opened. See ~/kelvin-build/041/restore-order/run.sh and logs/order19.log.

I inspected shots/m19/board.png, parts.png, led.png, header.png and small.png. The saved price, quantity and drawing citations are readable in the desktop views. Worst grade C: opening the resistor pins at 540 × 600 scrolled its name and pin table above the viewport. Keep the selected item visible next.

The workspace check passed and all ten source checks passed. In logs/resume19.log the offline Rune replay used Tab and Return to follow a move on pic_sockets.kicad_sch at (96.52, 72.39) mm. Closing inspection restored both cameras and the root sheet, then two Forward and four Back actions hit the expected sheets. This checks navigation, not the electrical result of moving a symbol away from its wires. Next: pin expansion, bot settings, real power and simulation and the sensor inventory.

## Linux settings preview, 26 December

The account picker and Weekly crashed on different runs. In ~/kelvin-build/041/logs/schedule22.log the third attempt stopped in libvulkan.so.1 while wgpu named a command buffer. The installed loader is 1.4.309. Rune now uses the board renderer's Linux workaround for [the loader race](https://github.com/KhronosGroup/Vulkan-Loader/pull/1866): omit debug object names, keep validation. The same scripts passed 12/12 Weekly runs and 3/3 account runs in logs/m23.log. I inspected shots/m23/schedule.png and account.png. They show the form and the menu; the tests used no signed-in account.

The first keyboard replay could not link on kelvin-2 (459 MB free). I left the shared cache alone and moved the replay to kelvin-3. The m24 source check caught a path in a muted label. With the project name in full ink, all ten checks and 18 native captures passed in logs/m25.log. Next: finish the keyboard proof and pin/settings checkpoint. In logs/dc-before.log the original 1 kΩ board again missed power and simulation, 5/7.

## Bot settings and pin inspection, 26 December

I made the name editable beside the bot's mark, put access and account in the same column as instructions, and kept Save and Cancel outside the scrolling form. Choosing a schedule without a project or account shows the missing step and disables Save. Choosing Manual again lets you create the bot. The account and access menus close each other. The project chat now scrolls the selected part into view, and shows a failed audit immediately above the order controls.

Judged files under ~/kelvin-build/041/shots (all .png):

- Before: m3/settings, m5/new, m6/model, m6/chosen. In m20/small and diode the pin rows stay together; legacy still hid the warning. In m21/new, set, stock, settings, memory and access I caught typing spilling into the next field in the replay and an overlap during the access transition. I corrected the replay interval and removed the conflicting layout motion.
- m22/new, set, stock, settings, memory, access, account, compact, profile, share, create, legacy and small. The file called share shows a switch to a second account, not a file transfer. The schedule failed before capture. See m23 above for the rerun.
- m25/job-960x640-light, job-960x640-dark, job-1440x900-light, job-1440x900-dark, pins-960x640-light, pins-960x640-dark, pins-1440x900-light, pins-1440x900-dark, access, account, profile, switch, schedule, narrow, back, legacy, small and collapsed. Taps opened and closed R1 at 540 × 600, switched model and account, and recovered from a blocked schedule by selecting Manual. Worst B: the sidebar fades the last bot at 640 high, and the Datasheet button sits near the lower fade. The selected part, price, both connections and source stayed readable. The stale evidence warning no longer hides behind the header.

Tab, Return and paste created Copper, edited instructions and memory, refused a stale log overwrite, checked an imported copy had no grant, memory or account, cancelled a clear and saved Weekly on a copy of pic_programmer. The first run printed 1/1 then died at exit with signal 11 (logs/keyboard25.log). Six replays of that binary exited cleanly with 1/1 each (logs/keyboard-exit.log). No core on those six, so the shutdown fault remains unexplained. These are offline Linux results, not live provider sessions.

## Power and simulation on a supported plan, 26 December

The 1 kΩ load board now proves all seven checks. crates/ax/board_checks/dc.rs recognises only a verified plan: the reviewed two-pin header on a stated 5 V supply and 1 kΩ or 4.7 kΩ resistors with both pins on +5V and GND. Anything else, including the LED board, keeps the old unavailable result. X-ray gets the measured worst-case current (5 V over 1000 Ω minus 1%) at the exact pads, and the thermal result must cover every resistor below its 70 °C rating. A strict isolated worker runs ngspice on the same circuit; Kelvin requires V(feed) = 5 V and I(v1) = −5 mA within 1e-8. The evidence, netlist, operating points and temperature estimate are saved in checks.json and hashed into the board revision.

In logs/dc2.log the load passed 7/7 in both resistor orientations: −5 mA, 25.25 mW, hottest 39.5/40.6 °C. The LED board, a reversed header, a 12 V brief and a missing worker all stayed unchecked. Editing checks.json after the build invalidated the revision. logs/dc-gates.log: cargo check --workspace --all-targets passed and all 10 source checks passed. A fresh review flagged two points, both covered: the model runs only after outline, ERC, DRC, parity and open pins pass, and plan pins were verified against the saved board, so a divergent schematic cannot inherit the result; the MPN gate admits only two-pin parts, so no connected pin can be silently skipped.

## A working weather-sensor plan, 26 December

A fresh review confirmed the SHT40-AD1B-R2 from the original Sensirion datasheet (v7.3): 4×0.50×0.30 mm pads at ±0.70, ±0.40 mm, no central copper, VDD 1.08–3.6 V, pins 1 SDA, 2 SCL, 3 VDD, 4 VSS, page 17. JLCPCB C2909890 had 6,041 in stock at $1.6519 (saved page, not current). crates/engine/parts/plan/drawings.rs now has per-pin signal rows instead of the old two-pin pair, and seven parts are reviewed: the new SHT40, two 4.7 kΩ resistors and the four-pin header with saved page, package and document evidence. Only these seven pinned document URLs pass the supplier check.

In logs/weather1.log the 3V3 I²C breakout built and checked: outline, ERC, DRC, parity and open pins passed, the BOM prices all six boards at $10.14 from saved pages, and power/simulation stay honestly unavailable (no measurable load, no X-ray source). Controls refused a wrong U1 pin signal, the EP footprint variant and the wrong document. Citations cite page 17 "Pin assignment".

## Bot settings screens and the headless crash, 26 December

The settings form, parts pinning and audit note placement are verified in shots/m22 (13 of 14 captures; schedule crashed once) and shots/m23 (account picker at 1024 and 960 widths, schedule guidance at 960 light). Judged: m22/{new,set,stock,settings,memory,access,account,compact,profile,share,create,legacy,small}.png and m23/{account,schedule}.png. The new-bot form keeps instructions, access, account with provider marks, model and effort pickers, schedule segments with real guidance, and Import/Cancel/Create always reachable; the account picker no longer overlaps after an instant transition, and the saved-design warning sits above the composer. Fresh read-only reviews of the settings and renderer changes found nothing.

The intermittent headless SIGSEGV is the Vulkan loader: the core stack in logs/schedule22.log shows wgpu's set_object_name on a new CommandBuffer crashing in libvulkan.so.1 while Rune submits the first frame. The loader on the box predates 1.4.345, the race the loader fix notes. Commit 81d117de4c stops naming on Linux by removing the DEBUG instance flag, which also drops the debug-utils extension. logs/schedule23.log re-runs the failing capture 12 times on the fixed build.

## Fewer turns for a bot, 27 December

The tools answer in milliseconds (debug build, pic_programmer: `open` 1–3 ms, `do` scripts 7–15 ms). The time and tokens of a bot go to model turns. The last live run (small indicator board) took 51 s, 206,968 tokens and 11 calls; three calls only looked up what Kelvin can do, one trial build was refused because the plan was not sent, and two were separate renders.

- A new bot's first message now has a summary of its copy of the design and the names of the functions that `do` does not already describe (about 200 tokens). A resumed session gets neither again. If the design cannot be opened, the message has the reason.
- It tells the bot to put code, checks, save and picture in one `do`, and to use `preview: true` before the plan is accepted. The refusal says the same.
- The caps in `cargo xtask crew` rose for this: a helper's first message 450 to 600 tokens, a lead's 700 to 1,050 (measured 1,027).

Checked by script, no model: the board of the live run built, routed, labelled, checked, saved and pictured by one `do` in 4.3 s; a `preview: true` trial of it in 1.7 s. The jetson baseboard (1,125 parts) has a summary of 2,956 characters, read in 1.4 s. `cargo xtask crew` 13 of 13; app 418, ax 114, cli 77, plugins 207 passed; `cargo checks` 0 of 10 failed. `files_that_kelvins_own_git_job_writes_are_reloaded_and_never_blamed_on_another_program` failed once with three builds running, then passed four times.

Whether a live model takes fewer turns is measured in the next section.

## Bots that see their tools, and the person's window, 27 December

**The fault.** Codex put Kelvin's tools behind its own tool search, started the prompt before the server had answered, and shortened each tool schema over 5,000 bytes. A Codex bot never saw the script reference of `do` and spent about half its calls on looking up functions. Every Codex launch now waits for the server and shows the tools whole (`CODEX_SHOWS_TOOLS` in `programs/agents.rs`).

**The fixed prompt.** A bot replaces the coding agent's own system prompt instead of adding to it. For a trivial message: Claude 4,086 to 945 tokens; Codex 11,368 to 5,215 without Kelvin's tools, 9,816 with all of them shown. Other launches (terminal, one agent) keep the program's own prompt.

**Live runs**, Codex `gpt-6.3-astra` at low effort, one run for each cell, `~/kelvin-build/041/live27`. Old is `09047d670c`.

| Task | Old: input tokens, calls, time | New |
| --- | --- | --- |
| Which parts make 13 V; show them | 101,119, 3, 21.8 s | 22,998, 1, 14.6 s |
| Change the LED resistors to 2.2k | 247,679, 10, 51.2 s | 47,489, 3, 23.8 s |
| Build a small LED board | 278,092, 11, 64.3 s | 99,135, 7, 50.6 s |
| Add C10 next to U2 and route it | 301,621, 13, 80.5 s | 143,171, 10, 58.3 s |

Together 66 % fewer input tokens, 21 calls instead of 37, 32 % less time. Most input tokens are cached ones. `kicad-cli` on the three changed designs: 0 DRC errors, 0 unrouted, 0 parity, 0 ERC errors; the values and nets are the ones asked for.

**The window.** The lead bot has a tool `app`: find a command, show and mark parts on the person's design, or run a command. Eight commands about appearance, units and settings run at once; each other command becomes an offer above the message box that the person presses. The contract is in `docs/ax/mcp.md`. The wire test checks that no unlisted command runs and that the design stays the same.

**Several parts in one answer.** A view line may name up to six parts (`board U4 R15 R16`); they are framed together and marked in the reply.

Open: one run for each task is a small sample. Claude was measured by prompt size only. Codex before 0.160 may refuse the new settings (read from its settings schemas, not run). Codex still reads the person's own `AGENTS.md`; the bot is told that it is not meant for it. No live bot has chosen `app` by itself yet. Droid and OpenCode launches are unchanged.

## Bots change project settings, 27 December

**The fault.** A bot could draw but not set a net class, a board rule, a custom rule, a kept distance or the page. It failed the routing task of the first comparison for that reason. Lifting the limit alone would have lost those changes: a proposal carried only the drawings, so Accept would have dropped them without a word. The cramped schematics had the same cause: the automatic tidy step changes the paper size, which was refused.

**Now.**
- Bots for layout, schematic, design and the whole project may change project settings. Parts, case, firmware and read jobs may not. The lead of a new, unsaved project may also add sheets, libraries and files to it.
- A proposal carries the settings. `core/task_merge/settings.rs` joins them with the person's: objects by key, net classes and patterns by name, anything else as a question to the person. They land with the drawings in one undo step, and the review names them ("..., and the net classes").
- Two helpers that each add a net class do not clash.
- `do` in a job takes `setup`, `undo`, `expected_rules`, `accept`, `checkpoint`, `key`, `job` and the paging words. It still refuses `path`, `create`, `plugin` and `deliver`. Before, a reply told the bot to send `expected_rules` and the next call refused it.
- A net class that changes no clearance leaves the copper pours alone, unless a custom rule names net classes.
- A script's own error is shown before a plan exists. "Plan first" used to hide it.
- A new project takes the name in "called X" with its underscores, and a title. A whole drawn sheet without texts of its own ends centred on its page.

**Proof.** `cargo xtask crew` case `one`: two helpers each add a class, the person adds a third, accepts, saves and reopens: all three are there; one undo removes only the bots' two. 13 of 13 cases pass.

## Schematics in sections, 27 December

`kelvin.build` now draws a new sheet the way a person would for a review: one framed and titled area for each job of the circuit, the supply pins and their capacitors on one wire, names written along the wires, wires colored by supply voltage and bus, a key for the colors, notes, and a filled title block. A caller may give `sections` and `notes`; without them, designs of 8 parts or more get sections by themselves. The contract is in `docs/ax/mcp.md`.

- `sch_tidy/sections.rs` groups parts and lays out the frames. `layout/bench.rs`, `layout/feeder.rs`, `layout/around.rs` and `layout/flank.rs` draw inside a frame. `hues.rs` picks the colors.
- `sch_tidy/guard.rs` compares nets, ERC findings and stacked symbols before and after. When it refuses, the sheet keeps the plain drawing and the reply says why in `no_sections`.
- Names between frames are local labels, so nets keep names such as `/SDA`.

**A refused save says what to do.** A bot whose change adds an error finding gets the rule and the place, and may accept it with `error:RULE`, as with warnings.

**Proof.** Six test sheets (a sensor board, a motor controller and an RP2040 board, each with given and with automatic sections) draw in frames with 0 ERC errors. A second `tidy_schematic` keeps every net name, frame and note. Full suite: 3,256 tests in 45 programs. `cargo checks`, `cargo xtask words` and `cargo xtask crew` (13 of 13) pass. In a live run the bot placed the via of the comparison that it had failed twice: it saved the exact position with `error:hole_to_hole` and told the person about the 0.05 mm gap.

- Automatic grouping: when a build names no sections, `sch_tidy/titles.rs` groups parts by job and titles each frame from the library part and the rail it makes. Proof: 3,256 tests in 45 programs passed on this change; six sheets drew with 0 ERC errors.

## Whole boards from a brief, 28 December

- `kelvin.help("hardware")` (`crates/ax/src/hardware.md`): rules for protection, supplies, decoupling, crystals, heat, placement and drawing, read before a design starts.
- Auto layout makes the draft of a schematic. The bot looks at it (`look: "sch:U1"`) and moves only what is wrong: `sections: {"Title": {at, wires}}` in `kelvin.build` and `kelvin.tidy_schematic` seats named parts or draws a whole section (`layout/given.rs`, `sketch.rs`).
- A net name lies on its own wire where it fits (`riding_mark`), names between sections are boxed global labels, and a net on two facing pins of one part is not looped around it (`passed_through`).
- Finish: pairs and crystal nets are routed first in front, tracks grow to their class width, each capacitor ground pad gets a via within 1.2 mm, ground vias are stitched every 6 mm. The same build on a board whose copper was removed does all of this again.

**Proof.** `tidy-gate built` 20 of 20 with no overlapping text, `crew` 13 of 13, `cargo checks` 0 of 10 failed.
