---
name: verify-save-recovery
description: Use before and after any change to how Kelvin saves, autosaves, closes or offers to recover a project (crates/app/src/autosave.rs, the save writer in crates/app/src/shell/saving.rs, crates/engine/src/vcs/ recovery_offer.rs, local_history.rs, autosave_write.rs, history_savers.rs, history_limit.rs, crates/engine/src/core/save.rs write_noting, crates/cli/src/recovery.rs, the history lock): it reruns the TLA+ models, the replay tests and the one-line breaks that prove unsaved work survives a crash at any step, a restore never overwrites newer files, the recovery offer shows exactly when there is something newer, Kelvin never says "saved" when it is not, and the history lock keeps a second process out.
---

# Verify save, autosave and recovery

## The properties

Five promises, each with the harm if it breaks:

1. **Unsaved work survives a crash at any step.** Kill Kelvin between any two writes of a save, an autosave, a restore or a close, and the next start still offers the newest unsaved work (`NoLostWork`). Harm: a user loses an hour of edits and nobody tells them it is in the history.
2. **A restore never overwrites newer files.** Restore replaces a file only when the file is still what the offer was made from, and it keeps a copy of everything it replaces (`NoClobber`, `RestoreNeverReplacesNewer`, `KeepsWhatItReplaces`). Harm: a file saved by the user or by another program a minute ago is replaced by an older draft.
3. **The offer shows exactly when there is something newer.** Never for work that is already saved (`OfferSound`), and a restore that stops half way leaves the draft on offer (`RestoreKeepsOffer`), and a draft never needs a mark made by luck (`DraftNeedsNoMark`). Harm: a dialog about work the user already has, or silence about work they do not.
4. **Kelvin never reports "saved" when it is not.** No Last_Save mark over content that is not what the files hold (`NoFalseSaved`). Harm: the offer logic trusts the mark, so a false mark hides real unsaved work or restores old content over a saved file.
5. **The history lock keeps a second process out** (`Exclusion`, `HolderHasFile`, `RemovesOnlyOwn`). Harm: two processes rewrite the project and the history at once.

## Run it

`docs/formal/save-recovery/verify.sh <tier>` is the one command. `model` and `deep` judge each line of a matrix file (`ok` or `violated`) and fail on any mismatch; the others compare with the expectation in the script or in `expected-mutations.txt`.

| Tier | What it runs | Where | Time |
| --- | --- | --- | --- |
| `model` | every line of `matrix.txt`: clean runs hold, each finding and each deliberate break gives a counterexample, each fix variant holds | any machine with Java 17; TLC jar `~/kelvin-build/tools/tla2tools.jar` | 4 min |
| `deep` | `matrix-deep.txt`: two crashes (MaxCrash 2), three token values (MaxTok 3) | the same | 25 min |
| `tests` | `cargo te vcs::` and `cargo test -p kelvin-app autosave::`; bug B's test (`#[ignore]`) must still fail | the PC (`pc-sh`, seat `PC_SEAT`, lane `LANE`) | 8 min |
| `unix` | the two Unix-only lock tests | this Mac, through `~/kelvin-build/lane-cargo` only | 2 min once built |
| `mutations` | each one-line break of the real code in `mutate.py` against `expected-mutations.txt`, in a scratch worktree | PC plus Mac | 40 min |

Quick path after a change: `model` and `tests`. Run `mutations` at a milestone, `deep` when the model changes. Never `--release`, never a test binary under `deps` by hand, never plain `cargo` on the Mac (AGENTS.md "This machine"). `verify.sh` builds the `pc-sh` prefix from `PC_SEAT` and `LANE`; set `BUILD_RUN` to replace it.

## Read a TLC result

Read every TLC result with `/statechart`, by name: it shows each invariant violation as its shortest path in plain words, and when a model passes it draws how the system moves between states. The view files `RecoveryProtocol.view.mjs` and `HistoryLock.view.mjs` in the same folder give it the words. Do not copy its commands or paths into this skill or its scripts. The reports of the findings (path in plain words, chart, TLC output) are kept under `docs/formal/save-recovery/findings/<name>/`.

A counterexample is a finding only after you replay it against the real code, as a test, one step per model action. If a step cannot happen in the code, the model is wrong: fix the model and say what was wrong. If every step happens, it is a bug in the code: report it with the steps in the code's words, and do not weaken the model or the property. The replay tests live in `crates/engine/src/vcs/tests_history.rs`, `tests_savers.rs` and `crates/app/src/autosave/tests.rs`.

## What each check covers

