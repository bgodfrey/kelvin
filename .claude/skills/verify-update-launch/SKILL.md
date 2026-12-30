---
name: verify-update-launch
description: Use before and after any change to the updater or the launcher (crates/engine/src/update/side.rs, journal.rs, swap.rs, bundle.rs, mod.rs prepare_in, fetch.rs, the failpoints and gate.rs; crates/launcher/src/launch.rs, layout.rs, version.rs; the marks in state/marks, refused.txt, the presence locks, state/lock): it reruns the TLA+ models of the Windows and Linux flow and of the macOS swap, and the crash sweeps that replay the model's steps against the real code.
---

# Verify the updater and the launcher

## The property

After a crash, a power loss or a kill at any step of a download, verify, install, swap or cleanup, Kelvin starts, on the old version or the new one, never neither. A user's file inside the install folder is never deleted. A version is never installed backwards. A version that a copy opened is never read as bad. The harm if it breaks: the user cannot open Kelvin, loses a file they put in the install folder, or is held on an old version while the folder of the new one is retired.

Two flows, two models:

- **Windows and Linux** (`UpdaterLaunch.tla`): versions side by side as `app-<version>`; `side::stage`, `side::install`, `side::tidy` (resume, drop stale downloads, retire, settle), the launcher's `run_gui` and `supervise`, the apps' marks (`pending`, `window`, `forwarded`, `ok`, `bad`), `refused.txt`, the presence locks, `state/lock`, `download.lock`.
- **macOS** (`MacSwap.tla`): `bundle::install`, the helper `kelvin update --swap`, the journal, the atomic exchange, `retire` into `previous/`, `bundle::recover_in`.

## Run it

`docs/formal/update-launch/verify.sh <tier>` is the one command. Each tier compares what it sees with `expected-model.txt` and prints `ok` or `FAIL` per line; the exit code is 0 only when every line is `ok`.

| Tier | What it runs | Where | Time |
| --- | --- | --- | --- |
| `quick` | the small rows of `matrix.txt`: the clean run, each deliberate break, bug 1 and bug A before and after their fixes | any machine with Java 17; TLC jar at `~/kelvin-build/tools/tla2tools.jar` (tla2tools 1.7.4) | 6 min |
| `code` | `cargo te update::side::crash_tests` (6 tests: the kill at every failpoint, two copies, a process killed mid-delete), `update::side::tests`, `cargo test -p kelvin-launcher` (7 tests on Windows: the scripted-version tests are unix only) | build machine | 5 min |
| `launcher` | the launcher crate's 26 tests, built with `rustc --edition 2024 --test crates/launcher/src/lib.rs` into the verify folder and run there with output to a file and `< /dev/null` (the test scripts leave children that hold a pipe open) | the Mac or any unix machine; no cargo | 1 min |
| `model` | every row of `matrix.txt` against `expected-model.txt` (three copies, two launcher runs, three installed versions) | any machine with Java 17 | about 40 min with `JOBS=3` |
| `all` | `quick`, `launcher`, then `code` | all | 12 min |

The build machine is the Windows PC (AGENTS.md "This machine"): `PC_SEAT=<seat> ~/kelvin-build/pc-sh <lane> '<command>'`, never `--release`. `verify.sh` builds that prefix from `PC_SEAT` and `LANE`; set `BUILD_RUN` to replace it. Never run cargo on the Mac. The launcher crate is standard library only, which is why `launcher` needs no cargo.

## Read a TLC result

Read every TLC result with `/statechart`, by name: it shows each invariant violation as its shortest path in plain words. Do not copy its commands or paths from anywhere into this skill or its scripts; its options change between releases. `trace.sh <out file>` prints the violated rule and the action names of a counterexample for a quick look.

A counterexample is a finding only after you replay it against the real code. For this area the replay is a test in `crates/engine/src/update/crash_tests.rs` (a kill at a named failpoint, or a real child process killed at an observed moment) or in `crates/launcher/src/launch.rs` (two real launcher runs against scripted versions). If a step cannot happen in the code, the model is wrong: fix the model and say what was wrong. If every step happens, it is a bug: report the steps in the code's words, commit the failing test with `#[ignore = "bug: ..."]`, then fix it in a separate commit with the test un-ignored. Do not weaken a property to make a model pass.

## What each check covers

