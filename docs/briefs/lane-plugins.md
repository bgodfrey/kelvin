# Lane `plugins`: the IPC API, the `kipy` gate, and the Python package `pcbnew`

Read `lanes.md` first; its rules apply, rule 24 (search before each row) and rule 32 (a lane does not stand still) among them. Build directory: `C:/kelvin-build/target-plugins`. Scratch folder: `C:/kelvin-build/tmp-plugins`. Lane index: `docs/progress/lane-plugins.md`. Tag of a tested head: `ok/plugins`.

The user raised the cap of child agents from seven to eight on 2026-11-21 for this lane. The relay's rulings of 2026-11-21 22:50 and 22:58 give its scope. The user's standing order of the same day: "use the decision that's the best for the user always. best for user best for the product."

## Step 0, before any other command

1. The hook. Make the folder `.claude` in your worktree and copy `C:/kelvin-build/lane-settings.local.json` to `.claude/settings.local.json`. Then test it: run `C:/kelvin-build/tmp-plugins/no-such-folder/kicad-cli.exe --version`. Result A: the call is refused with `Refused by the Kelvin hook`. Result B: the call fails with "no such file". Write the result under `## For the orchestrator`. With result B, type no path of a KiCad program in a shell until the orchestrator answers.
2. Read the hand-over of lane interchange: `docs/progress/lane-interchange.md`, heading `## For the orchestrator`, and `docs/progress/ipc-api.md`.
3. The scope `ipc-api` moves to you from lane interchange with its rows in `docs/parity` (stream `ipc-api`), the crate `crates/api`, the gates `xtask/src/kipy.rs` with `kipy_calls.py`, `kipy_plugin.py` and `xtask/fixtures/kipy/`, and `xtask/src/api.rs` with the folder `xtask/src/api`. Lane interchange keeps the importers and version control and touches these files no more.

## For the orchestrator`.

## Start mode: no build directory (2026-11-21 23:20 to 2026-11-22 00:20; lifted, kept for the record)

Drive C cannot carry one more build directory now. The relay ruled on 2026-11-21 23:18 that the lane starts at once in this mode, because most of the package is Python. While the file `C:/kelvin-build/no-cargo-plugins` exists, these items replace the items of this brief that they contradict:

1. **No cargo command.** In step 0 item 1 copy `C:/kelvin-build/lane-settings-no-cargo.local.json` (not `lane-settings.local.json`) to `.claude/settings.local.json`. Test it with two commands: the `kicad-cli.exe` path of step 0, and `cargo --version`. Both must be refused with `Refused by the Kelvin hook`. Make no folder `C:/kelvin-build/target-plugins`.
2. **The `kelvin` program.** `C:/kelvin-build/plugins-bin/kelvin-b6b665c3.exe` is the program of the green round 80. Run `kelvin api serve` from it (read `xtask/src/kipy.rs` for the way the gate starts the server and reads the socket path and the token; set `KICAD_CLI=D:/KiCad/bin/kicad-cli.exe`, `TMP` and `TEMP`). Do not copy it and do not change the folder. After a green round that changed the server, the orchestrator puts a new file `kelvin-<head>.exe` there and tells you its name; stop your server before you change to it.
3. **The Rust side stays with lane interchange.** Step 0 item 3 waits: touch no Rust file, also not `crates/api/src`, `xtask/src/kipy.rs` and `xtask/src/api.rs`. Scopes 1 and 2 wait with it. Where the server lacks a call that the package needs, write the request into `docs/progress/ipc-api-requests.md`: the method of `pcbnew` that needs it, the exact message (name, fields, types, the answer), and the KiCad source that shows the behaviour. Lane interchange reads that file after each merge and adds the call as a Kelvin extension message.
4. **Your work in this mode:** scope 3 (the package `crates/api/python/pcbnew/`, the coverage table by class in the note of the row) and scope 4 (the choice of the five plugins, with version, sha256 and licence for each). The comparison gate is a Python script, `xtask/fixtures/pcbnew/compare.py`, that a later `xtask` command starts: it takes the path of the `kelvin` program, the path of KiCad's Python wrapper and a board, runs the same calls on both sides, prints one line for each call that differs, and ends with `pcbnew-compare: N calls, n equal, d different, m missing`. Run it with the Python of `C:/kelvin-build/kipy-venv` and write its last line in each report.
5. **The merge.** Tag a head `ok/plugins` when `compare.py` runs to its last line on two corpus boards and no call that was equal before is different now. The orchestrator runs the script on the tagged head.
6. When drive C has 30 GB free, the orchestrator removes the file `C:/kelvin-build/no-cargo-plugins` and tells you. Then the whole brief applies.

