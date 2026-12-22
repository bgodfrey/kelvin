# 0.2.2 lane fv-save: formal verification of save, autosave and the recovery offer

Branch `022-fv-save`, seat `seat-app2` (PC), the Mac through `lane-cargo` (Unix-only lock tests). Evidence under `~/kelvin-build/022/fv-save/` (TLC outputs in `tlc-final/` and `tlc-deep/`, test logs `replay3.log`, `replay-app.log`, `fixes1.log`, `breaks1.log`, `mac-lock.log`, mutation sweep in `verify/`). Skill: `.claude/skills/verify-save-recovery/SKILL.md`. Models and the one command: `docs/formal/save-recovery/` (`verify.sh`).

Target: rank 1 of `~/kelvin-build/022/fv-targets.md`: crash-safe save, autosave and recovery offer.

## What is checked

TLA+ with TLC 1.7.4 (Java 17). Two models:

- `RecoveryProtocol.tla`: one session of Kelvin on one project with 2 files, a crash between every pair of writes, one outside writer, Unix and Windows lock behaviour. One model action per code step (names in the file point to the function). Properties: `NoLostWork`, `RestoreKeepsOffer`, `PartialSaveKeepsDrafts`, `DraftNeedsNoMark`, `OfferSound`, `NoClobber`, `KeepsWhatItReplaces`, `RestoreNeverReplacesNewer`, `RestoreCanLock`, `NoFalseSaved`. Seven deliberate breaks, each fails the property it guards. Three fix variants (`detachedbackup`, `atomicdraft`, `keepbase`) hold, alone and together.
- `HistoryLock.tla`: three processes, inodes, flock, a stale lock file, Unix as merged in 6e8571f2da, Windows. Properties: `Exclusion`, `HolderHasFile`, `RemovesOnlyOwn`.

## Bounds and numbers (final run, 2026-12-21)

| Run | Result | Distinct states |
| --- | --- | --- |
| clean NoLostWork, Unix | holds (known classes exempt, see below) | 296,817 |
| clean NoLostWork, Windows | holds | 157,661 |
| NoFalseSaved, Windows | holds | 157,661 |
| KeepsWhatItReplaces, NoClobber, RestoreNeverReplacesNewer (QuietRestore) | hold | 296,817 each |
| fixed (all three fixes) NoLostWork | holds | 311,067 |
| deep: NoLostWork Unix, MaxCrash 2, MaxCommits 7 | holds | 1,610,396 |
| deep: NoLostWork and NoFalseSaved Windows, MaxCrash 2, MaxCommits 7 | hold | 593,658 each |
| deep: all three fixes, MaxTok 3, MaxCommits 7, NoLostWork | holds | 7,266,103 |
| lock, Unix as merged | Exclusion, HolderHasFile and RemovesOnlyOwn violated (finding) | 11,795 / 5,223 / 5,027 at the stop |
| lock, Unix, orphan start | Exclusion violated (finding) | 5,735 at the stop |
| lock, Unix, rules A and B | all three hold | 761,718 |
| lock, Unix, rules A and B, orphan start | hold | 159,068 |
| lock, Windows | Exclusion and HolderHasFile hold | 140,024 |
| lock break variants | `noflock` (code before 6e8571f2da), `v-no-a`, `v-no-b`, `v-no-c`, `winshare` each violated | up to 55,000 |

Every line of `matrix.txt` (42) and `matrix-deep.txt` (4) matched its expected outcome in the last run.

"Known classes exempt": `NoLostWork` exempts three states that are findings with their own property: a restore that stopped after its backup commit (`buried`, bug A), a save commit over a draft (`shadowed`, bug B), a draft with no mark behind it (`unmarked`, bug C). Each has its own property that fails on the unfixed model and holds on the fixed one. A run with all three fixes holds `NoLostWork` with the exemptions in place.

## Findings

| | Finding | Status |
| --- | --- | --- |
| A | `restore-buries-draft`: a restore whose overlay stops after the pre-restore backup commit leaves HEAD on the backup, and the draft is never offered again | fixed, de7c24180c, test `a_restore_that_fails_after_its_backup_commit_leaves_the_draft_offered` |
| B | `partial-save-buries-draft`: a save that leaves a document unsaved marks HEAD over that document's draft; the new draft comes after | **confirmed, not fixed**, test `a_kill_between_the_mark_of_a_library_save_and_the_new_draft_of_the_unsaved_sheet_still_offers_the_sheet` is `#[ignore]` |
| C | `draft-needs-a-mark`: a baseline mark that the lock refused is dropped and the drafts have no mark | fixed, 5b32d28437, test `an_autosave_after_a_baseline_mark_that_the_lock_refused_is_still_offered` |
| L | `lock-race-unix`: two windows in the merged flock lock let two processes both be inside | fixed, c6544c66e0, model only (no deterministic test) |
| D | `restore-blocked-by-lock` (Unix): a crash while holding `.repo.lock` makes Restore and Decline fail with "History repository is locked" for up to 300 s | faithful to KiCad, not changed; the model shows it, Windows does not have it |
| E | `offer-for-saved-work`: a crash between the save commit and its tag plus an outside write shows the warning form of the offer for work that is already saved | low, not changed |
| F | `false-mark-after-lock-failure` (Unix): after a crash between the baseline commit and its tag, a refused baseline mark in the next session makes the save commit hold old content for an unwritten document | removed by the fix of C and its twin in `commit_save` (a refused baseline mark is kept); not separately replayed, no deterministic test (the lock must be busy for the mark and free for the commit) |