| Check | Verifies | Code it describes |
| --- | --- | --- |
| `UpdaterLaunch.tla` invariants `KnownGoodStartable`, `LauncherFailsOnlyWhenNothingStarts` | some version always starts; the launcher gives up only when nothing starts | `launch.rs` `run_gui`, `run_cli`, `supervise`; `layout.rs` `candidates`, `standing`; `side.rs` `tidy` (`TSnap` keeps the running and the previous known-good version) |
| `UserFileKept` | a user's file in `app-<v>` is never deleted: a retired folder is compared with its file list before deletion and put back when it differs | `side.rs` `retire`, `settle`, `put_back`, `condemn`, `resume`; `target.rs` `differences` |
| `NoHalfVisible`, `PendingBeforeVisible`, `NeverBackwards` | `app-<v>` is never half written; its `pending` mark exists before it can start; an install requires a version newer than the newest installed, under `state/lock` | `side.rs` `stage`, `install` (`sync_tree`, mark, rename, `sync_dir`), `journal::lock` |
| `RunningFolderPresent`, `SpawnedFolderPresent` | cleanup does not retire the folder of a running copy (exclusive presence lock) nor of a spawned copy that has not joined yet | `side.rs` `claim`, `retire`; `layout.rs` `hold`, `in_use`; `launch.rs` `spawn`; app `begin_launch` |
| `OpenedNotBad` | a version that a copy opened (`ok`) is never read as bad, whichever order `ok` and `bad` are written in | `layout.rs` `standing`, `mark_bad`, `confirm`, `forgive`; `launch.rs` `run_gui` Failed branch |
| `NoOrphanContent` | a retired folder never keeps content without its record | `side.rs` `condemn` (the unit is renamed to `deleting`, removed, then the record), `resume`, `retire` and `write_record` (the `from` record is synced before the move) |
| `NoFalseRefusal` | a power loss never leaves a damaged `.part` that makes the release refused for good | `mod.rs` `prepare_in`, `fetch.rs` `download` |
| `MacSwap.tla` invariants `RootWhole`, `NeverBackwards`, `UserFileKept`, `OldKept`, `StageHasJournal`, `OneAtATime` | the bundle is whole at every step, never backwards (rechecked after the stage fill), the old bundle is kept in `previous/`, older `previous/` entries are deleted only when their seal verifies, one helper at a time | `bundle.rs` `install`, `recover_in`; `swap.rs` `run`, `retire`, `exchange_atomically`; `journal.rs` |
| `crash_tests.rs` | the install, cleanup and download sweeps run each actor to every failpoint and kill it there (`gate.rs`): install 7 steps, cleanup 19 steps, download 9 steps; two copies installing at once; a rename that a power cut loses; a child process killed in the middle of deleting a retired folder | `side.rs` `failpoint` names: `downloaded`, `archive-verified`, `from-forgotten`, `unit-forgotten`, `extracted`, `synced`, `unit-staged`, `from-written`, `ready-written`, `install-locked`, `checked`, `unit-checked`, `marked`, `renamed`, `moved`, `forgotten`, `tidy-locked`, `resumed`, `downloads-dropped`, `stale-dropped`, `retire-claimed`, `retire-home`, `retire-recorded`, `retire-moved`, `retire-synced`, `settle-checked`, `unit-condemned`, `unit-removed`, `put-back`, `resume-claimed` |
| `launch.rs` and `layout.rs` tests | the double-launch race (one copy dies while another opens), the marks and their order | `launch.rs`, `layout.rs` |

Sync commit: `66263b5762` (the code and the models agree at this commit; the verification files were added after it). Move this commit forward only after you have confirmed, by the maintenance steps below, that the verification describes the code at the new commit.

## When you change covered code

1. Run `verify.sh quick`, `verify.sh launcher` and `verify.sh code` before the change (they must be green) and after it.
2. A new step in `side.rs`, `mod.rs` or `bundle.rs` that touches the disk: add a `failpoint("<name>")` after it, add the step to the model (one action per code step, names from the code), add the name to the expected list in the sweep it belongs to, and run `model`.
3. A new mark, lock or file the launcher or the app reads: model it in `UpdaterLaunch.tla` (`Standing`, the launcher's `L*` actions or the app's `App*` actions), add a deliberate break for the new rule to `matrix.txt` and `expected-model.txt`, and replay each counterexample.
4. The launcher crate changes only when it must (AGENTS.md); a release does not replace it (docs/release/updates.md), so a change there reaches only new installs and by-hand replacements. Say that in the commit.
5. Bring the verification back in line after changes that skipped this skill with `/maintain-formal-verification-skill`.

## Findings (see docs/progress/022-fv-update.md for the traces)

- Fixed: bug 1 (ok and bad written by two copies, bad won), bug E (empty `retired-<id>` after a kill), bug A (kill during the final delete leaves a unit without its record).
- Fixed, model only (a power cut cannot be replayed on the real code): finding B (`retire` wrote `from` without `sync_all`; `write_record` now syncs the file, the retired folder and the state folder before the move; rows `orphanpower` and `orphanpowerfix`).
- Fixed: finding C (a power loss damages `incoming.part`; a resumed download that fails its hash is now fetched once from zero before the release is refused; rows `refusal`, `refusalfix`).
- Fixed: S4 (`retire` moved the folder of a version that was marked bad while a copy of it was still starting; `tidy` keeps a bad version until its mark is older than the launcher's confirm limit; rows `spawned`, `spawnedfix`). A copy that takes longer than that limit to hold its presence lock is not covered.
- Fixed: a version that the launcher started without a watch, because a connected agent held the old one, never wrote `ok`. The app ran as the new version while `kelvin-cli` stayed on the old one until the next start. Seen on real Windows and Linux desktops on 29 Dec 2026 (0.2.9 to 0.3.0). `confirm_for` now also confirms a running version whose mark is `pending`; `Confirms` in the model says the same.
- Design, not a bug: on macOS a new version that cannot open is not rolled back (Sparkle model, the old bundle stays in `previous/`).

## What this does not cover

- The macOS model is not replayed on the real swap code: the swap needs a code-signed bundle and an `kelvin update --swap` helper process, and the crash tests run on the PC.
- The launcher's own steps are modelled and replayed by scripted versions, not by a failpoint inside the launcher crate (it keeps no state beyond marks and OS locks; AGENTS.md keeps it unchanged unless it must change).
- Power loss is modelled as a loss of the unsynced suffix of renames and of unsynced file content (`fs.pend`, `FromDurable`, `PartSynced`). It is checked only in the model.
- Bounds: up to three app copies, two launcher runs, one kill or power loss (two on macOS), one download, two retired folders. No proof for more copies, and no unbounded check (no TLAPS run).
- The `nolock` break finds no violation: the model does not need `state/lock` between install and cleanup for the invariants listed; the lock stays as defense in depth.
- Signature verification (`trust.rs`), network failures and the app's notice are out of scope.
