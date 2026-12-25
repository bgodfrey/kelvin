# Kelvin

Kelvin is a working name. It is an agent-native PCB design tool in Rust: a full port of KiCad 10 with a new command core, a wgpu renderer, and a Rune UI. Licence: GPL-3.0-or-later.

Read `docs/plans/2026-11-16-agent-native-eda.md` for the architecture. Read `progress.md` for the state. Read `docs/handoff.md` if you take over as orchestrator.

## Layout

| Path | Owns | May import |
| --- | --- | --- |
| `crates/engine` | S-expression layer, design model, geometry, fonts, project files, commands, checks | no GPU crate, no Rune; `kelvin-launcher` |
| `crates/render` | wgpu scene, pipelines, camera, PNG output | `kelvin-engine`, wgpu |
| `crates/app` | Rune shell, canvas host, panels, theme | everything |
| `crates/ax` | the library behind the `kelvin` commands and the agent tools: AX tool surface, code mode, the job commands (`cli::execute`), exports; shared by the binary, the app, and `xtask` | `kelvin-engine`, `kelvin-render`, `kelvin-plugins`, `kelvin-api` |
| `crates/cli` | the `kelvin` binary: `main`, MCP server and sessions | `kelvin-ax`, `kelvin-engine`, `kelvin-render` |
| `crates/plugins` | the JavaScript plugin host: sandbox, permissions, trust list, plugin exports | `kelvin-engine`, `kelvin-render` |
| `crates/launcher` | the install folder's launcher and its folder layout (`app-<version>`, `state/`): standard library only, never changes with a release unless it must | nothing |
| `crates/api` | KiCad's IPC API and Python action plugins: manifests, server, the Python bridge | `kelvin-engine` |
| `xtask` | corpus harness, KiCad oracle, agent benchmark | `kelvin-engine`, `kelvin-ax`, `kelvin-api`, `kelvin-launcher` |

## This machine

