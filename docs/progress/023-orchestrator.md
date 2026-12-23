# 0.2.3 orchestrator

Scope, the owner's of 2026-12-22 evening: KiCad 11 files, X-ray, check my board, connected agents running SPICE, the last five incremental design checks, autoroute's time limit, two save-recovery faults, two updater faults. The nightly watch on KiCad's format is dropped. This is the go to build; the release needs the owner's word.

Briefs: `~/kelvin-build/briefs/023-*.md`. Evidence: `~/kelvin-build/023/`. All lanes are children of the 0.2.3 orchestrator thread.

| Lane | Branch | Model | Seat | State |
| --- | --- | --- | --- | --- |
| KiCad 11 | 030-kicad11 | Sonnet 5.6 medium | seat-app1 | running, merges first |
| X-ray solver | 030-xray | Sonnet 5.6 medium | seat-eng | running |
| X-ray screen | 030-xray-ui | Sonnet 5.6 medium | seat-app5 | running, takes solver commits from `023/xray-solver-ready.txt` |
| Check my board | 030-check | Sonnet 5.6 medium | seat-ax | running |
| Agent SPICE | 023-attach-sim | Opus 5.6 medium (the owner's choice) | seat-app4 | running, needs an independent review before the merge |
| Autoroute limit | 023-autoroute-limit | Sonnet 5.6 medium | seat-eng2 | running |
| Last five design checks | 023-drc-rest | Sonnet 5.6 medium | seat-eng3 | running |
| Save recovery and updater | 023-recovery | Sonnet 5.6 medium | seat-router | running |

Merge order: KiCad 11, the small lanes as they finish, check my board, X-ray solver, X-ray screen, agent SPICE. After each merge: `cargo check --workspace --all-targets` on seat-main and the lane's own tests. The full suite, the source checks, the KiCad comparisons and a fresh reader test of X-ray run on the combined main before the release question.

Paused: 030-router (0.4.0). Removed worktrees, branches kept: 030-play, 030-check-trial, 022-attach-sim-r9, 022-issues46-48.

## After all eight lanes are merged: code cleanup (the owner's order, 2026-12-22)

The owner: "huge code cleanup and de-bloating ... dead code, useless slop, ofc in a seperate branch and you're smart enough to take ur own decisions, like if theres some duplicated code, useless tests". Do not start before the last lane is merged; a cleanup beside them would only make conflicts.

- Branch `023-cleanup` from the combined main. Survey the whole workspace first and rank by lines removed against risk.
- In scope: dead code, duplicated code, needless abstractions and options, tests that fail the bar of `AGENTS.md`, stale scripts, documents and allow-list entries.
- No user-visible difference and no change in a saved file or an output. Ported KiCad code keeps its shape where a later diff against upstream needs it.
- Proof: the full suite, the source checks, roundtrip, drc-compare and the other KiCad comparisons give the same result before and after. Report lines, tests, build time and binary size before and after.
- The orchestrator decides what goes and reviews it, without a separate reviewer lane.

## Log

- 2026-12-22 22:50: four 030 lanes were first resumed as children of the roadmap thread; stopped, committed, and restarted here.
- 2026-12-22 22:55: disk cleanup, PC drive C from 32 to 54 GB free.
