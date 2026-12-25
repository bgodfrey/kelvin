# 023-test-cull

Goal: every test earns its place (AGENTS.md, Verification). No product behaviour changes.

## Batch 1 ready

Commit: `66a903c35185b2feb3950c65d1aa54abf2654aa8` (checks green; merge this one)

| Area | Main 2181a3621b | Batch 1 | Main reason for deletions |
| --- | --- | --- | --- |
| api | 68 | 66 | second proofs of one query or action |
| app | 1669 | 697 | dialog, layout, menu and tool walk-throughs, wording, settings round trips |
| ax | 304 | 142 | help and report wording, second proofs of one gate or export |
| cli | 226 | 137 | help text, second proofs of one session or recovery contract |
| engine | 3680 | 3616 | second proofs of one rule in updater, zone filler and commands |
| launcher | 28 | 27 | second proof |
| plugins | 470 | 245 | report budgets, wording, happy paths behind a stronger test |
| render | 127 | 124 | second proofs |
| xtask | 149 | 149 | none; the three removed tests are restored |
| total | 6721 | 5203 | as `cargo xtask test-bar` counts, ignored tests included |

### Verdicts by group

- App, tools and dialogs: gone. Each walked through a tool or dialog whose engine command is tested, or set a value and read it back.
- App, layout, menu, wording, theme numbers: gone. AGENTS.md lists these kinds; `cargo xtask theme-check` covers the source scans.
- App, preferences and settings round trips: gone, except the reported bug pins (issue_23) and loading of old settings.
- App, saving, autosave, recovery, save-as, migration, consent, permission, fab forms: stayed.
- App, speed measuring tools (interactive_bench, the generators in edit_counts_tests and export_frame_tests, the_parts_of_a_drag_frame_on_jetson, the chooser timing test): stayed, on the orchestrator's order.
- App, Board Setup length fields: 2 of 16 kept in `setup/fields.rs`. A mistyped length must be an error and not zero.
- Plugins, ax, cli: one proof for each behaviour. Sandbox, trust, permission, receipt, delivery and recovery tests stayed.
- Engine, updater: restored the download, unpack, key, lock, start and user-file tests after review.
- Engine, teardrops: every test that docs/deviations.md names in the two teardrop files stayed. T-junction fillets are Kelvin's own, KiCad cannot check them, and they go into the factory files.
- Engine, price cliffs: the nine price-limit tests are one table test.
- Engine, zone filler (14 tests): `cargo xtask zones-compare` covers each board with a zone; see "Zone boards".
- xtask: restored the ngspice packaging, release version and allow-list tests.

### Dialog tests of the output writers

| Deleted dialog test | Gate that compares the written file |
| --- | --- |
| drill and position files | `cargo xtask fab-export-compare` (drill, pos) |
| schematic BOM | `cargo xtask cli-jobs-compare` (sch export bom) |
| Specctra DSN | `cargo xtask specctra-compare` |
| IPC-2581 and ODB++ | `cargo xtask fab-export-compare` (ipc2581, odb) |

Kept, with no gate: IPC-D-356, report, footprint association, PCB BOM, the GenCAD replace confirmation.

### Zone boards

`cargo xtask zones-compare` takes every `kicad_pcb` file of the corpus that contains `(zone` (`zone_boards()` in `xtask/src/zones.rs`) and compares Kelvin's fill with KiCad's. All 14 boards of the deleted tests are in `qa/data/pcbnew` and each contains a zone: issue18, issue2568, issue3812, issue5102, issue5313, issue5320, issue5567, issue5830, issue6039, issue6260, issue6284, issue7086, issue14294, fill_bad.

### Files that lost all their tests

142 files, 312 tests, after the restores (file name, tests it had). I read the test names of each. All are app screen, tool, view or settings tests, plus three second proofs elsewhere: `cli/src/replay/motor.rs` (one end-to-end run), `engine/src/ax/spatial.rs` and `ax/tests/spatial.rs` (text view layout), `render/src/pcb/color.rs` (one palette ink). The one group that guarded user data was the Board Setup length tests, and two of them are restored in `setup/fields.rs`. The wipe by a keep-list line with no names, in the plugins, ax and cli list, was caught before its commit and those 22 files were restored and pruned by test name.

