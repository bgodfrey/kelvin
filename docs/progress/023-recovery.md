# 023-recovery: two save-recovery faults and two updater faults

Branch `023-recovery` from local `main` ccf95be0ec. PC seat `seat-router`. Evidence `~/kelvin-build/023/recovery/`.

| Fault | Replay (failed before the fix) | Fix |
| --- | --- | --- |
| 1 `finding-newer-after-interrupted-restore` | `vcs::tests_history::a_restore_killed_before_its_commit_...` (`replay-save-before.log`: the next offer had `changed_since: []`) | a55ec1d66a: `attach_backup` builds the "Restored from" commit before HEAD moves |
| 2 `finding-false-mark-after-orphan-lock` | `autosave::tests::a_save_whose_baseline_mark_the_left_over_lock_refused_...` (`replay2-before.log`) | 707b4ac46e: `mark_the_files_as_opened` |
| 3 updater finding C | `update::tests::a_partial_download_that_a_power_cut_damaged_...`, `a_bad_file_is_still_refused_after_one_fetch_from_the_start` (`run3.log`) | refetch once from zero when the download was resumed (`update/mod.rs`) |
| 4 updater S4, real | `update::side::tests::a_version_marked_bad_while_a_copy_of_it_is_still_starting_...` (`run3.log`) | `tidy` keeps a bad version while its mark is younger than `LIMITS.confirm` (`update/side.rs`); the launcher is unchanged |

S4 is real: Windows lets a folder be renamed and removed while a program in it runs without a presence lock (probe with a copy of `ping.exe`).

Head of the code: 66263b5762. Commits 6561370395 (save model switches), 6dd74caa68 and 7771e86081 (the refused-mark tests, now in `crates/app/src/autosave/tests/refused_mark.rs`), 9260f519cb (fault 3), 66263b5762 (fault 4).

## Break checks (one-line break, the named test failed)

- Fault 1: `commit_over` returns `None` (`breaks.log`).
- Fault 2: the saver ignores `unmarked` (`breaks.log`); `mark_the_files_as_opened` without `kept_baseline` (`b3.log`).
- Fault 3: `resumed = false`, both download tests (`breaks.log`).
- Fault 4: the age check against `Duration::ZERO` (`breaks3.log`).

## Models

- Updater: all 28 rows as expected (`upd-model.log`); `spawned`, `refusal`, `orphan`, `orphanpower` still violated, their fixed rows hold.
- Save: all rows of `matrix.txt` (`tlc-after`) and `matrix-deep.txt` (`save-deep.log`) as expected.

## Gates on seat-router (`gates.log`, exit 0 each)

`cargo check --workspace --all-targets`; xtask `comments`, `dead-pub`, `dup-fn`, `swallow`, `test-bar`, `file-size`; `update::` 94 passed; `vcs::` 134 passed, 4 ignored; app `autosave::` 43 passed, 1 ignored; `kelvin-launcher` 7 passed. `021-size-check.py`: 0 over.

## Unix

- The Mac mini had 3.1 GB free (floor 3 GB), so nothing was built there.
- WSL on win-pc instead: engine `vcs::` and `update::`, 246 passed, 2 ignored, with `--test-threads=1` (`linux4.log`).
- With parallel test threads, `update::` tests fail at random on Linux with a busy lock, on this branch and on unchanged main (`linux3.log`). Not fixed here. The likely cause, not proven: a child process spawned by one test briefly inherits another test's lock.
- Not run on Unix: the app's two fault-2 tests (the app crate was not built in WSL).

## Not covered

- A copy that takes longer than the launcher's confirm limit to hold its presence lock (fault 4).
- The launcher crate is unchanged.