## Why

Most KiCad plugins that people use today are written against the old `pcbnew` Python module (SWIG). A user who moves to Kelvin expects them to run. Kelvin has no CPython in its process and no C++ object model, so the route is not an embedded interpreter. The route: a Python package named `pcbnew` that gives the old module's classes and functions and does its work through Kelvin's IPC API, in the Python process that the plugin manager starts.

## Scopes, in order

1. **The `kipy` gate.** `cargo xtask kipy` must give `kipy gate: 143 calls, 137 passed, 6 known, 0 failed (kicad-python 0.8.0, 2 boards)` on your head. Then make each of the 6 `known` calls a row remainder with its cause and a size, and close what the server can close. A `known` failure is open work, not a pass.
2. **The open rows of stream `ipc-api`**: `InteractiveMoveItems`, `RunAction`, Refresh Plugins, Open Plugin Directory, Scripting Console, Plugin settings, and the 2 boards that still fail the full `api-compare` (`issue24649`, `royalblue54L_feather`).
3. **The package `pcbnew`** (the XL row `Python scripting: embedded interpreter, pcbnew module ...`; set its status to `in progress` and rewrite its note: the deferral of 2026-11-21 is withdrawn).
   a. Place: `crates/api/python/pcbnew/` (pure Python; it imports `kipy` or speaks the API protocol itself: decide and record). No Rust code imports it. The plugin manager puts the folder on the module path of the Python process that it starts for a legacy action plugin.
   b. The oracle is true: KiCad's own Python in the install (`bin/python.exe` under `crate::kicad_cli::install()`) has the real module. The gate `cargo xtask pcbnew-compare-api` (choose the name; `xtask/src/generators.rs` already starts KiCad's Python for `pcbnew_lengths`: use the same way and move the shared part into `xtask/src/kicad_cli.rs`) runs one script in KiCad's Python and the same script with Kelvin's package against `kelvin api serve`, on a copy of a corpus board in the scratch folder, and compares the results value by value.
   c. Order of work: the board read calls first (`LoadBoard`, `GetBoard`, `BOARD` getters, footprints, pads, tracks, vias, zones, nets, layers, text, `VECTOR2I`, `EDA_ANGLE`, the unit helpers `FromMM`, `ToMM`); then the edit calls (`Add`, `Remove`, setters, `SaveBoard`, `Refresh`); then the action plugin registration (`ActionPlugin`, `defaults`, `Run`, `register`, the plugin folder scan, the footprint wizard base class); then the plot and export classes (`PLOT_CONTROLLER`, `EXCELLON_WRITER`, `GERBER_WRITER` and the others). KiCad's QA `qa/tests/pcbnewswig/test_00*.py` shows which calls matter first.
   d. The note of the row lists the coverage by class: methods that equal KiCad, methods that differ (with the difference), methods not yet present.
   e. A call that the IPC API cannot serve needs a new API call in `crates/api`: add it as a Kelvin extension message, never by a change of KiCad's own messages.
