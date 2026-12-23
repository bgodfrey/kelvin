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
| Autoroute limit | 023-autoroute-limit | Sonnet 5.6 medium | seat-eng2 | merged f28f573347; tests on main pass (454), pushed |
| Last five design checks | 023-drc-rest | Sonnet 5.6 medium | seat-eng3 | running |
| Save recovery and updater | 023-recovery | Sonnet 5.6 medium | seat-router | merged 8fe3236483; tests on main pass (278), pushed |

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
- 2026-12-22 23:27: PC drive C fell to 2 GB free. Our incremental caches were about 34 GB; another project of the owner added about 13 GB (C:/pd-v2). Caches of idle seats cleared, 45 GB free; pc-sh now clears a seat's incremental cache above 5 GB (was 15).
- 2026-12-23 02:40: merged 023-autoroute-limit. The command line now saves what was routed when the time runs out (exit 2). Left: 25 nets are still slow and not profiled; the app's zone refill after a run is outside the limit.
- 2026-12-23 02:45: X-ray reader test 2: passes with currents, not without; 11 points sent to the lane (current beside the verdict, filters on purpose, words without currents).
- 2026-12-23 03:04: merged 023-recovery (four faults, each seen failing before its fix). Open: update tests fail at random on Linux with parallel threads (busy lock), on main as well; the two app tests of the left-over lock never ran on Unix.
- 2026-12-23 03:45: the site test failed on GitHub for a9275caa52: the autoroute change edited docs/manual/command-line.md without `pnpm manual`. Page rebuilt, 6 of 6 pass. Every merge gate now runs `pnpm test` in site/ as well.
- 2026-12-23 03:45: X-ray reader test 3: passes with currents (confidence 8), right next step without them (6); 9 points sent to the lane.
- 2026-12-23 03:45: drive C under its floor again; caches of the free seats cleared (28 GB free), pc-sh clears idle caches after 10 minutes (was 60) when the drive is under the floor.
- 2026-12-23 05:03: merged 030-kicad11 (KiCad 11 RC1 files open, edit, save). Gate: check 0, eight source checks rc 0, kicad11-roundtrip 194 identical 0 failed, roundtrip 767/351 legacy/0 failed, engine kicad11 18, update 94, router 128, zone fill 48, ax and cli 513, network-check 0 attempts. The lane goes on with an edit proof over all 109 boards and 32 schematics (needed before the release: both serious faults came from the one board edited end to end).
- 2026-12-23 05:19: security review 1 of 023-attach-sim (GPT-6.3 Astra, static, aee1e4109d): DO NOT MERGE. Hard links accepted, cancel not proven to end the worker, limits wider than documented, three small faults; sent to the lane with a list of what was not examined for review 2. The 0.2.2 route (kelvin.sim.run in an attached script, unlocked) needs level all, which the manual describes as "open programs"; default is project. No hotfix.
- 2026-12-23 06:22: merged 030-xray (solver). Gate: check 0, source checks rc 0, engine xray 20, core 1355, kicad11 18, offline 3, ax and cli 513, network-check 0 attempts. Accuracy: 76/76 Glasgow pins within 0.3 mV of HyperLynx. Last round in the lane: widen on real boards, update after an edit, heat time and honesty. Screen: reader test 5 read all five states correctly; wording closed after six last points.
- 2026-12-23 09:00: merged and pushed 030-xray-ui (X-ray on the board, 2D and 3D; 35cdb3e334). Gate: check 0, source checks rc 0, app suite 1524 passed, 0 failed (95b451d78e), render 94, engine suite 3380 passed at 79fc226da4 (the 3D commits change no engine file), network-check 0 attempts, GitHub CI passed. A second whole app run at 35cdb3e334 had one failure: saving::a_quit_without_edits_waits_for_a_running_backup_in_a_live_window hit its 20 s limit on a loaded PC; 15 repeats passed (one took 14 s where 5 to 7 is usual). Cause not proven; the limit goes to 120 s, so that a later failure means a hang.
- 2026-12-23 09:00: rule: each merge runs the whole engine, app, ax and cli suites, on separate seats beside each other when the PC has room. A gate by module names missed the discovery test and the State size test.
- 2026-12-23 09:04: 030-check reviewed at 603d8ba012, NOT merged. "Open datasheet" gave a file named by the project's review file to the system opener (a .bat would run); "Clear datasheets" deleted every PDF of its folder and followed a linked folder. Sent back with five smaller points. Blind run on 11 unseen boards: 7 found, 1 partly, 3 missed.
- 2026-12-23 09:04: 023-drc-rest gives the right findings but is not faster on the Jetson board (3.2 s, main 2.8 s). Only the reuse that saves at least 10 % or 50 ms stays; the ratsnest-order fix stays in any case.
- 2026-12-23 09:04: seat-eng2 and seat-router build on drive D (junctions).
- 2026-12-23 09:55: 030-xray round 2 gate on eeb03548f0: check 0, nine source checks rc 0, engine suite 3382 passed and 1 failed (update tidy, not X-ray), ax and cli 513 passed, network-check 0 attempts. The failure was real: the updater's lock was given back only by closing its file, so a copy of the handle in a child process, or a late close on Windows, made the next tidy skip itself. The guard now unlocks when it is dropped; a new test fails without that and passes with it (update 95, launcher 7). This is the likely cause of the random update failures on Linux as well; not rerun there.