- Builds go under `C:/kelvin-build/target-<stream>` since 2026-11-17 19:08: drive D is a hard disk and drive C is an NVMe disk. Keep 20 GB free on drive C (the user's decision of 2026-11-20, "ok sure do 20 gb"; it replaces the 40 GB of 2026-11-17; the page file is fixed at 64 GB). Start no build under 21 GB free. **Temporary floor since 2026-11-21 14:50: 10 GB** (the user's words: "its fine it can continue till 10 gb, since it will be cleared soon"; the user's other project holds model files on drive C for a time). Until the relay says that the files are cleared, start no build under 11 GB free; the build guard (rule 27 of `docs/briefs/lanes.md`) enforces it. The relay lifted its limit of two engine builds at one time on drive C on 2026-11-23 19:50: drive D is the slow disk of the machine, and every lane builds on drive C since then. After that the floor is 20 GB again; the user lowered it to 15 GB on 2026-12-08 ("can i lower floor on C to 15 if it helps?") and to 10 GB at 14:20 the same day (answer to the orchestrator's question, when every lane builds on drive C). When drive C stays under the floor for 30 minutes, a build may use `D:/kelvin/build/target-<stream>` (rule 33 of `docs/briefs/lanes.md`, the relay's ruling of 2026-11-21 23:48: floor 60 GB free on drive D, lowered to 25 GB by the user on 2026-12-01 ("D yes") while the user's other project holds space there, two builds there at one time; measured: cold build 421 s, edit loop 55 s). References, oracle output, and snapshots stay under `D:/kelvin`.
- KiCad 10.0.8 source: `D:/kelvin/ref/kicad`. Rune source at the pinned rev: `D:/kelvin/ref/rune`.
- `kicad-cli`: `D:/KiCad/bin/kicad-cli.exe`. The env var `KICAD_CLI` is not set on this machine. The engine finds KiCad's stock libraries through it: set `KICAD_CLI=D:/KiCad/bin/kicad-cli.exe` on every command that runs the engine, the app, or a gate.
- The KiCad install is partial: the installer was stopped while it extracted 3D models. Programs, symbols, footprints, and templates are complete. The 3D model folders after `Transformer_THT` are missing, and Windows has no uninstall entry. The installer is at `D:/kelvin/dl/kicad-10.0.8-x86_64.exe`. Re-run it (`/S /D=D:\KiCad`) only when no stream uses `kicad-cli`, and before any work that needs 3D models.
- Each stream has its own scratch folder on drive C since 2026-11-20: `C:/kelvin-build/tmp-<stream>` (the orchestrator: `C:/kelvin-build/tmp-dev`). Set `TMP` and `TEMP` to it on every command that writes temporary files (cargo, `kicad-cli`, tests, the app). The owner empties the folder at the start of each slice, when no process of the stream runs, and keeps it under 500 MB. Give a headless browser a profile directory in that folder and delete it after the run. `D:/kelvin/tmp` is the old scratch folder on the hard disk: write nothing new there.
- `kicad-cli` saves `kicad_common.json` in its settings folder at each exit. Every `kicad-cli` call uses Kelvin's private settings folder `C:/kelvin-build/kicad-config` (a copy of the user's settings, made on 2026-11-20), never the user's `%APPDATA%/kicad`. `cargo xtask` sets `KICAD_CONFIG_HOME` for the processes that it starts (`KELVIN_KICAD_CONFIG` in `.cargo/config.toml`). Make each direct call through the wrapper `C:/kelvin-build/kcli` (Bash) or `C:/kelvin-build/kcli.cmd` (PowerShell), which sets `KICAD_CONFIG_HOME=C:/kelvin-build/kicad-config` and `KICAD_CACHE_HOME=C:/kelvin-build/kicad-cache` (KiCad's cache is private too, never the user's `%LOCALAPPDATA%/kicad`; `xtask` sets both); never type the path of `kicad-cli.exe` in a shell, also not for `version`. In code, `crate::kicad_cli::command()` of `xtask/src/kicad_cli.rs` is the only place that starts `kicad-cli`, and `cargo xtask kicad-cli-check` (a merge-gate check) fails on every other place that names the program (rule 29 of `docs/briefs/lanes.md`). After each direct call through a wrapper, run `sh C:/kelvin-build/user-files-check`: it fails when the write time of the user's `kicad.json` or `kicad_common.json` changed. Do not set the variable on a cargo command or on the app: Kelvin's own settings code reads it too.
- Memory is the tight resource. The page file is on drive C and cannot grow. The repository sets 8 cargo jobs (`.cargo/config.toml`); pass no `-j` option. Run one cargo or `kicad-cli` process at a time per stream. One exception since 2026-11-22 (rule 36 of `docs/briefs/lanes.md`): a long oracle gate runs from a copy of the gate program (`C:/kelvin-build/lane-gate.sh`), and the lane's edit loop goes on beside it. A stream whose process dies with exit code 3221226505 ran out of commit memory; its worktree is intact. Stop only a process that you started, by its process id, never by its name: other streams and the user run `cargo` and `rustc` too.
- Each parallel stream sets its own build directory in every cargo command: `CARGO_TARGET_DIR=C:/kelvin-build/target-<stream>`. All builds use the debug profile with incremental compilation since 2026-11-20 (measured: an engine edit reaches a test result in 35 to 52 s; in the release profile it took 15 minutes); the release profile is not used for the loop. Rule 6 of `docs/briefs/lanes.md` has the four loop commands (`cargo te`, `cargo xtask`, `cargo build --bin kelvin-app`, `cargo test -p kelvin-app`), the package selections that keep one engine build, and the disk budget for each build directory. A shared build directory makes streams overwrite each other's binaries. A cargo command without `CARGO_TARGET_DIR` fails at once since 2026-11-20 22:20: the default `target-dir` of `.cargo/config.toml` points below a file (`C:/kelvin-build/SET-CARGO_TARGET_DIR-lanes-rule-6`), on purpose.
- An agent process runs in a logon session that is not the user's desktop (session 0, a network logon). That limit is a boundary, not an obstacle (the relay's rule of 2026-11-21, rule 31 of `docs/briefs/lanes.md`). No scheduled task, service, `runas`, `psexec` or other route into another session. No window on the user's desktop, also not off-screen. No change to the system's configuration. If work needs the desktop session (a window, a web view, the Credential Manager), write an `#[ignore]` test and report it: the user runs it from `C:/kelvin-build/run-interactive-tests.cmd`.
- Do not walk `D:/kelvin/tmp` with `du`, `find` or `ls -l`: it holds about 73,000 old entries on the hard disk, and such a walk slows every process that reads drive D.
- Never run `kicad-cli` on a file inside `D:/kelvin/ref`. Copy the project directory to your scratch folder first, and run with a timeout. Two KiCad processes that open the same project wait on its lock file forever, and KiCad writes files next to the design.
- Git on this machine converts line endings. `.gitattributes` forces LF. Keep it.

