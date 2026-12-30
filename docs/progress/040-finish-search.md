# Mesh search time, 27 December

Base `aed9b8a92c`. On kelvin-c-3, a 100 s sample of the warm router on stripped CM5 with four cores put 5.77% of cycles in forward search, 2.16% in cell lookup, 1.26% in ground cost, 2.26% in distance sweeps and 2.17% in heap removal. The sample includes work outside search. See `/dev/shm/search040/profile/data`.

Inputs are scratch copies of the stripped boards from c-1. The search now skips forbidden turns in numeric order and uses direct offsets inside a tile.

The box's monotonic clock repeated the same value for 10,000 reads. Discard the individual wall timings in `p1`, `ps` and `sample-vme`. The second probe (`cpu.rs` in scratch only) used Linux thread CPU time. Within each request it ran the original and candidate searches on separate reusable storage and compared the full returned node sequence and expansion count. At 1,000 or more forward expansions it reset the counts and ran them again in reverse order. The two middle timings belong to the candidate. No probe ships.

StickHub, 1,628 such requests and 15,547,158 expansions once through, took 2.739 / 2.424 / 2.296 / 2.594 CPU seconds. Savings across both orders came to 11.5%. The arena returned the same copper SHA-256 as the base, `a463dbb64cd873b6353fe92183f068ee5627b43e31a7c5a6bea9d29b59c55107`. The first paired CM5 run also matched its base, `78bef153c92a9856c54607989244fdd1f865e75dfcda8f109f249e2cade0612e`.

CM5, 2,473 requests and 244,758,120 expansions, took 41.126 / 35.526 / 34.188 / 39.019 CPU seconds, a 13.0% reduction. Both four-core probe runs finished with zero opens, new errors, new warnings, broken pad groups or lost locked copper. These percentages apply to the measured searches only.

I checked the turn mask against the old rule for 41 incoming values at three turn prices. All 123 ordered lists matched. All 57,600 interior moves on 32×64 and 96×64 grids stayed in their tile and matched the full address calculation.

The four-core VME sample stopped after 590 s. Its 2,153 completed comparisons covered 562,053,865 expansions and took 126.181 / 110.158 / 108.470 / 121.566 CPU seconds, down 11.75%. The earlier 280 s sample covered 13,806,875 expansions in 2.131 / 1.828 / 1.743 / 2.054 CPU seconds. These samples overlap. Neither proves final VME copper, findings or checkpoint timing.

## Production runs

On c-3, `/dev/shm/search040/run` ran the arena against a private open manifest of stripped inputs with four cores per process and a 1,200 s limit. Each pair ran concurrently on separate cores. The second pair reversed launch order. Both used the perf profile. Base binary SHA-256 starts with `b253928edfb8`, candidate with `7c98e721b1f5`. Times are wall / CPU seconds.

| Board | Pair | Base | Candidate |
| --- | --- | --- | --- |
| StickHub | b2, f2 | 20.288 / 32.136 | 19.797 / 32.184 |
| StickHub | b3, f3 | 20.387 / 32.580 | 20.280 / 32.449 |
| CM5 | b2, f2 | 297.288 / 455.045 | 292.140 / 452.112 |
| CM5 | b3, f3 | 244.888 / 428.655 | 241.340 / 425.020 |

All eight runs finished with the hashes above, zero opens, zero new errors or warnings, no broken pad groups and no lost locked copper. Whole-board wall time fell 1.5% on StickHub and 1.6% on CM5 across the two pairs. StickHub CPU time rose 0.048 s in one pair and fell 0.131 s in the other. Two repeats cannot establish a reliable whole-board gain this small. The larger savings apply to search.
