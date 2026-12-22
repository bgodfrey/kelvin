# 022-fv-update

Brief: `~/kelvin-build/briefs/022-fv-common.md`. Target: rank 2 of `~/kelvin-build/022/fv-targets.md` (updater and launcher). Branch `022-fv-update` from `t3/fv-update-crash-model` at 992f6d5831 (same tree as main). PC seat `seat-eng`. Evidence: `~/kelvin-build/022/fv-update/`. TLC: `~/kelvin-build/tools/tla2tools.jar`, Java 17. Area name: `update-launch`.

Promise (from the order): after any crash, power loss or kill at any step of a download, verify, install, swap or tidy, Kelvin starts, on the old version or the new one, never neither; a user's file inside the install folder is never deleted; a version is never installed backwards.

## State

- Started 2026-12-21 14:13.
- Read: `update/{side,journal,swap,bundle,trust,target,mod}.rs`, `launcher/{layout,launch,version}.rs`, `docs/progress/021-updater.md`, the finished example (`022-drc-formal`: `verify-incremental-drc` skill and `docs/formal/incremental-drc/`).

## Decisions

1. Two models. `UpdaterLaunch.tla` is the Windows and Linux side-by-side flow (`side::stage`, `side::install`, `side::tidy`, the launcher's `run_gui`, the apps' marks and presence locks). `MacSwap.tla` is the macOS flow (`bundle::install`, `swap::run`, `bundle::recover_in`). The two flows share only `journal::lock` and the marks.
2. The launcher crate gets no crash injection: it keeps no state between steps except marks and the OS presence locks, and AGENTS.md keeps it unchanged unless it must change. The launcher's steps are in the model (it can die at every step) and the real-code replay uses the engine side of every counterexample.
3. Crash injection in the real code: the existing `failpoint(step)` of `side.rs` (env `KELVIN_UPDATE_CRASH_AT`, three steps) grows to every step of the model; a test-only gate lets a test replay a counterexample as a schedule of named steps across two threads.

## Findings

Replayed against the real code (each has a failing test committed first, then the fix in its own commit):

1. **Bug 1, ok and bad written by two copies of one pending version (launcher).** Two launcher runs spawn the same pending version; one copy dies and its launcher writes `bad` and a line in `refused.txt`; the other copy opens and writes `ok`. `standing` read bad before ok, so the next start skipped the new version, tidy retired its folder, and `refused.txt` kept the release from being offered: the user stays on the old version. Test `launch.rs a_version_that_one_copy_failed_to_open_while_a_second_copy_of_it_opened_is_confirmed_and_is_not_left_bad`: failed before the fix (left Bad, right Confirmed). Commits: test 0f83951b0b, fix 62e63a87d7 (`layout.rs` only: `standing` reads ok before bad; `mark_bad` rechecks ok after writing and takes back the bad mark and the refusal line; `confirm` takes back bad and the refusal after writing ok). The launcher is never replaced by an update (docs/release/updates.md), so 0.2.0 and 0.2.1 installs keep the old `standing`; the new app's `confirm` clears their bad mark in the order [bad, then ok]. The order [ok, then bad by an old launcher] stays stuck on an old launcher until its files are replaced by hand (said in docs/release/updates.md). Break-checks (each failed the named tests): old precedence, no recheck in `mark_bad`, no forgive in `confirm`, forgive keeps the bad mark, forgive keeps the refusal, `mark_bad` a no-op (6 existing tests fail, so a real failure still ending bad is pinned already).
2. **Bug E, an empty `retired-<id>` after a kill.** A kill between `create_dir(retired-<id>)` and writing `from` leaves an empty folder that `resume` skips for good (no record, "not a folder that Kelvin made"). Replayed by the cleanup kill sweep at step `retire-home`. Commits: test 1da3516c45, fix 0af8106cc6 (`resume` removes an empty home with `remove_dir`, which fails on a non-empty one). No user file is at risk.
3. **Bug A, a kill during the final delete of a retired folder.** `settle` removed `retired-<id>` with `remove_dir_all`, which deletes `from` before `unit` on NTFS; a kill in between leaves `unit` partly deleted with no record, so `resume` leaves it for good (a leaked unit, up to about 300 MB; no user file, because `settle` deletes only after the file list matches). Replayed with a real child process that runs `settle` on a 6,000-file unit and is killed by the parent at the first deleted subfolder. Commits: test 8ec449c35b (ignored), fix bb81fa24e0 (`condemn`: rename `unit` to `deleting`, remove it, then remove the record; `resume` finishes a `deleting` folder under a live record). The kill sweeps now cover the rename (`unit-condemned`), the first and the last subfolder, and the record removal (`unit-removed`). Break-checks (each failed the named sweeps on the PC, then restored): `settle` deleting the home directly (the child-process sweep and the cleanup sweep fail), `resume` ignoring `deleting` (both fail, the cleanup sweep at `unit-condemned`), `resume` keeping an empty home (the cleanup sweep fails at `retire-home`). The orchestrator's updates.md line for old launchers is c07a539111.

Model only (a power cut cannot be replayed on the real code):

