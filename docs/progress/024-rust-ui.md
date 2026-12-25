# 024-rust-ui

State on 2026-12-24: code done, **the bar is not met** (see "Against the bar"). Branch `024-rust-ui` from `fe4440934c`, box kelvin-perf. Area: `app`, `render`, `ax` without `do_tool`, `cli`, `plugins` (Rust), `api`, `xtask`. Holds `024-main` at `318e4e18e0` since the merge `375436ede1`. Not pushed.

## Scorecard, per 1,000 non-test lines

The lane's own work, before the merge. With `024-main` merged in, the area reads clone 13.9, owned 18.3, collect 14.3, cast 12.6, index 42.7 on 312.1 kloc.

| Crate | kloc | unwrap | clone | to_string/to_owned | collect | cast | index |
|---|---|---|---|---|---|---|---|
| app | 172.8 | 0.6 -> 0.6 | 17.7 -> 15.2 | 19.4 -> 17.8 | 11.9 -> 11.8 | 9.6 -> 9.4 | 36.8 -> 32.9 |
| render | 35.8 | 0 -> 0 | 9.7 -> 9.0 | 1.9 -> 1.8 | 11.0 -> 10.9 | 38.9 -> 34.1 | 128.4 -> 86.2 |
| ax | 18.7 | 0.2 -> 0.2 | 11.4 -> 10.4 | 24.3 -> 24.2 | 15.9 -> 15.9 | 5.2 -> 5.2 | 45.7 -> 44.7 |
| cli | 4.0 | 13.9 -> 13.9 | 14.9 -> 14.1 | 35.0 -> 32.8 | 11.2 -> 11.2 | 2.0 -> 2.0 | 58.1 -> 57.1 |
| plugins | 14.7 | 6.2 -> 6.2 | 15.7 -> 12.8 | 26.3 -> 25.0 | 19.2 -> 19.2 | 2.4 -> 2.3 | 50.3 -> 49.8 |
| api | 10.2 | 0.2 -> 0.2 | 20.2 -> 13.1 | 16.0 -> 13.9 | 17.2 -> 17.2 | 27.4 -> 26.7 | 13.7 -> 13.4 |
| xtask | 53.4 | 2.0 -> 2.0 | 16.5 -> 14.5 | 27.7 -> 26.4 | 21.6 -> 21.6 | 13.6 -> 12.2 | 46.3 -> 46.3 |
| all | 309.6 | 1.2 -> 1.2 | 16.1 -> 13.9 | 19.5 -> 18.2 | 14.2 -> 14.2 | 13.5 -> 12.6 | 49.7 -> 42.5 |
| bar | | no worse | 12.3 | 4.7 | 3.7 | halved, ports aside | halved, ports aside |

## What the numbers hide

About half of the removed copies are gone; the other half only moved. By a line-by-line heuristic: about 565 gone, 515 now made by the callee. Those 515 are labels passed as `&name` to Rune widgets that take `impl Into<String>`: shorter to read, the same allocation at run time.

## Against the bar

- clone: `render` meets it (it did before); `ax` too. `app`, `cli`, `plugins`, `api`, `xtask` and the area as a whole do not.
- `to_string`/`to_owned`: only `render` meets it. `collect`: no crate does, and the number did not move.
- Casts and indexing in files without a port line: 2,255 -> 2,015 and 8,866 -> 7,604. Neither is halved.

Reading a random sample of 34 sites for each, about 5 owned strings, 5 clones and 3 collects could go. The rest hold state, map keys, sets, text for a worker thread, or text that a Rune widget owns. Most casts left round a float to an integer or turn a count into `f32`; of the indexing left, 2,285 are JSON keys and 746 are ranges. Reaching the bar needs a design change (Rune widgets that borrow or share text), not more edits of this kind. The sample is small, so treat the shares as rough.

## Kept

1. API: the unpack functions own the decoded message. Unpacking a footprint copied its whole definition, and each request copied its encoded body.
2. Tool calls, simulation requests and part specs are parsed from the borrowed JSON value.
3. Render: typed layer and handle indices, one hit index table, `glm::at_height`, points unpacked instead of indexed, scene slots in `scene/slot.rs`.
4. App and tools: needless copies removed, lossless conversions in place of `as`.

## Proof

Lane build `15fd1e9d9d` against `fe4440934c`, before the merge:

- Exports: 5,362 runs over the corpus, exit codes equal. Three DRC reports differ, in row order only: ZoneFill-4.0.7 and newstroke/font (known), and `basic_hole_clearance`, where the old build alone also gives both orders.
- API gate (`xtask api-compare`): 295 boards and 424 schematics, 53,078 items equal after a round trip, 176,071 of 176,071 replies equal, no failure. The replies were compared with Kelvin's own expectations; the box holds no recorded KiCad replies.
- Scenes: old, new, old again. 328 of 3,296 files differ between two runs of the old build. The lane's build differed in ten more, from six scenes. Rerun 12 times with each build, `net-colors-many`, `tour-review` and `checks-inspect-clearance` flip between the same two pictures in both, and `welcome-first-run` always matches. `plugin-running` depends on machine speed: its endless script reaches its time limit first on a loaded box, 12 of 12 in both builds. `agent-ghost-x2` matched the old build in all 3 reruns.
- Frame times, frame-thread CPU, 1440x900, headless, software GPU. No speed gain; three jobs may be slightly slower. In 5 runs, 5 of 9 jobs had a higher p95 and 4 a lower one. The three that looked slowest again, median of 9 alternating runs, p95 in ms: jetson click 5.66 -> 5.84, jetson zoom 5.02 -> 5.34, coldfire pan 3.01 -> 3.25. That is 3 to 8 %, up to 0.32 ms, in the same direction both times, but the jobs were picked because they looked slow and runs vary by more than this.

After the merge, `375436ede1`: `cargo check --workspace --all-targets` on Linux and on macOS; tests of ax (135), plugins (233), cli (139), api (60), app (515), render (84) and xtask (107), none failed; comments, file-size, dup-fn, dead-pub, swallow, test-bar and words without a problem.

Not run: the exports, scenes and API gate again on the merged head; anything on Windows.

## Open

- The 3 to 8 % on those three frame jobs: neither confirmed nor explained.
- `theme-check` reports 2 problems (3 places) on the merged head: `shell/attach/here.rs` (one ad hoc decimal, one whole design query) and `shell/attach/observe.rs` (one wait). Both files are the same as on `024-main`.
- One segfault inside `libvulkan` during the lane build's scene pass (`welcome-first-run`), not seen again in 12 reruns. One segfault at another address during the old build's pass. Two of the `kelvin` program in `libc`, from runs on this box; which build is not known, and the cause was not looked for.
- A bug that this lane made and a test caught: in `fit_scale`, two `[width, height]` patterns hid each other after points were unpacked by script. All such edits were searched for hidden names; no other real case.
