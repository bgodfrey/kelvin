# 024-rust-pcb: Rust quality of geometry, board and commands

State on 2026-12-24: stopped with the output proven unchanged and three bars not met. Branch `024-rust-pcb`, box kelvin-2, start `fe4440934c`. Area: `crates/engine/src/{geom,pcb,core}` without `pcb_route*`.

## Scorecard

Count and count per 1,000 lines of non-test code, by the patterns of `rustbar.py`.

| | Start | Now | Bar | Met |
|---|---|---|---|---|
| `unwrap()` | 184 / 0.9 | 184 / 0.9 | no worse | yes |
| `clone()` | 2237 / 10.9 | 2224 / 10.8 | 12.3 | yes (it was met at the start; `core` alone is 16.5) |
| `to_string`, `to_owned` | 1965 / 9.5 | 1402 / 6.8 | 4.7 | no |
| `collect()` | 2092 / 10.2 | 2068 / 10.0 | 3.7 | no |
| `as` casts, all | 6258 / 30.4 | 4524 / 22.0 | 2.6, or half outside ported geometry | no |
| `as` casts, `pcb` | 25.2 | 13.2 | half | nearly (48 % fewer) |
| `as` casts, `core` | 9.6 | 8.4 | half | no |
| `as` casts, `geom` | 106.1 | 87.9 | port, exempt | |
| indexing | 8980 / 43.6 | 8386 / 40.7 | 5.4, or half outside ported geometry | no |

## What changed

- `Lset::seq()` walks the 128 bits and builds no list.
- `CommandError::Argument` holds a fixed reason as borrowed text (`bad_argument`). `Kiid` serialises itself, so ids go into JSON without a string first.
- Conversions that cannot lose a value use `From`. Loop counters that name a board item start as `u32`. `board.track/zone/footprint/pad/drawing` take the id.
- `geom/xyz.rs` replaces the 3D vector functions that seven files each had.
- The libtess heap uses `usize` and a `Handle` enum in place of a signed number. Zone refill has one key type.
- Pad check messages, Gerber attributes, STEP entities and rule codes stay borrowed.

Two changes only move the conversion: the JSON row helpers in `pcb_reannotate`, `fab_apply`, `sch_remap` and `pcb_associations` take `impl Into<Value>` (21 literals), and 11 error closures use the existing `refused`. They read better but allocate as before.

## Proof

- Byte comparison of the perf binaries of `fe4440934c` and `80ee8203af` with `compare.py` and `recheck.py`: 5,362 runs, 3 files differ. `ZoneFill-4.0.7` and `newstroke/font` are the known listing-order files. `drc_proto/test_cases/basic_hole_clearance` differs between runs of the old binary too: 25 runs of each binary gave the same two results, 13 and 12 times.
- 3D formats and ODB, which `compare.py` leaves out (STEP, STL, GLB, PLY, BREP, XAO, VRML, U3D, 3D PDF, PS; boards under 3 MB): 3,588 runs, no difference except export dates inside 116 ODB archives.
- Engine tests: 1,936 passed on `8600a42948` (`core pcb geom kicad11 kiid ax vcs fab`); 1,584 passed on `80ee8203af` (`core pcb ax`).
- Speed: no change claimed. vme-wren, median CPU seconds of 15 alternating runs: DRC 27.9 to 27.4, Gerbers 2.92 to 2.85; two copies of the old binary differ by 0.1.
- Not run: `xtask roundtrip` and `oracle`, `mac-check`, the ignored release tests.

The last commit, which merges `sch/sheet.rs::segment_distance` into `polyline::seg_distance` came after the byte comparison. The two bodies were equal but called different `isqrt` functions. The sheet's one, which returns KiCad's maximum for an overflowed square, is kept for both; the polyline's one would not end there. Both gave the same root for 83 million values from 0 to 3,037,000,498 squared. The commit has the compile, the source checks and the `sch` and `polyline` tests.

## Why the bars are not met

- `to_string`: 187 are `CommandError::Refused("...".to_string())`. The variant can hold `Cow` only when 44 uses in `core/pcb_route*` change with it. That alone gives about 5.9.
- `collect()`: most end a borrow of `commit.design()` before the change that follows. A scan for lists used once found 29, nearly all of this kind. The bar needs a different commit API, not local edits.
- Casts and indexing: what remains is spread thin: rounding to KiCad's integers, ids into lists, and `[f64; 3]` maths of ported code.

## For the route lane

- `CommandError::Refused(Cow<'static, str>)`, see above.
- `drc::engine::Constraint.name` copies a rule name for each evaluated rule although `name()` ignores it when `parent_rule` is set. `router/router_tool/events.rs` reads the field, so it was left.

## Found, not fixed

- The DRC listing of `basic_hole_clearance` is not stable between runs, before this branch too.
