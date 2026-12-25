# 024-ax-access

Work Kelvin refused although it can do it safely. Brief: `~/kelvin-build/briefs/024-ax.md`, review: `024-ax-access-review1.md`.

## Done

- Simulation at level `project` (netlist text and the open schematic).
- `kelvin.import`, and `project.import` at level `project`.
- A board without `.kicad_pro` takes settings, saves the project file, and delivers with parity `n/a`.
- Renders show project text variables.
- Review 1: imported folders are merged, lines ending in a backslash are refused, an Altium `.PcbDoc` brings its schematic at level `all`, project text variables change no export.

## Security note: what reaches further than before

| Command | Before | Now | What keeps it inside |
| --- | --- | --- | --- |
| `sim.run`, `kelvin.sim.run` | level `all` | level `project` | `sim/strict.rs`: every line of the exact text that ngspice gets passes an allow list (elements, dot cards, model types, options, simulator commands); it runs in the locked worker |
| `kelvin.import` | new | level `project` | `import_stays_inside`: input, target, symlinks of the same stem and library tables resolve inside the boundary; formats that follow references (gEDA, Altium schematics, LTspice) need `all`; writes go to a staging folder first; an existing file needs `overwrite`; a symlink is never replaced |
| `project.import` | level `all` | level `project` when the same check passes, else `all` | the same |
| plugins with `files.write` + `project.write` / `schematic.read` | as above | as above | the same checks, the plugin's level |

The boundary is the project folder; with no design open it is the working folder, unless that is a filesystem root or the home folder.

Already so before this branch, not changed: `import_schematic` and `import_board` at level `project` follow the references inside gEDA and LTspice inputs.

### Tried against the simulation list

`.control` blocks, `*#` and `ng_script` comments, `.include`/`.lib`/`.inc`, split words over `+` lines, `.exec`, code models `d_source`, `d_process`, `d_cosim`, `filesource`, `table2d`, OSDI `N` elements, `file=` split and spaced, `rawfile`/`sourcepath` options, backquotes, `$VAR`, control characters, a title that is a dot card, trailing backslashes, command chaining and redirection. All refused.

## Proof

- Text variables: gerbers, drill, PDF, SVG, VRML, STEP, IPC-2581, pos, GenCAD, IPC-D-356, DXF and `pcb upgrade --force` on the 8 boards of demos and `qa/data` that have text variables, base 4b1527b015 against this branch. Only differences: the GenCAD input path, the PDF creation date, and random UUIDs of the upgrade (also between two base runs).
- Corpus simulation: 32 outputs the same; the others differ because `.control` and version cards are refused.

## Left

- `test-bar`: `crates/engine` has 1 test more than its line (the `strict.rs` contract test; its sentence is in commit f44431f437). `crates/ax` 134/133 and `agent-text` fail on the base commit too.
- Tests that fail on the base commit too: 9 in `kelvin-ax`, `kelvin-cli`, `kelvin-plugins`; `kelvin.bom/diff/...` vocabulary, `pin.connect` row, `board.arrange gap` unit in `kelvin-engine`.
- A text of the agent tools for `kelvin.import` and the netlist simulation is for the orchestrator to place.
