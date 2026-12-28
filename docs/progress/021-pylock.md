# 021-pylock: pcbnew.LoadBoard of an open board is refused by Kelvin's project lock

Branch `021-pylock`, PC seat `seat-app2`. Evidence: `~/kelvin-build/021/pylock/`.

## Cause

Each `pcbnew.LoadBoard` starts its own `kelvin api serve`, and each server took the project lock (`crates/ax/src/claim.rs`). A second `LoadBoard` of the same project while the first board lived found the lock held by a live process (the first server) and was refused as "open in Kelvin". Reproduced on the Mac (`LoadBoard` twice, same path, with and without a `.kicad_pro`) and on the PC (break 1 below).

KiCad's bar: `SETTINGS_MANAGER::LoadProject` loads a project once per process (`m_projects`), so a second `LoadBoard` in the same process never meets its own lock. Its standalone `LoadBoard` returns a new board read from disk each time, so reusing the live session would be wrong (edits on one board would show on the other).

## Fix (decision)

The servers of one scripting process share one project lock, as KiCad's process does:
- `kelvin api serve --lock-held-by-parent` takes no project lock (`crates/ax/src/cli/api.rs`).
- `pcbnew/_session.py` keeps a claim per project (the `.kicad_pro` beside the file, else the file, as `claim::take` does). The first server of a project takes the lock and is the holder. A later server of the same project, while the holder process lives, starts with `--lock-held-by-parent`. Closing the holder's board while other boards of the project live keeps the holder process running, so the lock stays; the last close stops the holder too.
- A window (the app, another user, another process) that holds the lock still refuses `LoadBoard`.

Rejected: reusing the live session for the same path (not KiCad: boards must be independent); releasing the lock early (leaves the project open in a script unprotected); OS-level shared-lock counting in `Lockfile` (changes engine lock code used by the app, larger).

## Stale locks

- Python killed with SIGKILL on the Mac after `LoadBoard`: the server sees EOF on stdin (`--exit-on-eof`) and removes its lock files; no lock left.
- A server killed hard leaves its lock file, but no live process holds it, so the next `claim::take` overrides it (`held_by_other_process` is false, `is_locked_by_me` is true). No fix needed.

## Test

`crates/cli/tests/api_serve.rs::a_script_loads_one_board_twice_and_saves_it_twice_while_a_window_on_it_is_still_refused`: the real `pcbnew` package against the real `kelvin`: a separate server (the window) makes `LoadBoard` refuse; then `LoadBoard` twice; the lock stays after the first board closes and is gone after both close.
- PC, seat-app2: `api_serve` 5 passed.
- Break 1 (`joined = False`): fails, the second `LoadBoard` is refused (the original bug).
- Break 2 (holder not kept): fails, `first closed, lock kept: False`.
- Restored: passes.
- Python suite on the Mac (`crates/api/python/tests`, 9 files): all OK.

## Gate

Before (orchestrator, main): `pcbnew-compare --extra pic_programmer`: 17000 calls, 524 equal, then Kelvin's side exits 1 on the second `LoadBoard`.
After (seat-app2, this branch): `pcbnew-compare: 16999 calls, 16998 equal, 1 different, 0 missing`; both child sides exit 0. `issue19.pad_set_net_new_net` is equal. Log: `~/kelvin-build/021/pylock/gate-1.log`.

The one difference, for the orchestrator (not a lock fault, outside this lane):
- `pf.new` (`xtask/fixtures/pcbnew/pyapi_notes_b_calls.py`): KiCad's `PRETTIFIED_FILE_OUTPUTFORMATTER` creates its temporary `o_pf_a.kicad-save-*` when constructed; Kelvin's `_PendingFile` (`crates/api/python/pcbnew/_formatter.py`) writes nothing before `Finish`. The listing then differs: oracle `["o_pf_a.kicad-save"]`, Kelvin `[]`. It was hidden on pic_programmer before, because the run stopped at call 524.

## Checks

- `cargo check --workspace --all-targets`: Finished, no errors.
- `cargo xtask comments`, `dead-pub`, `dup-fn`, `swallow`, `test-bar`: 0 each.
- `python3 ~/kelvin-build/021-size-check.py`: 0 over.

## Not proven

- The full gate (not `--extra`) and boards other than pic_programmer were not run.
- A script on macOS or Linux with the real `kipy` against a new build: the regression test ran on Windows with the PC's `python`; on the Mac only the old binary was available, so only the reproduction and the Python unit suite ran there.

## Status

Done.
