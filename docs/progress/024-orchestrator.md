# 0.2.4: orchestrator's state

The owner's order (23 December 2026): clean the code without losing a function, then raise token efficiency and speed. The release of 0.2.4 needs the owner's own word.

Branch `024-main` collects everything. It goes to `main` each time the full gate passed on it.

## Cleanup lanes (Opus 5.6, effort low)

All eight area lanes are merged: core-rest, agent, core-pcb, shell, rest, pcb, import, app. The code is 13,199 lines shorter than 0.2.3. `024-c-cross` (what crosses areas; compiler warnings at zero) and `024-bugs` (faults the lanes found) are merged too.

Proof at `2861e59e71`, against 0.2.3 (`359465b49c`):

- Linux: 4,670 tests in 48 programs, all passed. macOS: the check of all targets passed.
- Windows: the full round passed except three tests, which passed alone three times in a row; they fail under load (`contract_stop_ai_off...`, `migrating_a_legacy_library...`, `a_kill_in_the_middle...`).
- 5,362 exports of the KiCad corpus with the 0.2.3 program and with this one (DRC, ERC, Gerber, drill, position, IPC-2581, IPC-D-356, GenCAD, SVG, PDF, DXF, iBOM, netlists, BOM): no difference in content. Three DRC reports of files without ids list their rows in a random order in both programs. The scripts are in `~/kelvin-build/024/bytes/`.

Proof at `dee498bdf6`, with those two lanes: Linux 4,668 tests over four boxes, each once, all passed; Windows, all tests and checks passed (`theme-check` after three stale lines left its list); macOS, Linux and Windows on GitHub passed (run 51474565129); the byte comparison with 0.2.3 has the same content, two DRC reports of files without ids in another order as before.

Removed on purpose, back from git when needed: the uncalled pad-array numbering (`Create Array`).

## Speed

Merged into `024-main`:

| Lane | Result |
| --- | --- |
| `023-speed` | fat LTO, DRC, zone fill, board save, schematic SVG; 962 outputs the same before and after |
| `024-speed-checks` | the check after a move on the jetson board 1.50 to 0.90 s |
| `024-speed-app` | a drag step 836 to 6.7 ms; launch 2,370 to 1,821 ms |
| `024-speed-route` (first part) | pic_programmer 18.4 to 15.0 s, StickHub 168 to 150 s, multichannel 144 to 127 s; same routes |

Running: `024-speed-route` on Opus 5.5 high, which changes the route search itself (goal: 3 times faster on multichannel and StickHub, 2 times on pic_programmer; interf_u, coldfire, CM5, video and tiny_tapeout are held out).

Open: `Router::move_to` on jetson, p95 101 ms; the X-ray's peak memory grew (3,232 to 3,449 MB on vme-wren); the build time of fat LTO on Windows and macOS.

## Tokens

Branch `024-tokens`, with `024-ax-diff`, `024-ax-copper` and `024-ax-access` merged. Practice is three tasks, three runs each. A set of five unseen tasks is opened only when practice stops improving; after that it counts as seen.

| Build | Practice (9 runs) | Unseen set | 0.2.3 on that set |
| --- | --- | --- | --- |
| 0.2.3 | 9 of 9, 2,412,662 | | |
| t8 | | hold-a: 5 of 5, 1,528,940 | 5 of 5, 1,864,463 |
| t23 | 9 of 9, 318,684 | hold-c: 1.45 M a run | 1,710,107 |
| t24 | 9 of 9, 435,934 | hold-c, second look: 10 of 10, 804 k a run | |

First unseen set (hold-a, five tasks, one run): 0.2.3 5 of 5, 1,864,463 tokens; t8 5 of 5, 1,528,940.

Second unseen set (hold-b, five tasks, one run, all passed): 0.2.3 6,025,472 tokens, t10 3,643,788. Its three dearest tasks again after the fixes it led to (no longer unseen): t10 3,000,759, t12 1,971,699.

KiCad with its own tools passed 4 of 6. Lanes on Sonnet 5.6 medium: `024-ax-access`, `024-ax-copper`, `024-ax-diff`.

Unseen set hold-h (five tasks, two runs, all passed): t34 894,763 tokens, 0.2.3 2,985,649. Set hold-e, t33: 2,534,719 (0.2.3 3,711,169). Sets a to k are seen; hold-l is being written. Work goes on in `024-tokens`; lanes `024-sch-drawing`, `024-gerber-read`, `024-live-tokens`, `024-live-speed` (Sonnet 5.6 medium) branch from it.

## Started on 24 December (the owner's order of that morning)

- The router program (Opus 5.6 medium lanes `040-router-core`, `-escape`, `-hand`, `-arena`; advisors Gemini 4 Neon and Astra 6.3). Briefs `~/kelvin-build/briefs/040-router-*.md`, base branch `040-router`, advice in `~/kelvin-build/040/advice/`, results in `~/kelvin-build/040/arena/results/`.
- Rust at the level of the best projects (Opus 5.6 low lanes `024-rust-io`, `-pcb`, `-ui`), measured by `~/kelvin-build/024/rustbar.py`. Brief `024-rust-common.md`.
- Pull request 76 (3D view on AMD GPUs) is merged: the same pictures as before on Intel, NVIDIA and the software renderer, no AMD machine here to try.

Set hold-k (five tasks, two runs), unseen: t44 9 of 10, 4,207,778 tokens; 0.2.3 10 of 10, 4,132,568. Its cause: a build on a routed board removed all copper on the nets of the new part and tried every old open connection again. After the fixes, seen: t45 10 of 10, 1,858,136.