## Porting rules

- A port translates the named KiCad source file. It keeps KiCad's behaviour exactly, including rounding and ordering. It keeps KiCad's names for functions and fields where Rust allows, in snake_case, so that a later diff against upstream stays readable.
- The first line of each ported file names its source: `// Port of KiCad 10.0.8 <path>.`
- Do not invent behaviour. If KiCad's code is unclear, read more of it.
- A deviation from KiCad is allowed only where KiCad's behaviour loses or corrupts the user's work, crashes, or cannot exist outside KiCad's own program (the relay's ruling of 2026-11-22). No file that Kelvin writes, and no number or order in an output, may differ because of it. Each deviation has an entry in `docs/deviations.md`, written in the same commit as the code; the orchestrator decides a new one (rule 37 of `docs/briefs/lanes.md`). A place that is not in that file is an exact port, with KiCad's faults.
- Do not link or call KiCad code. The only runtime contact with KiCad is `kicad-cli` inside `xtask`, as a test oracle.

## Code rules

- Coordinates are integers in KiCad internal units: 1 nm in board files, 100 nm in schematic and symbol files. Use `geom::V2`.
- Items are plain structs with public fields. Variants are enums. No trait objects for model items, no `Rc<RefCell<_>>`, no global state.
- Parse at the boundary into typed values. Internal code receives trusted types.
- No comments, except the port line, licence text, and a note on behaviour that an external format forces. Names carry the meaning. This includes doc comments (`///`, `//!`): a function does not name its KiCad source in a comment. The port line and the licence text of a ported library stand at the top of the file, in one run of `//` lines that starts with `// Port of `. A note on forced behaviour starts with `// Forced by <who>: `. `cargo xtask comments` fails on every other comment in Kelvin's own Rust code (`vendor/` is not checked), and `cargo xtask comments strip` removes them. The merge gate runs the check.
- No abstraction with one implementation. No option that nothing sets. No code for a case that no file or test shows.
- Errors: return `Result` with a typed error at file and command boundaries. Panic only on a broken internal invariant.
- New dependency: add it only if the standard library and the present dependencies cannot do the job in a few lines. It must be GPL-3-compatible.
- Keep a Rust file under 1,000 lines where the source allows a clean split.
- Five merge-gate checks keep each class of slop at zero: `cargo xtask test-bar` (tests at the bar, and no more of them than `test-count.txt` allows), `dead-pub` (unused pub items), `file-size` (files over 1,000 lines), `dup-fn` (copied function bodies) and `swallow` (dropped errors); the allow lists in `xtask/checks/` may only shrink. Beside them run two PC gates: `cargo xtask theme-check` (the app theme source scans, formerly tests of kelvin-app) and `cargo xtask font-oracle` (the font oracle, formerly an engine test run by `cargo ti`).

## Prototype mode (since 2026-11-22, until the polish phase)

