# 0.2.2 lane suspect-bugs: two suspected races from the formal-verification scout

Branch `022-suspect-bugs`, seat `seat-app1` (app test), the Mac through `lane-cargo` (the Unix-only engine test). Evidence under `~/kelvin-build/022/suspect-bugs/`. Source of the suspects: `~/kelvin-build/022/fv-targets.md`, S1 and S3. The third suspect (S2, two claimants taking a dead owner's project lock) belongs to lane 022-fv-lock and is not touched here.

## (a) Agent Bar: `Turns::write` against the idle watcher (S1)

Finding: real. `Turns::write` checked `stdin.is_none()`, released the lock, then set `busy` and `since`; `close_when_idle` read `busy` and `since` without the lock and then took the input. A watcher that ran between the check and the mark closed the input; `write` then returned `Ok`, set `busy`, and the writer thread found no input and wrote nothing. The agent saw end of input and exited, so the person's prompt was gone and the turn ended as "stopped without an answer". The window is a few instructions wide and opens only when the person sends while the 5 minute idle limit expires, but nothing closes it.

Test: `a_prompt_written_as_the_idle_watcher_closes_the_input_is_delivered_or_refused` (`crates/app/src/shell/agentbar/run.rs`, bottom). A test-only pause (`at_gap`, a thread-local closure, compiled only under `cfg(test)`) sits in `write` where the old code had checked the input but not yet marked the turn busy (in the fixed code: right after the check-and-mark block, so a mark that moves back out of the block is caught too). The test runs `close_when_idle` with a zero limit at that point, so the interleaving is the same on every run. The real child is a Python agent that answers every line it reads; the test then asserts that `write` returned an error (the bar starts a fresh process in `warmed`) or that the agent heard the line.

Fix: `write` checks the input and marks the turn under one hold of the input lock; `close_when_idle` takes the lock first and decides and closes under it. Either the watcher closes the input first and `write` returns `BrokenPipe` (`warmed` in `agentbar/mod.rs` then falls through to a fresh `Process::start`, which resumes the conversation by its session id), or `write` marks first and the watcher sees `busy` and leaves the input alone. No new state, 6 changed lines.

Not covered by a test: the second interleaving (the watcher decides "idle", `write` then checks and marks, the watcher closes before the writer thread writes). It needs a pause inside the watcher's locked section, and a second pause point for one more interleaving was judged more hook than it earns. The fix excludes it by the same lock: the watcher holds the input lock from its decision to its close, so `write` waits for it and then sees a closed input.

## (b) Local history: the 300 s stale-lock break against a live holder (S3)

Finding: real on macOS and Linux. `HistoryLock::acquire` removed `.repo.lock` when its modification time was more than 300 s old, whoever held it. The lock file is written once at creation, so a holder that runs longer than 300 s (`restore_locked` runs a pre-restore backup commit, an extraction and a per-file copy under the lock) loses it to the next `acquire`, and the first holder's `Drop` then removes the second process's lock file. On Windows the holder keeps the file open without delete sharing, so the removal fails by itself; nothing changes there.

Test: `a_history_lock_that_a_live_holder_has_kept_past_the_stale_limit_is_not_taken_by_a_second_process` (`crates/engine/src/vcs/tests_history.rs`, `cfg(unix)`). No clock exists in the code (the age is the file's modification time), so the test sets the lock file's modification time 301 s back, which is exactly what a holder that has held for 301 s leaves behind. Failed on main's code on the Mac: `a second process took the lock while its holder still ran` (`b-red.keep.log`). A second test, `a_history_lock_left_by_a_holder_that_died_is_broken_after_the_stale_limit` (all platforms), pins that KiCad's stale break still works for a lock with no live holder. It passed before the fix and has to keep passing.

Fix chosen: an exclusive `flock` (`File::try_lock`) that the holder keeps on the open lock file; a breaker removes an old lock file only when it can take that `flock` itself. Why not the alternatives: a heartbeat that refreshes the modification time needs a thread per lock and still loses the lock when the holder stalls for a while; a process id in the file can be reused by an unrelated process after a crash, which would block history for good. The operating system drops the `flock` on exit, so a crashed holder's lock is still broken after 300 s (KiCad's behaviour) and a running holder's never is. On a file system without `flock` the age rule stands alone (the claim error is ignored; the probe treats any error other than "would block" as no holder).

Deviation: new entry in `docs/deviations.md` ("Local history: a lock whose holder is alive is not stale"), reason class "loses or corrupts work". Named here for the orchestrator.

Residual (not part of the brief): two processes that both find the same dead holder's stale lock can still race between the probe and the removal; that race exists in KiCad and in the old code.

## Gate numbers

Break-checks (one changed line each, then restored):

| Test | Mutation | Result |
| --- | --- | --- |
| Agent Bar test, old logic (red commit `462f87e381`) | none: main's `write` | FAILED on the PC: `write reported success but the prompt never reached the agent (it heard "")` (`a-red.keep.log`) |
| Agent Bar test, fixed code | `busy.store(true)` moved after the pause again | FAILED on the PC with the same message (`a-green-and-break.log`) |
| live-holder test, old logic (commit `380d31e389`) | none: main's `acquire` | FAILED on the Mac: `a second process took the lock while its holder still ran` (`b-red.keep.log`) |
| live-holder test, fixed code | the holder's `try_lock` removed | FAILED on the Mac, same message |
| dead-holder test, fixed code | the breaker's probe never lets it break | FAILED on the Mac: `a lock older than the limit with no live holder must be broken` |

Existing filters of the touched modules, after the fix:

- `cargo test -p kelvin-app shell::agentbar::` on the PC: 26 passed, 0 failed, 2 ignored (includes the warm-agent tests and `an_agent_left_idle_closes_its_own_input_and_exits_but_a_busy_one_is_left_alone`).
- `cargo te vcs::` on the PC (Windows): 125 passed, 0 failed, 4 ignored.
- `cargo test -p kelvin-engine vcs::` on the Mac (through `lane-cargo`): 126 passed, 0 failed, 2 ignored (includes the Unix-only live-holder test and `a_history_being_swapped_can_be_renamed_and_keeps_other_writers_out`).
- `python3 ~/kelvin-build/021-size-check.py`: 0 over.
- On the PC once: `cargo check --workspace --all-targets` (no error, no warning in the touched files), `cargo xtask comments` 0, `dead-pub` 0, `dup-fn` 0, `swallow` 0, `test-bar` 0 (`gates.log`).

Logs: `~/kelvin-build/022/suspect-bugs/` (`a-red.keep.log`, `a-green-and-break.log`, `b-red.keep.log`, `b-green.log`, `green-pc.log`, `gates.log`).

## For the orchestrator

- New deviation (written in `docs/deviations.md` in the same series, as the brief asked): a history lock whose holder is alive is not stale. Reason class: loses or corrupts work. Say so if you want it handled differently.
- The Windows path of the history lock is unchanged and had no live-holder test: the removal of an open lock file already fails there.
