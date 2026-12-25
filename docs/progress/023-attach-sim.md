# 023-attach-sim: an attached agent simulates the open schematic

Branch `023-attach-sim` from local `main` (ccf95be0ec). Brief: `~/kelvin-build/briefs/023-attach-sim.md`.
Plan, threat list and the map to the r10 findings: `~/kelvin-build/023/attach-sim/plan.md`. Logs of each run: the same folder.

## Design

1. The app sends the live schematic as text to one `kelvin sim-worker` process (`crates/engine/src/sim/worker/`).
2. The worker loads ngspice and its code models first. Then the system takes its rights away, the worker proves that by failing to open its own program, and only then the app sends the circuit. "Load, lock, then read."
3. The worker asks the app for model files over the pipe. The app's gate (`gate.rs`) gives bounded plain files of the project and the model libraries. The app parses nothing.
4. The worker puts each `.include` and `.lib` file into the circuit text itself (`includes.rs`), runs ngspice inside its own process and returns at most 8 MiB.

| System | Lock |
| --- | --- |
| Windows | restricted token (no SID gives access, no privilege), untrusted integrity, job with 1 process and a memory limit |
| macOS | `sandbox_init` with `(deny default)`; memory watched by the app each 20 ms |
| Linux | seccomp list of allowed calls, `RLIMIT_DATA` |
| others | refused with a message |

## Decisions

- Not an AppContainer on Windows: programs that load `user32.dll` do not start in one here (session 0), and `ngspice.dll` imports it, so it could not be proven.
- Only `kelvin.sim.run`, `sim.run`, `sim.signals` and `sim.trace` open. The other `sim.*` queries stay refused.
- The level stays `all`.
- An agent's script and a plugin that an agent starts use the worker too. In 0.2.2 `kelvin.sim.run` in an attached script ran ngspice inside the editor without a lock.
- A run ends when its agent disconnects.
- One entry in `docs/deviations.md`: without `ngSpice_LockRealloc` and `ngSpice_UnlockRealloc` (ngspice 36) the plot of a run appears when the run ends. KiCad reads it unlocked.

- The app talks to the worker on a separate thread, so a cancel never waits for another program that inherited the pipe (seen: 14 s instead of 4 s on Windows).
- `contract_an_unlocked_program_gets_no_request` was removed: it passed with every protection removed. The proof is checked by hand with `break.py proof` (below).

In 0.2.2 `kelvin.sim.run` in an attached script ran ngspice inside the editor. It needed level `all` (the manual: "open programs"); the default level, `project`, does not allow it.

## Review 1 (`~/kelvin-build/023/attach-review/review-1.md`, of aee1e4109d): what changed

1. **Hard links.** The exception is gone. The gate counts the names of the opened file and refuses every count but 1, and a count that it cannot read. The reply names the file and says to put a separate copy in its place. `contract_the_gate_gives_plain_files_of_the_project_and_nothing_else`.
2. **Cancel and disconnect.** The app ends the worker process before it answers (`Running::drop` and `Child::stop` in `host.rs`, `spawn.rs`); only the wait and the removal of the folder go to a thread. A separate process holds the worker's handle and reports its end: `sim_worker_end.rs` for cancel and deadline, `contract_a_long_simulation_leaves_the_window_free_and_ends_with_its_agent` for cancel and disconnect with an unsaved edit (revision, dirty state, sheet text and the file on disk stay the same). The bound in the tests is 10 s.
3. **Limits.** One deadline counts from the start of the call, with the start of the process and the reply: `timeout` + 120 s, at most 300 s. `docs/ax/mcp.md` says the same, and says that macOS memory is read about 50 times a second and is not a hard limit.
4. **Timeout argument.** `apart.rs` reads the arguments with the parser of the ordinary query. Its test (missing, null, -1, 0, 1, 301, 1.5, "soon" and a list) passed and was deleted under the test rule, see "The tests that this branch adds".
5. **Comments.** `inp_stripcomments_line` of ngspice is ported into `includes.rs`. `contract_comments_on_include_and_lib_lines_read_as_ngspice_reads_them` runs each form in ngspice itself and in the inliner and compares. The reviewer's three-line file does not work in ngspice either: ngspice does not strip the comments of the first line of a file. From the second line on, both select the section.
6. **Order of errors.** The request is built and checked before the schematic is taken. Its test was deleted under the test rule.
7. **ngspice lock.** `ngSpice_LockRealloc` and `ngSpice_UnlockRealloc` are one pair (`realloc_locks`). Without the pair there is no live read.
8. **Linux.** See "Linux, base against head".

Found on the way: a cancel that came after an answer stopped the next call of the same agent (`forget_cancel`; `contract_an_agent_that_left_begins_no_queued_call_and_a_late_cancel_stops_no_next_call`).

## Review 2 (points 1 and 2 are replaced by the section "Review 3"; `~/kelvin-build/023/attach-review/review-2.md`, of 8200024be9): what changed

`023-preview-level` (f47aa546ca) is merged in: `policy::Caller::Attached` now selects both the agent's level and the worker, for the main and the preview script. `confine_simulation` is gone.