All unseen sets at their first look, tokens a run of the five tasks (from the raw runs in `~/kelvin-build/024/tok/runs`; numbers elsewhere in this file can be later looks):

| Set | Build | Kelvin | 0.2.3 | Change | Passed (Kelvin, 0.2.3) |
| --- | --- | --- | --- | --- | --- |
| a | t8 | 1,528,940 | 1,864,463 | -18 % | 5 of 5, 5 of 5 |
| b | t10 | 3,643,788 | 6,025,415 | -40 % | 5 of 5, 5 of 5 |
| c | t23 | 1,445,663 | 1,710,107 | -15 % | 9 of 10, 5 of 5 |
| d | t26 | 1,656,401 | 1,348,034 | +23 % | 10 of 10, 4 of 5 |
| e | t31 | 1,572,704 | 1,855,585 | -15 % | 8 of 10, 8 of 10 |
| f | t29 | 798,063 | 849,414 | -6 % | 10 of 10, 10 of 10 |
| g | t37 | 2,347,191 | 2,594,166 | -10 % | 10 of 10, 10 of 10 |
| h | t34 | 447,382 | 1,492,825 | -70 % | 10 of 10, 10 of 10 |
| i | t39 | 1,510,843 | 2,659,401 | -43 % | 8 of 10, 10 of 10 |
| j | t41 | 755,574 | 676,763 | +12 % | 10 of 10, 10 of 10 |
| k | t44 | 2,103,889 | 2,066,284 | +2 % | 9 of 10, 10 of 10 |
| l | t49 | 4,104,123 | 4,763,269 | -14 % | 9 of 10, 8 of 10 |
| m | t53 | 1,180,568 | 2,144,072 | -45 % | 10 of 10, 10 of 10 |
| n | t56 | 5,060,424 | 7,798,903 | -35 % | 10 of 10, 10 of 10 |
| o | t59 | 1,932,859 | 5,043,868 | -62 % | 7 of 10, 9 of 10 |

Together 30.1 M against 42.9 M: 30 % fewer. Set o is the best saving and the worst pass rate, so its failures count more than its tokens: two runs of the tram jig (and one of 0.2.3) name a net `/RP2040/RUN` that a schematic label writes to the file as `/RP2040{slash}RUN`, which the grader compares as text; one run of the hive stencil also cut the paste on eight lead pads that the mail said to leave. A second look at the same set after its fixes gives 30 to 67 % fewer. The first look is the number to quote.

## State on 24 December, 14:48

- Merged to `main` (23d6d9a3ca) with local merge commits: pull requests 79, 80, 82, 83 and a crash fix for 83. Checked on Linux, Windows (full round) and by GitHub on macOS. `024-tokens` holds the same.
- Merged into `024-tokens`: live editing round 2, everyday speed (with mimalloc on Linux), Pull first, the Linux AppImage. Build t62.
- Live set A, unseen at its first look: 1,334k tokens, 10 of 10; 0.2.3 2,862k, 10 of 10; the same wishes on files without the app 1,040k, 10 of 10. Set b, unseen at its first look (24 December): 927k tokens, 9 of 10; 0.2.3 2,143k, 8 of 10; on files alone 764k, 10 of 10. The failed run (`half-amp`) gives the two right numbers and adds the ones of the twin parts on the shared sheet, which the grader forbids. The gap to files alone is about one turn per run: the agent first asks what is selected, while the file version of the task names the parts. Both sets count as seen now.
- mimalloc 2.3 crashes where a memory limit refuses it a large block (`mi_segment_alloc` hands on a null page). The simulation worker therefore keeps the system allocator (`crates/cli/src/allocator.rs`).
- A test box can fail `a_schematic_copy_holds_every_sheet...` when someone opened a demo in place in its `~/ref` (it leaves a `.kicad_prl`): delete that file, copy before opening.
- Running: `024-opencode` (OpenCode in the chat, issue 77), `024-speed-wide` round 2 (checks on save, moving one part), `024-speed-place` (also: parts are placed on copper text).
- Queue: a board file stores embedded data once per name, so saving a board whose footprints embed different files under one name drops all but one of them, in KiCad too (warn before the save, or rename; after 0.2.4); `Kelvin-linux-x86_64.AppImage` joins `PACKAGES` in `xtask/src/readme_claims.rs` together with the release documents of 0.2.4; the AppImage on a real desktop.

## State on 24 December, 18:05

- `024-tokens` holds everything that is finished: OpenCode, live speed, wide speed, placement speed, a schematic from a board, routing by hand (with the check that a drag leaves no broken rule), the manual and the release notes. Studio and speed rounds ended on the owner's word.
- Full Linux round over four boxes before the last two merges: 4,675 tests, one failure (`an_accepted_change_through_do...` counted the early starts of a check as checks; the test was corrected), plus `agent-text`, which waits for the last text change. Windows compiles with all test targets and no warning.
- Every export of 0.2.3 and this branch compared on the corpus (`~/kelvin-build/024/bytes/compare.py OLD NEW OUT k/3` over three boxes): 5,362 runs, the same bytes once dates, folders and random ids are masked; two DRC reports list the same findings in another order, because their old files have items without ids.
- Open: `040-router-core` with escape and arena (the new router of 0.2.4), `024-sch-drawing` (tidy after `from: "board"`, overlaps in the labelled rows), then token round t63 with the unseen set p, `agent-text --update`, the AppImage in `PACKAGES`, the full gate, push.

## Waits for the owner

- The MCP registry entry of 0.2.3: `mcp-publisher login github`, then `mcp-publisher publish server.json` in the release folder.
- The documents to archive: the proposal of the rest lane (`plans/2026-12-09-release`, 20 MB of mockups, and older audits and lane notes).