The user's order of 2026-11-22: "it should all still make working code but like extra stupid baggage can be removed". Working code stays, baggage goes. This section wins where it conflicts with the sections below it and with `docs/briefs/lanes.md` (rule 40 there has the detail).

- The lanes build features, in the order of `python C:/kelvin-build/next-rows.py <lane>`, largest user-visible feature first.
- A row is `done` when the feature works: the lane ran it and saw the correct result, and where the row has a KiCad oracle, the lane's gate passes on the files that the feature touches. A row needs no test of its own; a test is added only under the bar of the section "Verification". A row that only compiles is not `done`. L and XL rows close the same way.
- A row whose gate ran on a sample and not on the whole corpus has a note that starts with `unverified: `. The polish phase starts from that list.
- No round, no `dev-next`, no tags. The orchestrator merges each lane head into `main` when it has new commits. The only condition is `cargo check --workspace --all-targets`. The orchestrator runs the test suite on `main` in its free slot; a failing test is the first task of its lane, before new rows.
- Moved to the polish and release phase: the full oracle gates on the whole corpus, look-backs, second comparisons, frame times, snapshot verdict lists, long reports, new rules.
- The porting rules and the safety rules stay: the user's files, the session boundary, the network rule, the disk floor, at most fifteen child agents on `claude-sonnet-5-6`.
- The user's goal since 2026-11-23 16:49 ("ok hmu as soon as its 100"; "i want to make sure 100% means like fully 100% is done"): 100 % means that every row is `done`, that no row has an `unverified: ` note (its full gate ran on the whole corpus and passed, or its interactive test ran), and that the row list is complete against KiCad's own lists. The order of work in a lane (the relay's ruling): feature rows, then the rows that were set aside (the speed rows, the database drivers, the 5 zone fills as an exact port, the Board painter layer), then the `unverified: ` list. This order wins over the line "Moved to the polish and release phase" above for those rows and gates. One exception: a Space mouse row closes with `unverified: no 3Dconnexion device` (KiCad's navlib code is ported, the 3Dconnexion library loads at run time when it is present, a stand-in library tests it).

## Interface work

Before changing a Kelvin screen, canvas, gesture, shortcut, animation or UI copy, read [the design bar](docs/design-bar.md) and open the closest reference in its editor section. The [implementation plan](docs/plans/2026-12-14-editor-ux.md) maps the approved direction to code, migration and proof. It replaces the older layout and motion examples.

- Start with the user's next action. Keep editing tools in fixed positions at the bottom of the focused canvas, selection details with the navigator, and Checks on the right. Show measurements and proposed edits on the affected geometry. Keep review authority visible.
- Use the existing command, keymap and theme. Before adding a persistent control or sentence, identify the frequent decision it helps with. Put the rest in context, with a keyboard path and an accessible name.
- Verify the interaction as well as the picture. Replay the same task before and after, grade the affected states using [screen grades](docs/screen-grades.md), and record the images, input method, observed result and any untested path. A generated concept is a reference. Only a running build can prove behavior.

## Verification

Four gates replace a broad unit-test suite. A test is code that must earn its place (the user's order of 2026-12-08, after a sample of the suite showed 30 % of its 6,220 tests, and 60 % of the app's, proved nothing: "if the test stays, it really proves its purpose").

A test stays only when it does one of these, and its name says which:
- pins a bug that happened: its commit or the commit it guards names the failure;
- checks logic that no gate reaches against an expectation that does not come from the code under test: a hand-computed value, a value from KiCad's source or output, or a property over many inputs;
- guards a contract that no gate checks: the user's files (no loss, no false "saved"), a file format case outside the corpus, the MCP, CLI or plugin API, a sandbox limit.

**Decide before you write.** The default for a change is no new test (the user's order of 2026-12-23: a test's "value is first deeply considered and only then added"). Before writing one, do these in order and stop at the first that settles it:

1. Name the fault in one sentence: "without this test, <this fault> reaches a user and nothing else catches it". No such sentence, no test.
2. Search for the test or gate that already fails for that fault. If one does, add nothing. If one nearly does, add a case to it.
3. Weigh its cost: the smallest fixture that shows the fault, no wait on a timer, no large corpus board, no second proof of the same behaviour.

Put the sentence from step 1 in the commit message, one for each new test. A test that has lost its value is deleted by whoever finds it, without asking; only the last test of a contract in the list above needs a one-line break first, to show that another test catches it.

The number of tests in each crate may not grow: `cargo xtask test-bar` fails when a count differs from its line in `xtask/checks/test-count.txt`. A new test takes the place of a weaker one, and a deletion lowers the line. Only the orchestrator raises a line, at the merge, for a test whose sentence holds.

Before a test is committed, its author breaks the behaviour it names (one changed line in the code under test) and sees it fail, then restores the code. A test that still passes is deleted or rewritten.

No test of these kinds: one that restates the code (a setter then its getter, a constant against itself, a list against the list it was built from); one whose asserts would pass if the function under test returned nothing useful (only `is_some`, `!is_empty`, `contains` of a word, no panic); one that repeats a gate on corpus files; one that drives a dialog or button and checks the state that its handler sets when the engine command behind it is tested; one written to close a row or to fill an audit list.

1. `cargo xtask roundtrip`: every corpus file that KiCad 10 wrote must re-save byte-identical. A file in an older format must equal what `kicad-cli ... upgrade` writes.
2. `cargo xtask oracle <kind>`: engine output must equal `kicad-cli` output on the corpus.
3. Fab output gets a second, independent comparison.
4. UI and render changes: write a PNG with `--snap`, open it, and judge it by eye.

The release tests (`#[ignore = "release: ..."]`) run before each release with `cargo xtask release-tests`.

Each change in `crates/app` or in a render scene must meet `docs/design-bar.md`, and its report lists the snapshot files that the agent judged.

The corpus is `D:/kelvin/ref/kicad/demos` and `D:/kelvin/ref/kicad/qa/data`.

No scene and no test reaches the network: the engine refuses and records each attempt under `KELVIN_OFFLINE=1` and in `--scene` runs, and `cargo xtask network-check` (a merge-gate check) fails on a recorded attempt (rule 30 of `docs/briefs/lanes.md`).

Report a gate result with its real numbers. If a gate fails, say so and list what fails.

## Pull requests