Why B is not fixed: the fix the model verifies builds the save commit S and the new draft D' as objects and moves HEAD once to D', tagging S by hash. The commit pipeline (`commit_in_background`, the tag inside `run_registered_savers_and_commit`, `autosave_write`) moves HEAD and tags inside the same function, so the change reaches the engine's commit pipeline, not only the save path in `autosave.rs` (the orchestrator's limit). The test is committed `#[ignore]` with the reason in its attribute.

## Decisions

- The history lock fix is rules A and B of the orchestrator's message (no permanent lock file). Only `WouldBlock` from the holder's own `try_lock` refuses the lock; another error (a file system without flock) leaves the lock to the age rule, as merged. Rule C (remove the path only while holding the flock) is already true: the body of `Drop` runs before the handle closes. The model variant `v-no-c` (unlock first) fails.
- Fix C writes `.history/kelvin-pending-baseline` (first line: the process id; then `blob<TAB>path`). It is read only by the process that wrote it, removed when the mark succeeds, and does not change any commit, message or tag. Same class as `kelvin-save-journal` and `kelvin-disk-under-autosave`. Flagged to the orchestrator; no deviation entry because `autosave_write` is not a port of KiCad behaviour.
- Fix A needs a deviation entry (written, same commit): KiCad's `RestoreCommit` moves HEAD to the backup commit at once.
- The git helper `Git::with_index` and the split of `Repo::commit_index` into `write_commit` and `move_head` serve fix A only.

## Remaining and not covered

See "What this does not cover" in the skill. The one open bug is B.

## Gate results

On seat-app2 at 30995a40d4 (log `~/kelvin-build/022/fv-save/final2-pc.log`, tests tier in `verify-tests.log`):

| Gate | Result |
| --- | --- |
| `cargo te vcs::` | 127 passed, 0 failed, 4 ignored |
| `cargo test -p kelvin-app autosave::` | 40 passed, 0 failed, 2 ignored (one is bug B) |
| bug B test with `--ignored` | fails, as it must (known bug) |
| `cargo check --workspace --all-targets` | exit 0 |
| `cargo xtask comments`, `dead-pub`, `dup-fn`, `swallow`, `test-bar`, `file-size` | 0 problems each |
| `python3 ~/kelvin-build/021-size-check.py` (Mac) | 0 over |
| Mac, `lane-cargo 022-suspect-bugs test -p kelvin-engine --lib vcs::` | 128 passed, 0 failed, 2 ignored (includes the two Unix lock tests, the tests of fixes A and C) |
| Mac, `lane-cargo ... check -p kelvin-app --all-targets` | compiled (log `mac-check-app.log`) |

Break-checks of the fixes (one changed line, seen failing, restored): fix A, `restore_locked` moves HEAD when the overlay fails: `a_restore_that_fails_after_its_backup_commit_leaves_the_draft_offered` FAILED (`breaks1.log`); fix C, `autosave_write` does not read the kept baseline: `an_autosave_after_a_baseline_mark_that_the_lock_refused_is_still_offered` FAILED (`breaks1.log`); the lock rules A and B: no test can fail (they need a pause inside `hold`); the model fails without each (`v-no-a`, `v-no-b`). Fix of `commit_save` (keeps a refused baseline): no deterministic test, model only (`keepbase` in the `hb_*` steps).

The replay tests failed on the unfixed code before each fix: `replay3.log` (A, C) and `replay-app.log` (B).

## Later

Findings not confirmed or not changed, written down only: D (a crash while holding `.repo.lock` blocks Restore for up to 300 s on Unix, KiCad behaviour), E (a warning-form offer for work already saved, after a crash between a save commit and its tag), the window between `commit_save` and `tag_save` where another process's commit gets the mark (needs the project claim lock; lane 022-fv-lock), the CLI path `crates/cli/src/recovery.rs` (own `settle`, no save journal), the file-based autosave mode, history size trimming under the lock. Mutation tier, run cold from the skill in a scratch worktree (`verify/mutation-summary.txt`, `verify2/`): control passes; the break of fix A is caught by `a_restore_that_fails_after_its_backup_commit_leaves_the_draft_offered`; the break of fix C by `an_autosave_after_a_baseline_mark_that_the_lock_refused_is_still_offered`; the two breaks of the Unix lock are caught by no test (model only). A first run of the A break hit "extern location for kelvin_launcher does not exist" and read as uncaught; the sweep now runs `cargo clean -p kelvin-launcher` first and reports a failed build as invalid. One-line breaks of the real code for the save journal (`write_noting` without `note`), the recheck under the lock (`lock_offer`) and the disk check in `overlay_snapshot` were written but their runs were cut by a PC network drop; they are not in `mutate.py` until they have run.
