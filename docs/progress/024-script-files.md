# 024-script-files: scripts run file commands, and one call repeats a circuit

Brief: `~/kelvin-build/briefs/024-script-files.md`. Box: `kelvin-tok2`.

## Done

- Commands that create or read project files run with `kelvin.apply` in a script. Their writes queue in the draft and happen when the script ends; a preview or a failed script writes none. Files must be inside the project folder (`outside::admit`), and need `files.write` or `files.read`. A Review proposal lists the files and writes them on approval. Still refused: simulator, git, download (`runs_outside`), and every query that reads a file argument.
- `table.export_csv`, `board.export_table_csv` stage their file instead of writing it at once.
- `kelvin.repeat` (`crates/plugins/src/repeat.js`): sheet or loose parts, new sheets with the same pins, shared file unless a part differs, renumbering, pin connections, placement and copper through `board.repeat_layout`.
- `sheet.pin_sync` also returns the pin and sheet positions.

## Decisions

- A footprint that differs in a copy is swapped after the layout is copied: KiCad's multichannel match refuses a part with other pads.
- An empty board is left alone. A board with parts gets the new footprints.
- Copper to the rest of the board (connector, supplies) is not copied. The reply gives `unrouted`.
- Sheets that hold sheets are refused.

## Found, not fixed

- `item.move_to_sheet` leaves the moved symbols without instance data for the new sheet; `kelvin.repeat` sets the references itself.

## Proof (kelvin-tok2, perf build, `kelvin do --save`, checked save: ERC, DRC with parity)

| Job | Call | Result |
| --- | --- | --- |
| Four valve channels, routed, one differs | `kelvin.repeat("Tomatoes",{Seedlings:…,Orchids:…,Misters:{…,D401:{value:"SS54"}}})` | saved, ERC 0, DRC 0 errors |
| Eight input stages from loose parts | `kelvin.repeat(["J2","R1","R2","C1","D1"], {Input2…Input8}, {sheet:"Input1"})` | saved, ERC 0, 1.3 KB reply |
| Two more stepper channels, routed | `kelvin.repeat("MotorX",{MotorY:…,MotorZ:…})` + `board.autoroute` | saved, ERC 0, DRC 0 errors, 1.8 KB |
| Stepper copy with other capacitor and footprint | `kelvin.repeat("MotorX",{Extruder:{…,C101:{…},R101:{dnp:true}}})` + `board.autoroute` | saved, ERC 0, DRC 0 errors, 1.5 KB |

Sheets rendered and judged: valve root and Misters, inputs root and Input3, stepper root and Extruder.

## Gates (kelvin-tok2)

- `cargo test -p kelvin-engine --lib`: 3019 passed, 161 ignored. `kelvin-ax`: passed. `kelvin-app` `plugin` 22 passed, `attach` 71 passed.
- `cargo test --profile perf -p kelvin-plugins`: 231 passed; `a_long_drc_stops_at_the_wall_limit` and `a_stepped_run_blocks_nothing_and_can_be_cancelled` time out their own expectation on the fast profile and pass in the dev profile.
- `comments`, `file-size`, `dead-pub`, `dup-fn`, `swallow`, `test-bar`: 0 problems.

## Not verified

- The approval of a proposal with file writes in an attached Review session (no window on a box).
- A new symbol library from a script: previews and checked save refuse with `no_check` as for any file no check covers; the MCP accept path was not run.