1. **Major 1, a plugin test has an owner.** `Stopper` (`crates/plugins/src/clock.rs`) is shared by the runner, each script clock and the checks before and after the run. `Testing` in `crates/app/src/shell/plugins/agent.rs` keeps the session and the stopper: cancel, disconnect and a closed project stop it. `Runner::going` refuses each next phase. A session whose plugin runs or is tested does not move to another tab, so its cancel finds it. During the tour the cancel reaches the project behind it at once.
2. **Major 2, queued calls.** `Agents::queue` (`attach/outside.rs`) answers and removes the waiting calls of a session when its disconnect arrives. All routes use it: the open tab, a parked tab, the tour, the benchmark. `agent_events` also stops that session's plugin run and tests while another agent's call runs.
3. **Major 3, limits.** `awaited` (`host.rs`) checks cancel and deadline before it takes an answer. The clock starts before the schematic is written for the worker. The defaults stay different, with a reason: 300 s for the queries, 30 s for `kelvin.sim.run`, because an agent's script has 120 s in all. `docs/ax/mcp.md` says this, says that each step of a stepped run has its own `timeout`, and says what the memory limit counts on each system.
4. **Minor 1.** `docs/ax/mcp.md`: names that start with a dot, not the hidden attribute; at most three refused files of 200 characters, only in a reply that failed.
5. **Minor 2.** `shape.rs` (35 lines) checks the required fields, the lengths and the numbers of a result. `null` is a valid sample of a query: JSON has no infinity, and the ordinary query writes `null` too (0 V in dB).
6. **Point 7, the lock pair.** `contract_a_plot_is_read_while_the_run_goes_only_between_both_realloc_locks` runs the four combinations of the two functions with stand-ins. The stand-in for the unlock overwrites the vector, so a copy after it is seen.
7. **Linux.** The live-run test does not apply without the lock pair. Four comment forms (a quoted section name with `//` in it; `.lib ... // c` in an included file) read otherwise in ngspice 36 than in 46; Kelvin follows 46, and the test leaves them out on Linux.

Not separable: `child.stop()` in `Running::drop`. The thread after it drops the child, and that ends the process too, so no test can fail on its removal alone. It stays because it ends the process before the answer.

A test copies the design folder (at most 200 MB) in one step; a stop in that step takes effect after it.

## Review 3: one owner for each connection (design, 2026-12-23)

Review: `~/kelvin-build/023/attach-review/review-3.md` (of eae4c8db01). Cause: the level and the stop of a call lived in the state of a tab, which only the window's poll brings up to date.

Types, in `crates/app/src/shell/attach/owner.rs`:

- `Owners`: one list for each listener, shared (`Arc`) by its socket threads and every tab. The socket thread enters its `Owner` before it posts the greeting and takes it out itself at the disconnect.
- `Owner`: the session, the level from the hello, the run id, why it takes no more calls (`refusal`), and the current call. The protocol allows one call at a time for each connection, so one place holds "the stop handle of each call".
- `Ending`: the stop handle of one call: a `Stopper` (which the script clock, the plugin runner and the worker's wait loop read) and the reason. The first reason stays.
- `Answer`: the reply channel of a call together with its `Ending`. Each function that got the reply gets both, so no path can lose the stop.

Who sets what:

| Event | Set by | Effect |
| --- | --- | --- |
| cancel | socket thread | ends the current call, queued or running |
| disconnect | socket thread | ends the call, takes the owner out; its level is gone and a late call is refused |
| Stop, AI off, tour, project forgotten | `Owners::retire`, one function | ends the call; the first three also refuse the next calls |

Two places where the code asks for something else than the brief: an owner that is retired by the tour takes calls again after it (else each agent would have to connect again), and a project that is closed ends the calls but keeps the connection, as the sentence "run it again" in its answer says.

What reads it: `agent_call` before it begins, `agent_away`, the script clock, `Runner::going`, the worker's loop. `settle_ended` answers what waits in a tab (queue, proposal, test). It runs at each poll and at once after `retire`.

What went: `Event::Cancel`, `Agents::{cancelled, running_session, project, denied, stopped_runs, levels}`, `forget_cancel`, `stop_running`, `agent_cancel`, `Token::{turned_away, refusing}`, `practice.rs`, the default level of an unknown session, the greeting in the queue of a busy tab.

### Built, and where each route reads its owner

"The owner" is the `Owner` that the socket thread made. `reply` is the `Answer` of the call: it carries the owner's `Ending`. Each stop is set by the socket thread or by `retire`, so no row needs a poll of the window to end the work. The window's poll only delivers the answer.

| Route (table of review 3) | Owner that it carries | Where it reads the stop |
| --- | --- | --- |
| `sim_run`, `sim_signals`, `sim_trace`, `query` with those names, the remote `do` plan | level: `access_of` from `Owners::get(session)`, refused without an owner; stop: `reply` in `agent_simulates` and `agent_away` | `agent_call` before it begins; the worker's wait loop through the closure `reply.ended()`; once more before the answer is sent |
| remote `do` code, plan, setup, preview; `execute` | the same level; `Script::stop` = `reply.ending.stopper()` | the script clock (`Clock::stopped`), so the interrupt of the script, each host call and the worker's wait loop, also on the engine's own thread; `plugin_ended` drops a parked change of an ended call |
| plugin run, preview, approved file call | the same; `Runner::stopped_by` | as above; `settle_proposal` calls `settle_ended` first, so an accepted card of an ended call does nothing |
| plugin test, main and preview script | `Runner::stopped_by`; `Testing` holds the `Answer` | `Runner::going` before each phase, the script clock in it; a parked tab hands its finished tests over in `workspace::poll` |
| nested JavaScript plugin | `clock.owner()` of the outer script | its own clock. Source evidence; no test nests one |
| workbook, lookup, the nine other queries, `kelvin.query`, `observe` | refused before any work; `observe` carries `reply` | `agent_away` between two of its calls |
| model and tuner edits, bounded exports | `reply` of `propose` or `agent_step`; no simulator | `settle_ended` before a proposal is applied |
| CLI queue, batch, detached `do` | the owner of the one connection | the bridge closes the connection when its client is gone (stdin ends, stdin or stdout fails), and that is a disconnect |
| reconnect and resend | a new owner with the same hello, so the same level | `attempt` and `reconnect` send nothing after a cancel or after the client is gone |
| panel, panel preview, CLI plugins, server without `--attach`, simulator window | none: the user's own | unchanged |

Stop the agent, AI off, the tour and a closed project call `retire_agents` before a session, a process or the listener goes.

- **3D.** The refusal of this round is gone, see "Review 4".
- **Bridge.** `Recover::client_gone` (`crates/cli/src/mcp.rs`, `session/remote.rs`). Piped input without `--attach` is still answered to its end. With `--attach` stdin must stay open until the reply; `xtask/src/bench_agent/app/transport.rs` gave a file as stdin and now holds a pipe. Since review 4 it also exits when stdout fails while stdin stays open.
- **Deadline.** `docs/ax/mcp.md` promises a time for the worker's answer only.
- **Found on the way, from this branch.** `drive` has looked at its stop every 100 ms since review 2, and a script that ran out of time could lose the half second in which it says why (`endless_scripts_and_memory_hogs_are_stopped` failed 6 of 7 on Linux). `Clock::over_by` gives the half second back in every mode of polling; 25 of 25 pass.
- **Seen, not changed.** A script whose call lands in a parked tab makes no step until that tab is shown, as on `main`. It can be stopped there. `sessions` and the cards are still brought up to date by the poll: they are display only.

### Broken by hand, each seen to fail

| Changed line | Failing test |
| --- | --- |
| `access_of` and `level_of` ignore the owner's level | `an_agent_that_greets_a_busy_tab_…`, `closing_a_tab_keeps_the_level_…` |
| AI off does not retire | `stop_ai_off_and_the_tour_…` |
| the bridge does not close at the end of stdin | `an_attached_bridge_ends_…` (it replaced `the_app_hears_at_once_…`) |
| the socket thread does not end the call when it leaves | `a_long_simulation_…` (no answer, the worker goes on), `a_plugin_test_ends_with_its_agent_…`, `an_agent_that_greets_a_busy_tab_…` |

`frame` in `simulation_tests.rs` polls as the desktop does: while `engine_running()` it does not reach `agent_events()`.

## Review 4: a script gives the engine back while it waits (`~/kelvin-build/023/attach-review/review-4.md`, of 09dcf2facd)

Design, written before the code:

1. The step loop already has `check::Aside` for datasheet downloads: a thread does the work, `step` holds the call and returns `Waiting`, a later step answers. `kelvin.sim.run` of an attached script becomes the third kind of that work.
2. One heavy step takes the snapshot (`Request::of`) and starts the thread; the thread waits for the worker with the clocks of the script as its stop; the light steps only look whether it is done, and the last heavy step hands the result over.
3. Every session uses that loop (script, preview, plugin test, JavaScript, Python, each view), so `may_wait`, the refusal in 3D, its text and its test case go.

Built:

- **Blocker 1.** `check::simulation` (`crates/plugins/src/check.rs`) and `apart::script`. The window has its engine while the worker runs: Esc, Stop, pan and zoom work, in 3D too. The stop is the script's two clocks, the run's job and the end of the waiting call. A wait does not count as script time, but it counts against the time of the whole script. Gone: `window_would_wait`, `HostState::may_wait`, `Session::may_wait`, the sentence in `docs/ax/mcp.md` and the 3D case of the test.
- **What the person cannot do meanwhile:** edit the design. The snapshot would allow it, but `tools/mod.rs` refuses edits while any script runs, because the script holds an open draft of the design. That rule is older than this branch and stays.
- **Blocker 2.** `AgentSession::id` is the agent whose activity is shown. What Stop ends: see "Review 5". The shown time is counted for the same agent. When the shown agent leaves or moves to another tab, the next one is shown.
- **Blocker 3.** `mcp::serve_until_a_side_closes` reads stdin on a thread that nobody joins; only `kelvin mcp --attach` uses it. `serve` still answers all piped input. `Reader` and `served` hold what both share.
- **P2, array of requests.** `begun` starts each call of an array as it starts a single one, so an earlier cancel does not reach it. A call that runs as part of an array still cannot be cancelled alone, as on `main`.
- **P2, first call in transit when its project closes.** `agent_arrivals` takes what the sockets posted before a project or tab closes, so that call ends with "the user opened another project". Checked with a throwaway test for both cases (`k3.txt`), not kept. A line that the socket thread has not read yet belongs to the next project; no one can tell it apart.
- **P3.** Both sentences in `docs/ax/mcp.md`. Python has the 120 s too (`python.rs::limits` changes only its processor time), so the text names 120 s and the 900 s of built-in plugins.

On Windows a closed connection wakes the bridge's read only when the app closes its side as well. The app does so at once; an app that hangs would keep the bridge until it ends.

Broken by hand on Linux (`k1.txt`, `k2.txt`), each seen to fail:

| Changed line | Failing test |
| --- | --- |
| the step waits for the worker with the engine | `a_long_simulation_…`: the Stop key gives no answer in 3 s |
| Stop takes the last session | `stop_ai_off_and_the_tour_…`: the idle agent was ended |
| the attached bridge uses `serve` | `an_attached_bridge_ends_…`: "stdout closed: the bridge goes on" |
| the reader does not hang up at the end of stdin | `an_attached_bridge_ends_…`: "stdin closed: the app still holds the connection" |

With the 3D view open the long simulation test passes as well (`k2.txt`, a changed copy).

Gates:

- Linux, kelvin-5: `cargo check --workspace --all-targets`; app 509 passed, 1 failed (the known `a_real_failure_with_project_data_…`, see below), 49 ignored; the four simulation tests; every test program of the cli crate; plugins 233; ax 130 (`i2.txt` to `i4.txt`, `k2.txt`, `k3.txt`). All source checks pass but `test-bar` (the four counts below).
- Windows (`p1.txt`, `p2.txt`): app `shell::attach` 67 with the simulation tests, plugins 231, cli `mcp` 8, `sim_worker` 7, `sim_worker_end` 1. None failed. The first run of the bridge test failed there because its stand-in app kept the closed connection open; it now closes it, as the app does.
- Not run: macOS, the whole suites of engine, render and xtask, the other app tests on Windows, a session by hand in a real window.

## Review 5 (`~/kelvin-build/023/attach-review/review-5.md`, of 15e2ccdece)

1. **Stop ends all live work.** `Owners::working` lists the owners with an unfinished call: `Owner::begin` marks the call, `Answer::send` clears the mark, and a call whose last `Answer` is gone does not count. `stop_agent` retires them with `End::Stopped` and stops a built-in turn in progress, in parked tabs too. An idle chat stays, unless one of its own calls is unfinished. Only when nothing is live: the idle chat, then the agent shown. The command can also be chosen when the only work is in a parked tab. The menu line, `docs/manual/ai.md` (and its site page) and `docs/ax/mcp.md` say so.
2. **Cancel before launch.** `step` starts no waiting thread for a script that is stopped, out of time or out of calls; `run_with` looks at the stop once more before it starts the worker.
3. **Another agent's simulation during a script** is refused in `agent_simulates`: a script always holds a draft, also when it has changed nothing yet. The script's own simulation sees its edits.
4. **The archive test on a loaded Linux.** Cause: a worker that runs out of memory aborts; its pipe closes before the system reports its end. `try_wait` then said "still running", and the signal that `wait` returned afterwards was thrown away. `Process::kill` now keeps the signal from `wait`. On 16 cores beside 32 busy loops, 8 at a time: the old code lost the reason in 14 of 24 runs, the new one in 0 of 24 (`l2.txt`). Windows reads the peak of its job and does not share this code.

Known limit: a single member of a JSON-RPC array cannot be cancelled, waiting or running; the cancel does nothing and its reply still comes.

Broken by hand (`l3.txt`): the idle chat first, and the shown agent in place of the owners' list, each fail `stop_ai_off_and_the_tour_…`; without the refusal `a_long_simulation_…` fails. Items 2 and 4 have no test of their own: 2 is wasted work only, 4 has the archive test.

Gates, Linux on kelvin-5 (`l1.txt`, `l3.txt`): app simulation tests 4, app attach, plugins, agentbar, workspace and enable 130 (3 ignored), plugins 233, cli `sim_worker` 5, `sim_worker_end` 1, workspace check, all source checks but `test-bar` (the same four counts). Not run: Windows, macOS, whole suites.

## The tests that this branch adds

Rule of `main` (AGENTS.md, "Decide before you write"). Before it the branch added 38 tests: app 8, cli 13, engine 14, plugins 3. It adds 27 now. Read each row as: "without this test, <the fault> reaches a user and nothing else catches it". The names stand without `contract_`.

| Crate | Test | Fault | Holds |
| --- | --- | --- | --- |
| app | `an_agent_that_left_begins_no_queued_call_and_a_late_cancel_stops_no_next_call` | a call of an agent that left still runs, or a healthy call is answered "cancelled by the client" | review 2, Major 2; the second half is a bug found on the way |
| app | `an_attached_agent_names_no_simulator_and_opens_no_other_simulation_route` | an agent loads its own library as the simulator, or a new `sim.*` query runs ngspice unlocked in the editor | permission |
| app | `every_route_of_an_attached_agent_simulates_in_the_worker_and_a_plugin_only_at_level_all` | one route (query, tool, script, preview, plugin, plugin preview) runs an agent's circuit in the editor, where it starts programs, or below level all | sandbox, permission; the preview script was open before `023-preview-level` |
| app | `a_long_simulation_leaves_the_window_free_and_ends_with_its_agent` | the window freezes or takes no key during a simulation, or the worker of a query, a script or a plugin test goes on after its agent cancelled or left or the person pressed Stop | process stop; review 1 point 2, review 2 Major 1, review 4 blocker 1 |
| app | `a_plugin_test_ends_with_its_agent_at_once_and_starts_no_next_phase` | a plugin test without a simulation goes on after its agent left, or the cancel of one agent stops the test of another | owner; review 2 Major 1 |
| app | `an_agent_that_greets_a_busy_tab_keeps_its_level_in_the_next_tab_and_starts_nothing_after_it_left` | after a tab switch an agent works above the level that its server asked for, or a call of an agent that left begins | permission, owner; review 3, blocker 1 |
| app | `stop_ai_off_and_the_tour_each_end_a_running_test_and_refuse_the_next_call` | Stop, AI off or the tour hides an agent whose script goes on, or Stop ends an idle chat or an agent whose call is done while another one works | owner; review 3, 4 and 5 |
| cli | `an_attached_bridge_ends_when_one_side_of_its_client_closes_while_a_call_runs` | the AI program closes stdin or stops reading, and its call goes on in the app or the bridge process stays | process stop; review 3, review 4 blocker 3; the real program |
| cli | `the_worker_reaches_no_file_no_process_no_network_and_no_variable_of_the_user` | the lock of one system has a hole and a hostile circuit reads files, starts programs, connects, or reads the keys in the environment | sandbox |
| cli | `no_command_or_model_that_names_a_file_or_a_program_reaches_one` | a command or model of ngspice reaches a file by a route that the probes do not take | sandbox |
| cli | `the_worker_loads_libraries_only_from_windows_kelvin_and_ngspice` | a DLL that lies in a downloaded project runs inside Kelvin's worker before the lock | sandbox |
| cli | `an_embedded_archive_unpacks_inside_the_memory_limit_of_the_worker` | a small design file fills the memory of the machine | limit |
| cli | `a_cancel_ends_though_another_program_holds_the_pipes` | a cancel waits for an unrelated program that inherited the pipe (seen: 14 s for 4 s) | process stop |
| cli | `the_worker_gives_hand_calculated_values_and_reads_a_model_only_through_the_gate` | the locked worker gives wrong numbers, or a schematic includes a file from outside the project | sandbox; the only values of the locked run that do not come from Kelvin |
| cli | `an_ibis_part_gives_the_locked_worker_the_values_of_a_run_without_a_lock` | each schematic with an IBIS part fails for an agent, because its model files are generated and the lock hides them | no other test has generated models |
| cli | `the_worker_process_is_gone_after_a_cancel_and_the_deadline_and_an_analysis_ends_at_its_timeout` | an answered call leaves a process that uses a processor, or the timeout of an analysis is ignored | process stop; review 1 points 2 and 3 |
| engine | `inlining_gives_the_circuit_that_ngspice_would_read_and_ends_on_a_loop` | a model library that includes others gives another circuit without an error, or a file that includes itself hangs the worker | silent wrong result |
| engine | `comments_on_include_and_lib_lines_read_as_ngspice_reads_them` | a library line with a comment selects no section or another one than in KiCad | review 1 point 5; compared with ngspice itself |
| engine | `a_plot_is_read_while_the_run_goes_only_between_both_realloc_locks` | the live plot reads memory that ngspice frees, and Kelvin crashes with the user's work open | review 1 and 2, point 7 |
| engine | `the_gate_gives_plain_files_of_the_project_and_nothing_else` | a circuit reads a file outside the project by `..`, a link, a hard link, or a project folder that is the home folder | sandbox; review 1 point 1 |
| engine | `the_gate_refuses_streams_devices_short_names_and_a_folder_that_became_a_link` | the same by a Windows name (stream, device, 8.3), or by a folder that is swapped between check and read | sandbox |
| engine | `the_gate_does_not_follow_a_file_link_or_wait_on_a_pipe` | the same on macOS and Linux, or a pipe in the project blocks the app for ever | sandbox |
| engine | `the_gate_stops_at_its_byte_and_question_limits` | a hostile worker makes the app read without end | limit |
| engine | `a_worker_that_breaks_the_protocol_gets_no_file_and_gives_no_answer` | a worker that was taken over crashes the app or gets a file before the lock is proven | sandbox |
| engine | `an_incomplete_result_does_not_count_as_a_simulation` | an agent takes half a result for a finished simulation | review 2 Minor 2 |
| engine | `an_answer_that_waits_after_the_deadline_or_a_cancel_is_not_taken` | an answer that came too late counts as in time | limit; review 2 Major 3 |
| plugins | `a_plugin_test_that_is_stopped_begins_no_run_of_its_script` | a cancel between two phases of a plugin test lets the next script begin; the app test does not see it, because the script ends at once | owner; review 2 Major 1 |

Per crate: app 7, cli 9, engine 10, plugins 1. The branch also deletes two app tests (the second, `a_session_that_slipped_in_during_the_tour_…`, described a case that cannot exist now). Counts against the limits after the merge of `main` in review 4: app 576 of 571, cli 144 of 135, engine 3299 of 3289, plugins 234 of 233. `test-bar` fails with these four lines and nothing else, until the orchestrator raises them.

Joined, with every assertion kept: hard links and the home folder into the plain-file test; the swapped folder into the Windows names; the include loop into the inliner test; the environment into the probe test; 13 commands into the list of 33; the low-pass into the model file test; the timeout of an analysis into `sim_worker_end`; the late cancel into the queued call test; both scripts of a plugin test and level all into the route test; the end of a plugin test's worker into the long simulation test.

Deleted:

- `a_wrong_argument_gets_the_words_of_the_ordinary_query_and_a_timeout_stays_in_its_bounds` (review 1 point 4): it holds the words of an error. The time limit does not hang on it: the whole call ends at 300 s, and `sim_worker_end` holds the deadline.
- `a_malformed_tuner_is_named_before_a_missing_schematic` (review 1 point 6): which of two errors comes first harms nobody.
- the first half of `contract_a_cancel_ends_an_endless_analysis_at_once`: `sim_worker_end` and the app test cancel a running worker and also see the process end.
- `contract_a_worker_that_does_not_end_is_stopped_at_its_limits`, with its two probes: the archive test holds the memory limit, the protocol test holds the length of an answer.
- the divider in `contract_the_locked_worker_gives_the_hand_calculated_divider_and_low_pass`: the model file test has a divider.

## The areas that review 1 did not examine

| Area | What protects it | Shown by |
| --- | --- | --- |
| DLL resolution | `kelvin` starts by its full path in a new empty folder, without `PATH`; ngspice loads by its full path with its own folder as the search place | `contract_the_worker_loads_libraries_only_from_windows_kelvin_and_ngspice`, `contract_a_relative_path_entry_loads_no_library_from_the_working_folder` |
| Named objects | the token and the integrity level (Windows), `(deny default)` (macOS), the list of calls (Linux) | probe `share` in `contract_the_worker_reaches_no_file_no_process_no_network_and_no_variable_of_the_user`: event, memory, pipe; POSIX and System V memory and semaphore |
| Path changed between check and read | the checks are on the opened handle: type, number of names, final path (Windows); each folder is opened below the last one without following links (Unix) | `contract_the_gate_refuses_streams_devices_short_names_and_a_folder_that_became_a_link`, `contract_the_gate_does_not_follow_a_file_link_or_wait_on_a_pipe` |
| 8.3 names, device names, alternate streams | the final path must have the names that were asked for; `:` and an end in `.` or space are refused; only disk files | `contract_the_gate_refuses_streams_devices_short_names_and_a_folder_that_became_a_link` |
| Archives (embedded files) | they are unpacked only in the worker, at most 1 GB for one file and inside its memory limit | `contract_an_embedded_archive_unpacks_inside_the_memory_limit_of_the_worker` |
| Messages of a hostile worker | a length limit before each read, a fixed order, JSON only, the gate for each path | `contract_a_worker_that_breaks_the_protocol_gets_no_file_and_gives_no_answer` |
| Other simulator commands and models | the lock: no spelling has a file or a program to reach | `contract_no_command_or_model_that_names_a_file_or_a_program_reaches_one` (46 forms) |
| Route: nested plugins | the nested script has the host state and the owner of the outer one | code only: the route test runs a plugin with two scripts, not one that calls another |
| Route: export and netlist | the SPICE formats are refused for an agent (`crates/ax/src/cli/bounded.rs`, `ExportSchNetlist`); no export that an agent can reach runs ngspice; the ordinary IBIS netlist can | the refused list in `crates/ax/src/cli/bounded_tests.rs` (`--format spice`) |
| Route: workbook and the nine other `sim.*` queries | `barred_query` refuses each query with the effect `RunsSimulator` that does not run in the worker | `contract_an_attached_agent_names_no_simulator_and_opens_no_other_simulation_route` walks the registry by three routes each |
| Route: simulator window | no tool of an agent opens or drives it; when the user runs it, ngspice runs in the app as in 0.2.2 | code only: `RunsSimulator` queries are its only calls that an agent could name, and they are refused (row above) |

## Known limits

- A model library with hard links is refused. Flatpak and Nix make such libraries: there the model must be copied into the project.
- Models that open files while the circuit runs (`filesource`, `d_source`) do not work for an attached agent.
- Path variables that the user made in Configure Paths are not readable folders.
- A `.lib` file that includes another file which holds the wanted section: the section is not found. `.incpslt` does not switch the way comments are read.
- macOS has no hard memory limit for one process: the app reads the worker's memory about 50 times a second.
- macOS lets the locked worker make an empty System V memory or semaphore name. It cannot attach or use one.
- `quit` inside a circuit ends that run without a result.
- The worker gets each sheet as Kelvin would save it. For a sheet that an older KiCad wrote, the parts come in another order until it is saved, so the reply lists them in another order, and a self-starting oscillator (KiCad's `royer` demo) starts with other rounding noise.
- The first run of a new `kelvin` program on Windows took 18.7 s once, right after a build; later runs take 0.2 s.
- A connect or listen attempt on Windows ends the worker, because Winsock cannot start in it. Nothing connected.
- When Kelvin itself ends within the moment after a cancel, the worker ends with it, but its scratch folder `kelvin-sim-*` (two empty files) can stay in the temporary folder. 62 of them stayed after the stress run of 30 app test processes.

## Evidence

Logs: `~/kelvin-build/023/attach-sim/`.

| What | Result | Log |
| --- | --- | --- |
| Live: real `kelvin-app` (no window) and `kelvin mcp --attach`, divider 4 V over 1k and 3k | 3 V, 1 mA (hand: 3 V, 1 mA) | `broken-lock.txt` of 01:41, `live1.txt` |
| Live: RC low-pass 1k, 159.155n | half power at 1000.1 Hz (hand: 1000 Hz) | same |
| Live: `shell echo x > file` in the circuit | no file | same |
| KiCad's 18 simulation demos, attached and locked against unattached and unlocked, Windows | 15 byte-identical; `ibis` and `royer` byte-identical after a save (part order); `q17` cannot be simulated on both routes, with the same errors in a random order | `parity2.txt` to `parity5.txt` |
| Windows, worker tests | 12 of 12, and `sim_worker_end` 1 of 1: cancel answered after 13 ms, process gone after 17 ms; a 12 s deadline with 2 s used before the start: answered and gone after 12.03 s | `r7.txt`, `r3-cli.txt` |
| Windows, app tests | 4 of 4: cancel answered 14 ms, process gone 23 ms; disconnect of a query 2 and 8 ms, of a script 41 and 41 ms; edit, revision, dirty state and file unchanged | `r6-app.txt` |
| macOS (Mac mini), the real `kelvin` program | worker tests 10 of 10, `sim_worker_end` 1 of 1: cancel answered 5 ms, process gone 43 ms; deadline 12.00 and 12.01 s. Later commits changed tests and Windows code only | `mini-real2.txt` |
| macOS, the worker's sources in a small harness | 0 failed, with the comment rules against KiCad's ngspice for macOS | `mini6.txt` |
| Linux (WSL, ngspice 36), the real `kelvin` program, on d31857f015 | worker tests 10 of 10, `sim_worker_end` 1 of 1, gate and protocol tests 6 of 6. On an earlier commit with times: cancel answered 15 ms, process gone 30 ms; deadline 12.02 and 12.03 s | `linux-final.txt`, `linux3.txt` |

The macOS and Linux app (the window's side) was not run: no Kelvin app build fits on the mini (2 to 5 GB free), and WSL has none.

### Linux, base against head

Each `sim::` test of the engine in a process of its own, with the same files, `KELVIN_REF` set (`linux-each.txt`):

| | Tests | Pass | Fail |
| --- | --- | --- | --- |
| base 6d2bf38883 | 42 | 41 | `an_sp_run_gives_the_scattering_parameters_of_a_series_resistor` |
| head | 51 | 49 | the same, and the new comment test |

- The 11 failures in `linux1.txt` were none of this branch: that run had no `KELVIN_REF`. All 11 pass on both commits with it.
- Both present failures are one crash of ngspice 36: `setplot const` after a run that gave no plot (`linux-gdb2.txt`). `Loaded::collect` of `main` sends that command. The crash ends the worker of an agent's run. In a run that the user starts it can end Kelvin, on Linux with ngspice 36. The branch `023-setplot` (7026e6f4ff) fixes it.
- After review 2, this branch alone: 52 of 54, the same two (`c4-linux.txt`). With `023-setplot` merged in for the test: 55 of 56 (`c7-linux-merge.txt`); `an_sp_run…` fails as an ordinary assertion, because ngspice 36 has no `.sp`. The comment rules are now proven on Linux too, but for the four forms that ngspice 36 reads otherwise. The worker tests pass, 10 of 10 and 1 of 1.
- With all tests in one process, base and head both end with that crash.

Protections removed, each on a build of its own (`break.py <set>` in the PC checkout):

| Set | Removed | Failed as it must |
| --- | --- | --- |
| `lock` | token, integrity, process limit, clean environment, answer limit, cancel, gate | 7 of 9 worker tests; the worker read `win.ini`, wrote files and started programs |
| `memory` | memory limit, exchange thread | 3 tests |
| `proof` | the lock does nothing and reports success | each run refused: "files stayed open to it" |
| `gate` | links, home folder, sizes, include depth and size | 3 gate tests, 1 include test |
| `app` | `confine_simulation`, the `ngspice` refusal, `stop_running`, `.end` of an include | 3 app tests, 1 include test; the circuit wrote its files, which 0.2.2 also lets it do |

Protections of the review fixes removed (`break2.py one` and `two`, `b2-*.txt`):

| Removed | Failed as it must |
| --- | --- |
| the count of names; the final path; the refusal of `:` and end dots | the hard link test; the test of the folder that became a link and the 8.3 name; the streams test |
| the version check of the worker | the protocol test |
| the end of the process before the answer | `sim_worker_end` and the app's cancel test: the process was still there after 10 s |
| `inp_stripcomments_line` | the comment test |
| the argument parser; the order of errors | both tests of `apart.rs` |
| `RunsSimulator` in `barred_query`; the confinement of an agent's plugin; `forget_cancel` | the route test; the plugin's circuit wrote its file; the late cancel test |
| the start of the clock at the start of the call | the deadline test: 14.0 s in place of 12 s |
| the lock | files, programs, named objects and commands: 3 tests; "made", "made.data", "made.plt" were written |
| the memory limit | the limit test and the archive test |
| a library loaded from the scratch folder | the test of the loaded libraries |

A first test for the changed folder, which renamed folders during the reads, passed without the protection. It was replaced by a test that calls the open step on a path that became a link.

Protections of the review 2 fixes removed (`break3.py one` to `four`, `m3.sh`; `c6-muts.txt`, `c8-muts.txt`, `c9.txt`):

| Removed | Failed as it must |
| --- | --- |
| the check of the deadline and the cancel before a ready answer | `contract_an_answer_that_waits_after_the_deadline_or_a_cancel_is_not_taken` |
| the check of a result's shape | `contract_an_incomplete_result_does_not_count_as_a_simulation` |
| the need of both lock functions; the hold of the lock during the copy | the lock pair test, once each |
| the removal of queued calls at a disconnect | `contract_an_agent_that_left_begins_no_queued_call_and_a_late_cancel_stops_no_next_call` |
| the stop of a plugin test | `contract_a_plugin_test_ends_with_its_agent_at_once_and_starts_no_next_phase` and `contract_a_long_simulation_leaves_the_window_free_and_ends_with_its_agent` (the worker was still there after 10 s) |
| `Runner::going` | `contract_a_plugin_test_that_is_stopped_begins_no_run_of_its_script` |
| the end of a test while another agent's call runs; the hold of a session whose plugin is tested | the owner test, once each |

The first form of the owner test passed without the stop: its design had no board, and the plugin test ended by itself. It now shows first that both scripts run.

## The worker that did not end (found on 2026-12-23 after review 2, Windows only)

`contract_a_long_simulation_leaves_the_window_free_and_ends_with_its_agent` failed in two suite runs with "process not gone within 10 s" (`c14-tests.txt`, `d1.txt`), then passed 23 suites and 6 runs alone (`d2.txt` to `d5.txt`). The limit of 10 s was not touched.

Cause: the worker ran at `BELOW_NORMAL_PRIORITY_CLASS`. Windows accepts the kill, but a process exits on its own threads, and on a full processor they got no time. `starve.py` shows it on two cores, so the rest of the PC stays free:

| On two cores | Idle | Beside 6 busy loops of normal priority |
| --- | --- | --- |
| below normal (before) | gone 2 to 6 ms after the kill | 3 of 3 fail: still there after 10 s (`d6-before.txt`) |
| below normal, raised to normal just before the kill | the same | gone within 32 ms, but the starved analysis saw its own 5 s timeout only after 60 s; 2 of 3 runs passed 110 s (`d7.txt`) |
| normal (now) | not measured apart | 3 of 3 pass in 20 to 21 s, each on its own pair of cores beside its own 6 loops; when the owner is killed the worker is gone after 0.022, 0.025 and 0.040 s (`e2.txt`, tree 4d0a502cc2). Below normal the same kill left the worker running after 30 s, 3 of 3 (`d10.txt`) |

The worker now runs at normal priority. That also covers the one end in which no code of Kelvin runs: when Kelvin exits or crashes, Windows closes the job. All other ends (cancel, disconnect, deadline, memory limit, end of a plugin test, a dropped run) go through one function, `Process::stop` in `spawn.rs`. An analysis can now compete with other programs, as it did in 0.2.2, where it ran inside the app.

Linux does not have the fault: 3 of 3 pass on two cores beside 6 busy loops (`x6.txt`), with the worker's `setpriority` of 10.

No test holds this: a test that fills two cores would slow each round. `starve2.py` repeats the measurement.

## Gates after review 3

`023-prs` (1cdd9f9732) is merged. The code of this round is complete at 28780d3b81; only this file changes after it.

- Windows, 52a6257a25 (`w1.txt`), release tests of attach, plugins and `sim::` included: engine `sim::` 50, cli `sim_worker` 7, `sim_worker_end` 1, `kelvin` 89 (1 ignored), `ax_gate` 4, `mcp` 7, ax plugin and codemode 3, app attach and plugins 82, app workspace, tour, agentbar and AI switch 70 (4 ignored), plugins 231 (1 ignored). None failed. At 28780d3b81 (`w2.txt`): the four simulation tests, with the 3D case.
- Linux on kelvin-5 (`h6.txt` to `h8.txt`): app 508 passed, 1 failed (below), 49 ignored; the whole cli crate; plugins 233; ax 130 and 3; the ignored xtask test of the attached bench client; `cargo check --workspace --all-targets`. The four simulation tests with the release tests pass too.
- Source checks: `theme-check`, `comments`, `dead-pub`, `dup-fn`, `swallow`, `file-size`, `agent-text` pass. `test-bar` fails with the four counts above.
- The failure is not from this branch: `flow_tests::a_real_failure_with_project_data_…` fails on Linux at 1cdd9f9732 alone too. It expects a `/Users/…` path in a form that Linux hides.
- Not run: macOS, the whole suites of engine, render and xtask, whole suites on Windows, the two-core stress proof (the worker's code did not change), and a session by hand in a real window.

## Gates after review 2

All on 4d0a502cc2; this file is the only later change.

- Windows (`e1.txt`, `e3.txt`, `e4.txt`): engine `sim::` 53 of 53, cli `sim_worker` 7 of 7, `sim_worker_end` 1 of 1, ax plugin and codemode 3 of 3, app attach and plugins 86 of 86, plugins 243 passed and 1 ignored.
- Linux whole round on kelvin-5 (`full6.txt`, 234 s): 4,856 tests passed, no test failed an assertion. `kelvin_render` ended in a SIGSEGV before it reported one of its 123 tests. All source checks pass but `test-bar` (the four counts above). The size check is clean.
- The render crash is not from this branch (no difference in `crates/render`). 30 more runs passed; under gdb it came at run 19 (`x13.txt`): `vkGetDeviceProcAddr` in the Vulkan loader, called by `request_device` in `headless.rs`. 95b8f9f16b on `main` stops only the naming of objects; making a device reads the loader's list in the same way. Left to the owner of that file.
- Not run: the whole suites on Windows, `cargo check --workspace` on Windows after the merge of b32ebb2641, macOS.

Two faults in tests of this branch, found by the Linux rounds and fixed:

- The lock pair test in `ngspice.rs` cleared `EXITED` after another test had run a circuit with `quit`; the next run used a library that had ended, SIGSEGV 5 of 5. The test now leaves the mark as it found it, 5 of 5 pass (`x10.txt`).
- `sim_worker_end.rs` runs the unwatched analysis last. In the middle its worker overlapped the next one, and the watcher saw two. The one failure of `d10.txt` at normal priority was on the old order; its message was not kept, so that this was its cause is likely and not proven.

Two app tests ended in a SIGSEGV on Linux before b32ebb2641 was merged (`x3.txt` to `x5.txt`), on `main` as often as here (7 of 64 each): a race in the Vulkan loader, fixed on `main`.

## Gates after review 1

`main` at eeb03548f0 is merged. Seat `seat-app4`, logs `final1.txt`, `final2.txt`, `r8.txt`, `r9.txt`.

| Gate | Result |
| --- | --- |
| `cargo check --workspace --all-targets` | 0 errors |
| `comments`, `dead-pub`, `dup-fn`, `swallow`, `test-bar`, `file-size` | 0 problems each |
| `agent-text` | ok |
| `021-size-check.py` | 0 over |
| engine `sim::` with the release tests | 52 of 52 |
| cli `sim_worker`, `sim_worker_end` | 12 of 12, 1 of 1 |
| app `simulation_tests` with the release tests | 4 of 4 |
| on the merge of `main` before it (c42af6074d): engine `netlist` 9, plugins 466, cli `mcp` 14, app `attach` 95 with the release tests, app `shell::plugins` 24, ax `query` 2 and `bounded` 12 | all pass |

One run of `sim_worker` on the last merge failed: `contract_a_cancel_ends_an_endless_analysis_at_once`, in its second half, which had a limit of 30 s with the start of the process. That run took 84 s in place of 17 s, right after a build. The log does not hold the numbers of the failed half, so the slow start is the likely reason and is not proven. The test now asks what matters: the analysis ends by its own timeout and not by the end of the call. With the timeout removed it fails.

## Note for the orchestrator

Unlocked IBIS runs on the PC use the user's own cache folder (`%LOCALAPPDATA%/KiCad/10.0/ibis`): the seats do not set `KICAD_CACHE_HOME`. My comparison runs before 02:45 on 2026-12-23 emptied and wrote its throwaway `.cache` files, as KiCad does at each IBIS netlist. The scripts now set a private cache.
