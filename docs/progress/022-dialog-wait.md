# 0.2.2 lane dialog-wait: what an attached call says when a dialog is up (GitHub #36, ozkanerbatuhan's 45 s `job j1 running`)

Branch `022-dialog-wait`, seat `seat-router`; builds and tests on the PC through `pc-sh`, nothing on the Mac. Evidence under `~/kelvin-build/022/dialog-wait/`.

## Finding: a dialog does not hold a call (probe, PC, debug build)

`State::agent_events` (`crates/app/src/shell/attach.rs:257`) runs on every poll (`shell/mod.rs:3075`, inside `poll_shell`). Nothing in it, in `route_agent_event` (`workspace/mod.rs:142`) or in `agent_call` (`attach.rs:439`) reads `s.confirm`; the rune runtime does not suppress `poll` for a modal either. Two probes (`probe-2.log`, `probe-3.log`):

| State when the call arrives | What the app does |
| --- | --- |
| project open, a `Dialog` open | the call runs at once |
| no project, "Recover unsaved changes" open (`after_crash`, `autosave.rs:333`) | refused at once: `the app has no project open` (`attach.rs:449`) |

The recovery dialog can only stand between a call and its design, because `open_project` (`autosave.rs:608`) shows it before `open::spawn`.

## Modal states checked

| State | Effect on an attached call |
| --- | --- |
| `confirm` dialog, project open | none: the call runs |
| `confirm` dialog, no project open (recovery dialogs and the other dialogs shown before `open::spawn`) | refused at once (now names the dialog) |
| the ~35 panel modals of `modal_open` (`shell/mod.rs:3446`) | none: the attach code never reads them |
| practice tour | refused at once with the practice text (`workspace/mod.rs:143`, `practice.rs:4`) |
| first-run screens | no listener yet (`attach.rs:233`), so no call arrives |
| engine away on a command thread (`engine_away.rs:560`, early return in `poll_shell` `shell/mod.rs:3041`) | the call waits, no note; not a dialog |
| proposal card (`pending`, `proposing`) | the call waits for accept or reject; not a dialog |

## Decision of the orchestrator (2026-12-21)

My first version held the call and added `held` wire lines, a hello flag, `Job` notes and a `waiting_on_person` state (commits a74e5131fb to 4de384cf08). The orchestrator judged that more machinery than the case earns (a held call is refused anyway once the dialog closes) and asked for the smallest change. That version is gone from the branch; its commits stay in the history.

## What changed

`crates/app/src/shell/attach/bound.rs` `no_design_refusal` (the immediate refusal when no design is open), plus `Confirm::asking` in `confirm.rs` (the title of the open dialog):

1. A project is loading (`Opening::Loading`): `the app is opening `<file name>`; repeat the call`. Checked first, because the call will work in a moment.
2. A `confirm` dialog is open: `the app has no project open; Kelvin is asking '<title>', and the person must answer it in the app first`.
3. Otherwise the text is as it was (`the app has no project open`, or the version that names the design the session last served).

`agents_forget_project` is not changed: it runs from `install` (`shell/mod.rs:1069`), when the new project has just loaded, so its text (`the user opened another project; ...`) is right there. The case "a project is loading" is the no-design refusal, which is where the new text is.

Docs: `docs/ax/mcp.md`, the line about the other errors a client can meet. No tool description changed (`agent-text` hash unchanged).

## The 45 s of `job j1 running`: not reproduced, cause unknown

What I checked:
- The 45 s is the CLI's own detach (`crates/cli/src/jobs.rs` `WAIT_SECONDS`): a `do` call that the app has not answered after 45 s. The wire thread (`wire.rs` `serve`) waits for the reply without a limit.
- With a dialog up and no project, the app answers at once, not after 45 s (probe). With a project open a dialog changes nothing (probe). So a dialog is not the cause on the code path I can run.
- Ways a call stays unanswered in the code: the engine away on a command thread (`poll_shell` returns before `agent_events`, `shell/mod.rs:3041`), the drawing sheet editor (`shell/mod.rs:3036`), an earlier call still in `agents.running` (`agent_events` dispatches only while it is empty; `agent_call` joins it on the UI thread, `attach.rs:445`), and a frame loop that does not poll at all. I did not find one of these that a dialog or a relaunch causes.
- Not checked: Linux/WSLg. A window that is never polled (hidden or not mapped under WSLg) would give exactly this symptom and no code of ours could report it. The reporter's own words: "I believe a dialog I couldn't see had come up", with no evidence. If it comes back, ask for the `app: {pid, port, project}` of `summary` and for `kelvin-app` stderr from a terminal.

## Tests (PC, debug build), `shell::attach::no_design_tests`

- `with_the_recovery_dialog_up_and_no_project_open_the_refusal_names_the_dialog` (pins 2; fails on main, which answers only `the app has no project open`; also checks that the plain text returns once the dialogs are answered).
- `while_a_project_loads_the_refusal_says_so_and_asks_for_a_repeat` (pins 1).
- `an_open_dialog_does_not_hold_a_call_that_has_a_design_to_run_on` (kept: it drives the frame loop, `agent_events`, and guards the contract that an unattended run is not stalled by a dialog; the original hypothesis of this lane).

## Break checks (one changed line each; `final-2.log`)

| # | Changed line | Failed |
| --- | --- | --- |
| N1 | `bound.rs`: the open dialog is never named (`confirm.asking()` replaced by `None`) | `with_the_recovery_dialog_up_and_no_project_open_the_refusal_names_the_dialog` |
| N2 | `bound.rs`: the loading branch never matches | `while_a_project_loads_the_refusal_says_so_and_asks_for_a_repeat` |
| N3 | `attach.rs`: `if self.confirm.is_open() { break; }` added to the dispatch loop (a dialog holds calls) | `an_open_dialog_does_not_hold_a_call_that_has_a_design_to_run_on` |

## Gates on this head (`final-2.log`, PC, seat-router)

- `kelvin-app` filters `shell::attach::`, `autosave::`, `shell::workspace::`, `shell::agentbar::`, `shell::plugins::`, `ai_switch`: 230 passed, 0 failed, 6 ignored.
- `kelvin-cli` (all binaries): ok (144 passed in the main binary, 7 ignored).
- `cargo check --workspace --all-targets`: finished, no error.
- `cargo xtask`: `comments` 0, `dead-pub` 0, `dup-fn` 0, `swallow` 0, `test-bar` 0, `agent-text` ok (tools/list 3447 B, instructions 1238 B, hash unchanged).
- `python3 ~/kelvin-build/021-size-check.py`: 0 over.
- The first clean run of the break script failed to build once with `extern location for kelvin_launcher does not exist` (a target folder race on the seat); the second clean run passed 3 of 3.
