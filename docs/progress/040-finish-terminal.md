# VME main clock, 27 December

The saved branch probe joined the last two pieces of WR_CLK.MAIN_P. It did not prove that the whole clock survives refill. The long tracks cross a power area near the opposite end of the board.

## Earlier proposal

On kelvin-c-2, `/tmp/terminal040/proof` records a drop from 4,535 to 4,534 open connections on the partial proposal. The probe added three tracks and one through hole. Neither clock wire had an open connection afterwards.

I repeated the refill on private copies of `/tmp/terminal040/{keep,omit}` in `~/terminal-resume`. Both omit WR_CLK.HELPER and SFP1.RX. Only `keep` includes WR_CLK.MAIN. The private KiCad CLI reported 293 findings with the clock and 292 without it. Both reports stopped at 499 opens. The sole extra finding was isolated copper on P0V85, zone dc569120. The saved fill had two polygons with the clock and one without it. This comparison measures the whole pair, including its long run.

## Replay

Use `~/kelvin-build/box-sh kelvin-c-2 --peek`. Work in `~/terminal-resume`. The repository in `src` is a tar copy of d0feb808d2 with a local snapshot commit for the judge. The perf binary is `base`. The interrupted work in `~/wt/kelvin` is untouched. The disk grew from 120 to 145 GB. The previous 13 GB of scratch in `/dev/shm/limited` now lives in `~/terminal-resume/limited` with a symlink at the original path.

Run `bash judge base before-v` with a fresh output name. It sets a private arena and runs `~/finish/bin/judge2 router-arena --set core --board vme --limit 1200 --cores 4 --jobs 1 --no-pictures` with the chosen binary and output directory. The diagnostic copy in `diag` records each pair stage and stops before ordinary routing.

## What the screen removed

The judge input and both diagnostic copies have SHA-256 `70e748957a9e46f9feeabeea491df4b28674437d319544bac96627cda5f94ec5`. The control proposed 58 sections with 4,545 gaps. Connecting the short leads brought it to 4,535. WR_CLK.MAIN_P was still open. With the two branches in place before the lead search, those counts were 4,543 and 4,534. The screen removed both clock sections in each run. It kept 49 sections and recovered three on retry, leaving 4,546 gaps either way. The control took 94.317 s and the two branches took 95.640 s on four cores.

In `control/joined.json` and `early/joined.json`, refill gave 46 errors in both cases and warnings fell from 254 to 253. The only finding on the clock was the control's loose track. Both final proposals had 35 errors and 249 warnings. All four reports stopped at 499 opens. The larger counts above come from Kelvin's connectivity graph on the proposals before refill.

## Moving the far end

On the 52 retained sections, adding the connected pair on In9.Cu raised the error count from 35 to 37. Moving its whole inner run to In7.Cu raised it to 38. All five extra findings across the two runs were isolated copper.

In `jump.py`, I used the two existing holes at the far end to set a grid. I moved just the last stretch of the pair to In7.Cu. The first seven rows either left too little room for a turn or crossed another track. Rows 8 through 10 and 18 hit other signals. Every row from 11 through 17 matched the control at 35 errors and 249 warnings with no new finding. Run `python3 jump.py final-In7-11 final-In7-12` to repeat two of the checks on the same partial proposal.

## Late retry

The last retry now saves missing pairs with two sections before the lead search. Once the other pairs have passed the screen, it tries both branches on that board. Each wire must have one gap and a loose end in the same generated section. Where the long run enters a zone, the search uses the exit vias' pitch to try a shorter layer change. The usual pair and whole-board checks decide whether to keep it.

On c-2, run `bash parts late2`, `bash replay late2` and `python3 score.py control/replayed late2/replayed`. The diagnostic binary includes the retry. The original control and candidate outputs are in `control` and `late`. The candidate kept 54 sections instead of 52. Both refills gave 35 errors and 249 warnings. Judge2 found no new errors or warnings, broken joins, lost shapes or lost locked copper in either replay. Real opens fell from 4,546 to 4,542. Closed pairs rose from 38 to 39 of 42. WR_CLK.MAIN had no open legs, 95.59% coupled length and 0.475803 mm skew. The candidate diagnostic took 134.789 s alongside a build, so its time is not directly comparable with the control.

Partial copper SHA-256 values in run order

    76c1bc1de71e485a8b656fef2aa752579df93275a64b1e4d6ce03c5e4e355072
    37bf447de37ccffaf4b394b9f938d7e4c4058af988608a42408bae1810bc8e5f

## Full automatic run

The production control in `before-v` hit the 1,200 s limit at 1,207.031 s wall and 2,023.920 s CPU. It left 174 real opens, including both main clock legs. It closed 36 of 42 pairs with 79.68% coupled length. It added three connection width warnings, no errors and lost no joins, shapes or locked copper. Copper SHA-256 was `73f0fab9437e814d9b47e62dac445b999de8f0f7c0984e2ed3656753595d9234`.

The production candidate built with `cargo build --offline --profile perf --bin kelvin` in `src`. All ten checks in `cargo checks` passed. Run `bash judge late-prod late-v2` with a fresh output name and compare with `python3 score.py before-v late-v2`. The first candidate run in `late-v` is pending.

## Command restrictions

The retry filters target layers for both nets and checks every track in both sections against the command layers and minimum width after pair repair. It rejects protected tracks and vias. The connectivity walk uses a queue and a set for membership. The retry sorts feeds by board item before it chooses a track.

The guarded replay in `guard` took 108.695 s through the diagnostic stage. Its input and copper hashes matched `late`. It again kept 54 sections with 4,542 real opens and no new findings or losses. All ten source checks passed. This board does not exercise a user-supplied layer exclusion, keep region or minimum width.

## Third clock pad

`95ab105c76` preserves the two branch sections for retry. It leaves `divert` searching one column outside the zone. The search now tries those sites first, then the adjacent columns outside, then all three columns inside toward the exits. It checks the straight segment up to the first bend against the anchored board. Previously a collision there could survive until the whole pair was rejected.

In the VME demo, IC14 C3 and C2 lie at y = 227.474395 and 228.274395 mm. Projecting that 0.8 mm pitch from C3 gives seven rows in the reported SFP1.RX span of 206.46 to 211.55 mm. At the In9.Cu P0V85 edge at 212.497175 mm, the last outside row is 212.274395 and the first inside is 213.074395. This illustrates the search on the pad grid. The router uses proposed exit vias, which differ from the demo's original copper.

A standalone Rust check of the production iterators found 96 distinct sites for each of 32 entry rows and preserved every old candidate in order at the front. Rustfmt parsed the file and git diff --check passed. No workspace build or new tests.

Unverified. Replay with both SFP receivers anchored. Check all three pads on each WR_CLK.MAIN net and both receivers after refill, compare KiCad findings and lost joins, then run full VME for opens and paired length.