4. **Acceptance beyond the class gate: the most used plugins run unchanged.** Name five plugins from the package list that `pcm-live` fetched, by download rank if the list has it. Fetch each once, pinned by version and sha256, as a test tool under the conditions of rule 30 g (not shipped, not imported by Kelvin code, licence recorded in the gate's note, kept outside the scratch folder, no network when the copy exists). Run each on a corpus board with Kelvin's package and, where the plugin can run headless, in KiCad's Python, and compare the board or the files that result. A plugin that needs a wx window: write what it needs. Do not fake a pass.
5. The size of the `pcbnew` row stays XL, and the row is open until the gate closes it (rule 14: mark it, the orchestrator confirms).

## Machine rules that matter most for this lane

- KiCad's Python loads KiCad's settings. Start it in a shell only through `C:/kelvin-build/kpy <arguments>` (Bash) or `C:/kelvin-build/kpy.cmd` (PowerShell), which set Kelvin's private settings and cache folders; the hook refuses `D:/KiCad/bin/python.exe`. Then run `sh C:/kelvin-build/user-files-check`. In code, start it only from `xtask/src/kicad_cli.rs`, with the same two variables (rule 29).
- Never run KiCad's Python or `kicad-cli` on a file inside `D:/kelvin/ref`: copy the project to your scratch folder first, and run with a timeout.
- Python for Kelvin's side: the pinned environment `C:/kelvin-build/kipy-venv` (rule 30 g). A new package enters `xtask/fixtures/kipy/requirements.txt` with its sha256, or it does not enter.
- No scene and no test reaches the network (rule 30). The logon session is a boundary: no window, no route into another session; a wx plugin is not run by a trick (rule 31).
- Drive C: no cargo command under the floor of the build guard; the hook refuses it. Under 20 GB at most two lanes build the engine at one time (rule 27). Keep `C:/kelvin-build/target-plugins` inside the budget of rule 6 and report its size after your first build under `## For the orchestrator`.
- One cargo, `kicad-cli` or KiCad Python process at a time.

## Reports

`docs/progress/lane-plugins.md`, headings `## Reports` (newest first) and `## For the orchestrator`, as rule 17 says. The first report states: the result of the hook test, the model that your session runs on, the head that you started from, and the size of the build directory after the first build.

## Scope move of 2026-11-22 20:21

The stream `app-events` is yours (24 open rows from lane shell's `app-wire`): the internal events, the zoom actions of the plot area, Undo and Redo Last Zoom, Click, Double-click, Select Columns, Edit Grids, Search, the kiway architecture, cross-probing.

## Scope move of 2026-11-23 03:55

To lane schematic (`sch-extra`): Click and Double-click for a running tool, Cross-probing with the pin and the pad as the target, `eeschema.InteractiveSelection.SyncSelection`, and the seven IPC API commands `InjectDrcError`, `InteractiveMoveItems`, `RunAction`, `FlipItems`, `HitTest`, `SaveCopyOfDocument`, `SaveSelectionToString`. To lane views (`views-extra`): Search.

## Scope move of 2026-11-23 05:55

To lane board (`board-extra`): `common.Control.activatePointEditor` and the `pcbnew` package edit calls. To lane output (`board-plot`): the `pcbnew` package plot and export classes.

## Scope move of 2026-11-23 07:30

To lane interchange (`ix-extra`): the IPC API route of Python scripting, the plugin runner of the IPC route and Refresh Plugins. You keep the `pcbnew` package rows, the Scripting Console and Set Language.

## Scope move of 2026-11-23 08:00

To lane shell (`ui-palette`): the Scripting Console and Set Language. You keep the `pcbnew` package rows.

## Scope move of 2026-11-23 09:50

To lane checks (`checks-extra`): the `pcbnew` package board read calls. You keep the other SWIG classes and functions and the five plugins that run unchanged.

## Scope move of 2026-11-23 16:58

Work order of the relay, 2026-11-23 16:50 and 16:54 (the user: "ok hmu as soon as its 100"; "i want to make sure 100% means like fully 100% is done"). 100 % means: every row is `done`; no row has an `unverified: ` note (its full gate ran on the whole corpus and passed, or its interactive test ran); the row list is complete against KiCad's own lists. Order of work in a lane: feature rows, then the set-aside rows (speed rows, database drivers, the 5 zone fills as an exact port, the Board painter layer), then the `unverified: ` list. The one exception: a Space mouse row closes with `unverified: no 3Dconnexion device`. No route round the session boundary (rule 31). Yours: the five plugins, the SWIG classes, then the list check of the Python API.

## Scope move of 2026-11-23 18:33

The user raised the cap of child agents from eight to ten on 2026-11-23 (the user's words: "can you make sure it is working as much as possible bro. like you can raise it to about 2 more lanes. so 10 lanes. i want it done ASAP"). At most ten child agents run at one time; never an eleventh. Lane `pyapi` (new) takes five of your rows (stream `py-extra`): Python scripting: pcbnew package, `CONNECTIVITY_DATA`, `CN_DISJOINT_NET_ENTRY`, `PLOTTER` and `UTILS_STEP_MODE; Python scripting: pcbnew package, `SHAPE_ARC`, `SHAPE_LINE_CHAIN_BASE`, `SHAPE_SIMPLE` and the missing members; Python scripting: pcbnew package, the missing members of `FOOTPRINT` (101), `PAD` (109), `PADSTACK` (79), `PCB; Python scripting: pcbnew package, the missing members of `ZONE` (82), `ZONE_SETTINGS` (23), `ZONE_FILLER` (1),; Python scripting: pcbnew package, the missing members of `EDA_SHAPE` (52), `EDA_TEXT` (34), `PCB_SHAPE` (12), . You keep the other rows of `ipc-api`. Build no class or member of those five rows.

## Scope move of 2026-11-23 20:02

The row "the missing members of `BOARD` (125)" went to the new lane pyapi3. Do not work on it. Yours stay: the five plugins, the other SWIG classes, the four not started rows of functions and classes, `i18n`, `app-events`.
