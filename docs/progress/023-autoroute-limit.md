# 023 autoroute-limit

Branch `023-autoroute-limit`, seat `seat-eng2`. Evidence: `~/kelvin-build/023/autoroute-limit/` (strip.py, repro.sh, time.sh, do.sh, final.sh, identity.sh, kdrc.sh). All numbers: Windows PC, 25 nets with the most tracks stripped (GND names excluded).

## Reproduced (0.2.2 release binary, `--max-seconds 60 --dry-run`)

coldfire 547 s, StickHub 147.7 s, neither reported `stopped`. The command line and the app run `AutorouteInput::run`, which never set the limit, so it was ignored there entirely. `board.autoroute` (MCP `do`, scripts, plugins) limited only the search.

## Done

- `Job::restart(limit)` sets a per-call deadline; search, checks and repair use it. `AutorouteInput::run_experiment` starts it, so CLI and app match `do`.
- Time kept for after routing: the setup time (read and prepare) as the estimate for zone refill; the CLI also keeps 20 x the board open time for refill, save checks and save. Both capped at half the limit.
- `run_id` is computed before routing (it hashes the input board; 9 s on Jetson in debug). Same value.
- CLI: a run that timed out is saved if the save checks pass, exit 2; `--require-complete` writes nothing. **Changes the old contract** ("nothing is written when the run stopped before its end").
- Zone preparation that runs out of time refuses with a plain message.
- Help, argument text, `docs/ax/autoroute.md`, manual.

## Proof (debug build)

| Run | 10 s | 30 s | 60 s | 90 s | 300 s |
| --- | --- | --- | --- | --- | --- |
| CLI StickHub wall | 7.7 | 29.5 | 61.3 | | |
| CLI coldfire wall | 9.5 | 21.4 | 50.4 | | |
| CLI Jetson wall | | 21.5 | | 91.4 | 221.1 |
| `do` StickHub / coldfire / Jetson | | | 57.9 / 52.3 / 53.1 | | |

- Routed at those limits: StickHub 8/16/16 of 99, coldfire 1/16/41 of 152, Jetson 0/1/5 of 1405.
- KiCad DRC (errors) on saved boards against the stripped input: StickHub 0/0, coldfire 0/0, Jetson 287/3 (refill clears stale fills; the 3 courtyard overlaps were there).
- No limit: routed board and report identical to 0.2.2 on ecc83, pic_programmer, interf_u, complex_hierarchy, StickHub, coldfire.
- Tests: `cargo te -- core::route core::pcb_route core::job` 320 passed, 1 failed (docs table, then fixed; contract and report filters rerun 69 passed); `cargo test -p kelvin-ax autoroute` 11 passed. Three new tests, each seen to fail with its behaviour broken.

## Left, not proven

- Large boards end early and route little: each check takes 34 s on Jetson in debug.
- One-connection runs take no checkpoint, so a final check that is cut keeps nothing.
- The app was not driven. Its merge after the run (zone refill) happens after the run's deadline.
- No release-build timing (debug only on the seats).
- Brief step 6 (why 25 nets take so long) not profiled.
- Before reporting (commit of the manual line): `cargo check --workspace --all-targets` clean; `comments`, `dead-pub`, `dup-fn`, `swallow`, `test-bar`, `file-size` 0; `agent-text` ok; size check 0 over.