- `app/src/`: smoke 1
- `app/src/calculator/panels/`: regulators 1
- `app/src/canvas/`: auto_pan_tests 3
- `app/src/destination_dialog/`: tests 2
- `app/src/dialogs/sch/`: assign_netclass 1
- `app/src/drawing_sheet_editor/`: tests 1
- `app/src/gerbview/`: export 1
- `app/src/preferences/`: adapter 1, eeschema_tests 6, toolbar_tests 1
- `app/src/project_manager/`: welcome 1
- `app/src/report_dialog/`: mod 1
- `app/src/setup/`: defaults 1, formatting 1, hatch 1, mask_paste 1, net_classes 1, profiles 1, rules 1, rules_complete 2, sch_annotation 1, sch_formatting 1, stackup 1, tuning 1
- `app/src/shell/`: board_display_tests 2, chrome 2, chrome_feel_tests 3, command_repairs_tests 15, confirm_html 1, contrast_tests 1, dialog_origin_tests 1, dialog_shell 2, dock 1, edit_key_tests 1, editing_options_tests 5, explain 1, footprint_library_tests 2, footprint_offer 1, fp_fields_tests 2, groups 2, hierarchy 1, home 1, kicad_action_tests 5, layer_switch_tests 1, layer_view_tests 2, layout_tests 30, mode_chip 1, model 2, mouse_drag_tests 5, names 1, net_color_tests 1, net_name 1, number_step 1, os_open 1, palette_rank_tests 5, pin_alternates_tests 1, rail 4, ratsnest 3, reorderable 1, route_autoroute_tests 9, route_drag_tests 1, sch_highlight_tests 5, search_pane_tests 5, select_hold_tests 8, settings_events_tests 2, sheet_sync_tests 3, sheet_zoom_tests 1, stackup_tests 1, surface_tests 3, symbol_keys_tests 1, symbol_menu_tests 1, sync_selection_tests 4, tools_answer_tests 1, track_layer_tests 1, tuning_move_tests 2, unconnected_tests 1, update_pcb_tests 1, view_action_tests 3, view_events_tests 2, work_like_tests 6
- `app/src/shell/agentbar/`: save 1
- `app/src/shell/checks/`: inspect_tests 3, measure 1, price_cliffs 2
- `app/src/shell/dialog_tests/`: frame_tests 6, lifecycle 1
- `app/src/shell/ghost_diff/`: fields 2
- `app/src/shell/inspector/`: choose 1, color 1, gate 3, navigator 2
- `app/src/shell/palette/`: fab_report 1, form_export 1, form_report 2
- `app/src/shell/palette/menu/sch_tools/`: tests 4
- `app/src/shell/palette/menubar/`: gerber_menu_tests 1
- `app/src/shell/pcb/`: tables 1
- `app/src/shell/tools/`: autoroute_options 1, autostart 3, board_prune 1, courtyard 1, draw_dimension 1, footprint_place 1, hint 2, inspect_pick 1, measure 1, microwave_line 1, microwave_tests 3, net_collision 1, offset_tests 3, probe 1, rotate_card 1, rubber_tests 1, sheet_sub_tests 5, snap_cache_tests 1, symbol_draw 1, symbol_text_tests 2, via_net_card 1
- `app/src/shell/tools/route/`: settings_tests 2
- `app/src/shell/tools/route_hud/`: place_tests 2
- `app/src/shell/tools/select/`: tests 7
- `app/src/shell/whats_new/`: tests_card 5
- `app/src/shell/workspace/`: split_memory 1
- `app/src/simulator/`: complete 1, format 1, readout 1, view 1
- `app/src/syntax_help/`: view 1
- `app/src/theme/`: ink_tests 1, motion 1
- `app/src/viewer3d/`: appearance 2, export_dialog 2, navlib 5, parts 1, raytrace 1, spnav 1, stage 1, stand_ins 1
- `cli/src/replay/`: motor 1
- `engine/src/ax/`: spatial 2
- `engine/src/ax/tests/`: spatial 1
- `render/src/pcb/`: color 1

### The theme scan

`xtask/src/theme_scan.rs` reads a source file only up to its first `#[cfg(test)]`. Removing an unused test-only item moved that point down and exposed production code that had never been scanned (two scroll regions with no edge fade, muted values over the budget). I put the first such item of 12 files back as it is on main, so the scan reads what it read before. The scan has the fault, not this branch: those 12 items are unused test code, and the exposed places are real findings for a later fix.

`cargo check --workspace --all-targets` and test-bar, file-size, dup-fn, dead-pub, swallow, comments and theme-check returned 0 on 2026-12-23.

### Not checked

No whole suite ran on batch 1: the orchestrator runs the full round on the merged result. Two suite runs before the later commits had one app failure (`a_new_conversation_does_not_reuse_the_warm_agent`, Windows file in use) and one CLI failure (`dsl_lines_set_a_class_route_widen_and_rip_up_in_one_call_each`, deleted since).

## Batch 2 ready (engine only)

The orchestrator limited batch 2 to `crates/engine`; a second agent has the other crates. The branch merged 06745af513 first (6974a2029d).

Engine tests: 3618 to 3290 (328 removed). Each commit after the merge has one verdict line for its groups.

| Commit | Area |
| --- | --- |
| f2b0812509 | routing |
| 51e90e7469 | board, footprint, symbol and setup commands |
| 68517ad214 | core editing |
| dc72df8ec8 | agent surface (`engine/src/ax`) |
| 9c89650c4f | version control, cache, HTTP library, properties, simulator |
| 2739a80bf0 | board and schematic commands |
| 6748870dc7 | settings, small modules, geometry |
| 47d56ea63d | importers, export, tests inside source files |
| 6cf26729e4 | restores the two tests that `docs/deviations.md` names |
| 8a7cbd02f4 | router and importer defaults |

One removal in product code: `unregister_saver` of `vcs/history_savers.rs` (9c89650c4f). Only the deleted test called it.

Not culled: the updater tests, sandbox and limit tests, release tests, TLA+ replay tests, KiCad QA ports whose cases differ from each other.

No removed test hid a behaviour that does not work, as far as batch 2 saw.

Checks on Linux (kelvin-4): `cargo check --workspace --all-targets`, test-bar, file-size, dup-fn, dead-pub, swallow, comments, theme-check: 0 problems. No whole suite ran; the orchestrator runs it after the merge.

The PC ran `cargo check --workspace --all-targets` on the merged branch: it failed with three errors in Windows-only test code (`ACCESS` and `EXCEL` of `database/tests_odbc_files.rs`, the `PlatformSecretBackend` import of `oauth/tests.rs`), all removed by f2b0812509 as unused on Linux. They are restored, and the PC check returns 0.
