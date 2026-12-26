# Lane 026-kicad11-drc: KiCad 11's checks on KiCad 11 files

Branch `026-kicad11-drc`, box `kelvin-f-3`. Gate: `board.kicad11` / `kicad11_rules_note()` (file newer than KiCad 10). KiCad 10 files keep today's checks.

## Done

- DRC: `line_width` (renamed `text_thickness`, also graphic and text box widths), `copper_outside_board`, netclass rule names, off-board text and silk skipped, disabled-layer text skipped, no same-net zone check, zones have no `Layer` property in rules (KiCad 11 keeps it for thieving zones only), silk edge tie by lowest uuid, thermal spoke message names the spoke rule.
- Project schema 4: `min_silk_line_width` and `line_width` read and written; unknown severities kept on save.
- ERC: `empty_label_name`, `empty_power_value`, `wired_implicit_power`.

## Compare against KiCad 11.0.0-rc1 (2026-12-25)

Demos upgraded by KiCad 11 (19 boards with a report). Numbers count difference lines: a finding only one side has. Before is base `c79ecbd003`.

| Rule | Before | After |
| --- | --- | --- |
| boards equal | 6 of 19 | 8 of 19 |
| clearance | 413 | 6 |
| zones_intersect | 13 | 0 |
| text_thickness, text_height | 39 | 0 |
| starved_thermal | 2 | 0 |
| silk_overlap | 115 | 115 |
| silk_over_copper | 55 | 55 |
| length_out_of_range | 46 | 46 |
| footprint_symbol_mismatch and field mismatch | 32 | 32 |
| unconnected_items | 28 | 28 |
| silk_edge_clearance | 8 | 8 |
| solder_mask_bridge | 3 | 3 |
| courtyards_overlap | 2 | 2 |

What the remaining ones are:
- silk_overlap, silk_edge_clearance, length_out_of_range: mostly the same finding with a position, length or edge segment a few nm or one segment apart (extra and missing pairs).
- footprint_symbol_mismatch: "Exclude from simulation" is not read from the footprint; the check already says it is incomplete.
- silk_over_copper, solder_mask_bridge: KiCad 11 rewrote the solder mask provider; not ported.
- unconnected_items, clearance (multichannel): another pair chosen for the same gap.
- courtyards_overlap (cm5): an exclusion KiCad 11 does not apply.

ERC (36 root schematics, the other 79 are subsheets KiCad refuses to run alone): 15 equal before and after. `wired_implicit_power` 18 of 18 (before 0). Open: `no_connect_connected` 14 in KiCad against 5, `bus_to_bus_conflict` 29 against 0 and `hier_label_mismatch` 22 against 0 (probably the bus aliases of the upgraded copies, not proven), footprint and symbol library findings (the Docker oracle has another library setup).

## KiCad 10 unchanged

`cargo xtask drc-compare` and `erc-compare` on KiCad 10 give the same numbers and the same list of differing files as the base build: boards 273 equal, 28 different; ERC 384 equal, 23 different, 14 pointer order.

## Incremental DRC

`incremental_formal_tests` 27 passed, `incremental_tests` 3, `merge::tests` 1. `verify.sh` expects 45 formal tests; the files hold 27 at the base too. The TLA+ models, mutations and sweep were not run: no radius, merge or app code changed.

## Not ported

- KiCad 11's new connectivity engine (ERC) and the rewritten clearance and solder mask providers: only differences seen on real boards are ported.
- The note in `kicad11/mod.rs` still says KiCad 10's rules are used; that file belongs to lane 026-kicad11.

## Oracle on the box

Official KiCad 11.0.0~rc1 packages in Docker image `kicad11`, wrapper `~/k11/bin/kicad-cli`. Run compares with `KELVIN_REF=~/ref11 KELVIN_ORACLE=~/oracle11 KICAD_CLI=~/k11/bin/kicad-cli`.