Greptile reviews every pull request on GitHub by itself, usually within a few minutes (the owner's order of 2026-12-23: "you can use those too instead of doing everything urself"). Use its review as the first reading, not a second one of your own beside it.

- Read its comments first: `gh api repos/hridaya423/kelvin/issues/<n>/comments` and `gh api repos/hridaya423/kelvin/pulls/<n>/comments`. Check that "Last reviewed commit" is the head of the pull request; if not, the review is old.
- Check each finding against the code before you act on it or pass it on. Its score is an opinion and it runs nothing.
- Spend your own time on what it cannot do: run the tests that the change can break, reproduce the reported fault, check KiCad's behaviour, and cover what the review or the author lists as not verified.
- A large lane branch may go through a pull request for this review before its merge, instead of a review agent. Work on a sandbox, the updater, signing or saved files still gets its own review as well.

## Working as a delegate

- Stay inside the paths your task names. If you must touch a shared file (`Cargo.toml`, `lib.rs`), make the smallest edit.
- Commit your work on your branch often. Do not push. Do not merge into `main`.
- Keep `docs/progress/<stream>.md` current: what is done, what remains, the gate numbers. Another agent must be able to resume from that file alone.
- Do not stop at the first working subset. Work until your gate passes or until every remaining item is written down with its reason.
- Do not ask the user questions. The user is away. Decide, record the decision in your progress file, and continue.

## Fifteen lanes

The user set a cap of seven child agents on 2026-11-18 and raised it to eight on 2026-11-21 (the user's words: "maybe u can increase to another sonnet 5.5 subagent ... i think ill lift it from 7 to 8. so u can just work and work on it more?"), and to ten on 2026-11-23 (the user's words: "can you make sure it is working as much as possible bro. like you can raise it to about 2 more lanes. so 10 lanes. i want it done ASAP"). The user raised the cap to fifteen on 2026-11-23 19:58 (the user's words: "cap is going to be raised to 15. and use C more ykwim? ++ and feel free to use macbook + mac mini both. i need this finished up as fast as possible"). At most fifteen child agents run at one time; an agent on one of the user's Macs counts. The work is organized as lanes (`docs/briefs/lanes.md`): one agent, one branch, one worktree, and one build directory `C:/kelvin-build/target-<lane>` per lane. Never start a sixteenth agent, and start no helper agent from inside a lane. The orchestrator's own merge builds and gates are extra to the fifteen and run one at a time. A lane does not end its turn at a slice boundary and does not wait for a verdict (rule 32 of `docs/briefs/lanes.md`); the orchestrator reads the state of every lane thread at each round and each status note and starts each lane that does not run. A lane agent keeps the `docs/progress/<scope>.md` file of each of its scopes current.

The user set this rule on 2026-11-19 and moved it to Sonnet 5.6 on 2026-12-21 ("switch subagents to sonnet 5.6 medium"): every child agent runs on Claude Sonnet 5.6 at effort medium, to save usage. Start each lane with `delegate_task` and the target `{"providerInstanceId": "claudeAgent", "model": "claude-sonnet-5-6", "options": {"effort": "medium"}}`, and confirm that the response reports `claude-sonnet-5-6`. Do not use Fable, Opus, an older Sonnet, or an alias such as `sonnet`. If a lane cannot start on that model, do not change the model: report it to the relay thread. The orchestrator keeps its own model. The merge condition is the one of the section "Prototype mode".

Escalation, the user's of 2026-12-19 ("if the shitty sonnet isnt able to do a task pls use opus 5.5"): when a Sonnet lane cannot do its task, the orchestrator moves the task to Claude Opus 5.5 at effort high (`{"providerInstanceId": "claudeAgent", "model": "claude-opus-5-5", "options": {"effort": "high"}}`) on the same branch, starting from the lane's progress file. A lane cannot do its task when it makes no commit in 2 hours of work, when a review sends the same finding back twice, when it reports that it is stuck, or when the orchestrator had to fix its result by hand. Do not retry such a task on Sonnet.

One exception, the user's of 2026-12-08, for the gardening of the codebase (cleanup, bloat, slop, the test cut; `docs/briefs/gardening-scout.md`): scouts on Claude Sonnet 5.6 write the work packages, executors on Muse Ember 1.1 (`{"providerInstanceId": "muse", "model": "muse-ember-1.1"}`) carry them out, and a reviewer on Claude Sonnet 5.6 checks each package before the merge. Since 2026-12-09 evening the orchestrator reviews the Ember lanes itself, without a Sonnet reviewer (the user's words: "just do ember does the deleting & u can review dont need sonnet reviews, just adds excess time"), by the steps of `~/kelvin-build/gardening/tasks/orchestrator-review.md`.

## Orchestrator failover

The user set this rule on 2026-11-16:

1. If the Claude Fable usage limit is near 95%, the orchestrator writes a detailed handoff to `docs/handoff.md` and starts a new T3 Code thread on Claude Opus 5.5 with effort `xhigh` to continue.
2. If that thread sees the weekly limit near 95%, it copies the codebase to the user's MacBook Pro and starts a Claude Fable 5.2 thread with effort `high` there.

No tool on this machine reports the usage percentage to an agent. Therefore `docs/handoff.md` stays current at all times, so that a takeover works at any moment. The MacBook Pro is linked to T3 Code; `docs/handoff.md` has the transfer procedure.