| Check | Verifies | Code it describes |
| --- | --- | --- |
| `RecoveryProtocol.tla` (one record `st`, one action per code step, a crash possible between any two) | the properties 1 to 4 for up to 2 files, 2 versions each (3 in `deep`), 1 crash (2 in `deep`), 6 commits (7 in `deep`), one outside writer; Unix and Windows lock behaviour; every deliberate break in `matrix.txt` (`blindsuppress`, `nojournal`, `norecheck`, `nobackup`, `tagold`, `frommem`, `noteafter`) fails the property it guards | open and offer: `vcs/recovery_offer.rs` `checked_recovery_offer`, `latest_marked_ancestor`, `under_autosave`, `written_by_an_unfinished_save`, `lock_offer`; restore and decline: `restore_offer`, `decline_offer`, `mark_as_saved_locked`, `drop_what_a_save_has_written_since`, `vcs/local_history.rs` `restore_locked`, `detached_backup`, `attach_backup`, `overlay_snapshot`, `disk_matches`, `tag_save_at_head`; autosave: `vcs/autosave_write.rs` `autosave_write`, `autosave_snapshot`, `note_the_files_under_the_autosave`, `kept_baseline`, `keep_baseline`; save: `crates/app/src/shell/saving.rs` (journal `note` before each write), `core/save.rs` `write_noting`, `crates/app/src/autosave.rs` `autosave_saved`, `commit_save`; `vcs/history_savers.rs` `run_registered_savers_and_commit`, `commit_in_background`; close: `close_project` in `local_history.rs` |
| `HistoryLock.tla` (3 processes, inodes, flock, a stale lock file) | exclusion, the holder has its file, a path is removed only by the holder of its flock, on Unix (fresh start 761,718 states, orphan start 159,068) and Windows (140,024); as merged the Unix model finds the two windows of the lock race (`findings/lock-race-unix/`); rules A and B (c6544c66e0) hold and each fails without it | `vcs/local_history.rs` `HistoryLock::acquire`, `hold`, `break_stale_lock`, `is_the_file_at`, `Drop`, `swap_lock_path` |
| replay tests | bug A, bug C (now fixed), bug B (ignored until fixed) | see "Known bugs" |
| `mutate.py` | the tests catch the break of fix A (a failed restore moves HEAD) and of fix C (the kept baseline is not read); the two breaks of the Unix lock (a refused flock ignored, the file identity unchecked) are caught by no test and only by `HistoryLock.tla` (`v-no-a`, `v-no-b`); `expected-mutations.txt` lists the result of each | anchors in `local_history.rs` and `autosave_write.rs` |

Sync commit: `30995a40d4`. Move this commit forward only after you have confirmed, by the maintenance steps below, that the verification describes the code at the new commit.

## When you change covered code

1. Run `verify.sh model` and `verify.sh tests` before the change (green, except the known bug) and after it.
2. If a test or the model fails, replay it as above: bug or drift.
3. A change that adds, removes or reorders a write, a lock, a mark, a tag or a record in the save, autosave, restore, decline or close path: change `RecoveryProtocol.tla` to match (one model step per code step, names from the code), add the new crash points to the run, and add a deliberate break for the new step to `matrix.txt`.
4. A change to `HistoryLock`: change `HistoryLock.tla`, run the lock lines of `model`, and run `verify.sh unix` on the Mac.
5. A new `.history/kelvin-*` record or a new place that moves HEAD or a Last_Save tag: model it the same way, and say in `docs/deviations.md` that no commit, message or tag changed.
6. Bring the verification back in line after changes that skipped this skill with `/maintain-formal-verification-skill`.

## Known bugs

- **B: a save that does not write every open document leaves the draft of the other one unprotected until the next autosave** (`PartialSaveKeepsDrafts`, finding `partial-save-buries-draft`). `commit_save` (`crates/app/src/autosave.rs`) commits the save with the saved text of an unsaved sheet and tags it Last_Save, on top of that sheet's draft; the new draft is written afterwards. A kill in between, or a failed write, leaves HEAD on the mark and no offer. Test: `autosave::tests::library_save_kill::a_kill_between_the_mark_of_a_library_save_and_the_new_draft_of_the_unsaved_sheet_still_offers_the_sheet` in `crates/app/src/autosave/tests/library_save_kill.rs` (`#[ignore]`; `cargo test -p kelvin-app library_save_kill -- --ignored`). The model shows the fix (`Fixes={"atomicdraft"}` holds): build the save commit and the new draft as objects, move HEAD once to the draft, tag the save commit by hash. It needs the commit pipeline of `vcs/history_savers.rs` (`commit_in_background`, the tag in `run_registered_savers_and_commit`) and `autosave_write` split into build and move steps, which is more than the save path in `autosave.rs`; remove the `#[ignore]` with the fix.
- Fixed in this series: A (a failed restore hid the draft: `restore_locked`, de7c24180c), C (a refused baseline mark was dropped: `autosave_write`, 5b32d28437), the history lock race (c6544c66e0).

## What this does not cover

- Bounds: 2 files, 2 or 3 versions, one outside writer, 1 or 2 crashes, up to 7 commits. No proof for larger projects or unbounded sequences.
- The model has one session at a time and one outside writer. A second Kelvin working on the same project is covered only for the lock (`HistoryLock.tla`); the project claim lock and the window between `commit_save` and `tag_save` (another process commits there and gets the mark) are not modelled.
- Assumed perfect: change detection by file stamps and hashes (`moved`, `stamp`), `opened` meaning every project file, git commands that either finish or do not run at all, atomic file renames.
- Left out: the file-based autosave mode (`_autosave-*` copies, `find_stale_autosave_files`), the overlap of an autosave and a save thread, an edit made while an autosave job runs, the CLI path `crates/cli/src/recovery.rs` (it shares `autosave_write` and the restore, so fixes A and C reach it, but its own `settle` and the lack of a save journal are not modelled), history size limits (`history_limit.rs` holds the lock for compaction and trim; not modelled).
- Not replayed on this Mac or the PC: Unix lock windows have no deterministic test (they need a pause inside `hold` or `break_stale_lock`). `expected-mutations.txt` lists which breaks of the lock no test catches; only the model does.
- A restore whose outside write lands between `disk_matches` and the per-file copy replaces that file (backed up first); it is the accepted race of KiCad's design and is shown by the model with `QuietRestore=FALSE`.
- By design, the offer is not shown when every file of the draft was written over on disk after the autosave (`written_over_since`); the draft stays in history.
