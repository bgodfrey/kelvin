# 024-live-tokens: an agent attached to the open app

Branch `024-live-tokens`, box `kelvin-c-5`. Brief: `~/kelvin-build/briefs/024-live-tokens.md`.
`024-tokens` (07c2135f7a) is merged in.

## Numbers

Model `claude-sonnet-5-6` effort medium, 3 runs per task. "Tokens" is the total of all runs.
"Before" is the lane's start (`live-base`), the same tasks and graders.

| Set | Before | After | Without the app (same task, `kelvin mcp`) |
| --- | --- | --- | --- |
| Practice, 3 tasks | 9/9, 1,825k, 87 turns | 9/9, 787k, 50 turns | see below |
| Unseen A, 5 tasks | 12/15, 1,936k, 113 turns | 13/15, 1,478k, 96 turns | 11/15, 2,398k, 110 turns |
| Unseen B, 5 tasks | 11/15, 2,055k, 118 turns | 13/15, 1,311k, 93 turns | not run |

Practice by task, mean tokens per run:

| Task | Before | After | Without the app |
| --- | --- | --- | --- |
| hot-resistor ("this resistor runs too hot") | 245k | 117k | 154k |
| route-moved ("route what I moved") | 208k | 66k | 145k |
| copy-channel ("make the other channels look like this one") | 155k | 80k | not comparable: the checked save refuses the shorts the task asks for |

- Unseen A "after" ran on `live-5`, before the merge and the last three fixes. Its `cap-here` grader
  compared auto-generated net names; it now compares connectivity, and the old runs were regraded.
- Unseen B "after" ran on `live-7`.
- Failures that led to a fix, rerun on tasks already seen: swap-two 3/3 (`live-8`),
  what-changed 3/3 at 21k (`live-8`). These are not unseen results.
- Target "attached costs no more than without the app": met on the practice tasks that compare and
  on unseen A. Target "pointing tasks cost less than half": met on practice for hot-resistor (48 %)
  and route-moved (32 %), copy-channel is 51 %; unseen sets fell 24 % and 36 % overall. Target
  "pass rate 100 %": not met on either unseen run.
- Run-to-run noise is about 10 % on a 9-run total, more on one task.

Harness: `~/kelvin-build/024/live/` (`live.py`, `probe.sh`, `sweep.py`, `tasks/`, `hold-live-a`,
`hold-live-b`; both hold sets are now seen). `~/kelvin-build/024/tok/hold-g` was not opened.

## What changed

- The reply carries `here:` (view, selected parts with value, footprint, place, pins and nets) and
  `person:` (what they moved, changed, added or removed, and the call that reroutes moved parts),
  each only when it is new (`crates/app/src/shell/attach/here.rs`).
- `kelvin.board.reroute({parts})`; each net stays on the layer its tracks were on.
- A footprint swap reconnects the pads it cuts off; the false "39 open on the board" is gone.
- `kelvin.patch` takes `x`, `y`, `rot`, `side`. A position patch of a part on a shared sheet no
  longer updates board attributes from the schematic.
- Attached `do` and `open` accept the path of the open project; `open {format:"dsl"}` works.
- The script reference names `reroute:false`, `kelvin.lib.find` and the `sheet` column.
- **App behaviour, for the merge review:** selecting a footprint of a reused sheet no longer selects
  the other instance's footprint (`shell/stage.rs` `set_selection`). Before, a move or delete of the
  selection could reach a part the person had not clicked. Not checked against KiCad's source.

## Attached against plain (sweep of about 40 calls, `sweep.py`)

| Difference | Reason |
| --- | --- |
| `deliver` refused attached | saves go through the person's review |
| opening another project refused | the app holds the design |
| `kelvin.import` refused | it writes files at once, not in the running app |
| `do {setup}` with unsaved edits applies attached, refused plain | the app keeps the edits for review |
| undo reply has `next` and `unrouted` and one more row (the refilled zone) | attached says more |
| a failed `kelvin.build` has no `retry_build` attached | not fixed |

Review mode: a rejected proposal comes back in the same call ("the user rejected the proposal;
nothing changed"). The app has no field for a reason and no partial accept, so there is nothing
more to pass on.

## Left

- A reroute can split a ground pour that the router cannot close again (task broke-it, 225k,
  11 turns). Router work.
- `interf_u` has a schematic symbol and a footprint with one id; `dnp` by id is refused and Repair
  Board does not clear it (task these-dnp, 173k). Not specific to attached mode.
- A large reroute takes over 45 s on the debug build and turns into a job the agent must wait for.
- `cargo xtask test-bar`: `crates/plugins` has 235 tests, 234 allowed. It comes from `024-tokens`;
  this lane added no test.
- `cancelling_a_waiting_do_withdraws_the_proposal` failed once under load, passed 3 of 3 alone and
  in both later full runs.
- The new attached lines have no test of their own.

## Gates at the head

`cargo test -p kelvin-ax -p kelvin-plugins -p kelvin-cli`: pass. `cargo test -p kelvin-app`: 509
passed, 48 ignored. `xtask` comments, dead-pub, file-size, dup-fn, swallow: 0 problems.
test-bar: 1 problem (above).