4. **Bug B, `retire` wrote `from` without syncing (fixed, model only).** `FromDurable=FALSE`: a power loss shortly after the move lost the record, which strands the old folder and any user file in it silently. Model row `orphanpower` violated (339,844 distinct) before, `orphanpowerfix` holds (343,576) after. The orchestrator approved the fix without a test (a power cut cannot be replayed deterministically): `write_record` in `side.rs` writes `from`, `sync_all`, then `sync_dir` of the retired folder and of the state folder, before `retire` moves anything. The model assumes only that the record is durable before the move; the two directory syncs make the record's own folder entry durable too. cargo check, `cargo te update` (119 passed, 5 ignored), `cargo test -p kelvin-launcher` (7 passed), `comments` and `test-bar` at 0 on the PC.
5. **Finding C, a damaged `.part` after a power loss.** `PartSynced=FALSE`: the resumed download fails its hash and `prepare()` refuses the release for good (the app never downloads a refused version). Model row `refusal` violated, `refusalfix` holds. Fix when wanted: on a hash mismatch of a resumed download, delete `incoming.part` and fetch once from zero before returning `Rejected`. Not fixed: no test of it fails today (it needs a damaged `.part` served through the loopback test server), later.
6. **S4, a spawned copy of a version that was just marked bad.** In an earlier configuration (`pre0`: a copy of the oldest version running its own cleanup) `retire` moved the folder of a Bad version while a copy of it, spawned before the mark, had not joined yet (`SpawnedFolderPresent` violated, 28-step trace in `tlc/pre0.out`). In the final matrix (the already open copy has run its cleanup, three copies) `pre-SpawnedFolderPresent` holds over 30,005,342 states, so the window is not reached there; it is not replayed on the real code and stays open.

Design observations, not bugs: on macOS a new version that cannot open is not rolled back (Sparkle model, the old bundle is in `previous/`); a window that opens and stops before the first frame marks the version bad by design.

## Model results (TLC 1.7.4, Mac, Java 17, 14 cores)

Every row below is in `docs/formal/update-launch/matrix.txt` and `expected-model.txt`; `verify.sh model` reruns them (about 40 min, `JOBS=3`), `verify.sh quick` the small ones (4 min). Counts are distinct states; a violated row stops at the first counterexample, so its count is the state count at that moment. Outputs and counterexamples: `~/kelvin-build/022/fv-update/tlc/<row>.out`.

| Row | Result | Distinct states | What it shows |
| --- | --- | --- | --- |
| clean | holds | 339,272 | all invariants but the two power-loss ones, 2 copies, 1 launcher run, 1 kill or power loss |
| clean3 | holds | 8,639,552 | the same with 3 copies |
| clean2l | holds | 3,658,526 | the same with 2 launcher runs |
| pre-RunningFolderPresent, pre-SpawnedFolderPresent, pre-OpenedNotBad | holds | 30,005,342 each (one space) | three installed versions (the newest pending, the middle confirmed), an old copy open, 3 copies, 2 launcher runs, 1 kill or power loss |
| okbad | violated | 1,367,552 | bug 1 before the fix: 21-step counterexample |
| badreach | violated | 1,861,139 | the opposite rule is reachable: never opened, bad, refused, retired, no crash, 43 steps |
| orphan / orphanfix | violated / holds | 99,922 / 100,300 | bug A before and after |
| orphanpower / orphanpowerfix | violated / holds | 339,844 / 343,576 | finding B without and with a synced record |
| refusal / refusalfix | violated / holds | 4,297 / 328,789 | finding C without and with synced `.part` chunks |
| nosync, nomark, noclaim, noprevious, nocheck, backwards | violated | 65,813 / 57,919 / 36,246 / 189,718 / 341,100 / 88,456 | each deliberate break of the code fails its named invariant |
| nolock-all | holds | 25,620,620 | install and cleanup without `state/lock` still hold the four rules: the model does not need the lock for them |
| mac-all | holds | 3,545,600 | macOS: 3 copies, 2 kills, 2 user files, one earlier entry in `previous/` |
| macnorecheck, macnoseal | violated | 23,746 / 8,783 | the helper without its second version recheck; `retire` without the seal check |

Bug 1 in particular: `okbad` (the code before the fix) violates `OpenedNotBad`; the fixed code holds `OpenedNotBad` over 30,005,342 distinct states (Prefilled, MaxApps=3, MaxLaunch=2, MaxCrash=1, MaxPrep=0; an earlier run of the same space before two small model edits counted 30,252,384 distinct, 142,559,277 generated, depth 64). The opposite rule, a version that no copy opened ends marked bad, refused and retired, is reachable (`badreach` violates `BadIsReachable` with a 43-step trace and no crash).

## Remaining

- Finding C (above), S4.
- The macOS flow is not replayed on the real swap code (needs a code-signed bundle).
- `nolock` finds no violation (the model does not need `state/lock` between install and cleanup for the listed invariants).
- Two optional cheap property tests (a `Txn` text round trip, `valid_version` admitting no path component) were not written.

## Gates run (2026-12-21, PC seat-eng and Mac)

- `cargo te update`: 120 passed, 0 failed, 5 ignored (run before the last restructure of the delete sweep). After it, `verify.sh code` on the PC: crash_tests 6 passed, side tests 19 passed, `cargo test -p kelvin-launcher` 7 passed (the scripted-version tests are unix only). The launcher's 28 tests pass on the Mac through `verify.sh launcher`.
- `cargo check --workspace --all-targets` finished; `cargo xtask comments`, `dead-pub`, `dup-fn`, `swallow`, `test-bar`: 0 problems (test-bar caught a helper test that returned early on an unset variable; it is now the sweep itself).
- `python3 ~/kelvin-build/021-size-check.py`: 0 over.
- The skill was proven by following it cold: `verify.sh launcher` and `verify.sh quick` green, a scratch break of `standing` made `launcher` fail, a scratch break of the model (`SettleCheck` never puts back) made `quick` fail on `clean`, both restored and green again.
