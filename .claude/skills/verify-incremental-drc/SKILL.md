---
name: verify-incremental-drc
description: Use before and after any change to the incremental design-rules check of the Checks panel (crates/engine/src/pcb/drc/incremental/, DrcInput::check_after_edit, the provider list in drc/registry.rs, a provider's radius or reads, the zone-query and zone-sweep code in drc/zone_query.rs and drc/copper_clearance.rs, the route check's narrowing in ax/narrow.rs and ax/scene.rs, or the app's after-edit protocol in crates/app/src/shell/checks/): it reruns the TLA+ models, the scenario tests, the corpus differential and the one-line breaks that prove the update shows the same findings, in the same order, as a full run.
---

# Verify the incremental DRC

## The property

After any sequence of edits, the findings the Checks panel shows equal, as a list in the same order, what a full Kelvin DRC run on that board gives, under every rule set and setting, and the panel never shows findings of an older board as current. The harm if it breaks: a user fixes a clearance error, the panel says clean, and the fab output goes out with the error (or the panel keeps an error that is gone and the user reworks a correct board).

Two forms of the property are checked, with different tools:

- **Update equals full run** (engine): `crates/engine/src/pcb/drc/incremental/` decides what to rerun after an edit (`update`), reruns only that, and merges the old and fresh findings (`merge`). Checked by a TLA+ model (`IncrementalDrc.tla`), a provider-by-provider locality argument (`locality.md`), scenario tests, merge tests and a corpus differential against the real code.
- **The panel never shows a stale result as current** (app): `crates/app/src/shell/checks/after_edit.rs`, `run.rs`, `zone_fill.rs`, `edit.rs` and `crates/engine/src/core/mod.rs` `hand_over_filled_board`. Checked by a TLA+ model (`AfterEdit.tla`).

The agent's route check (`ax/scene.rs` with `ax/narrow.rs`) has its own narrowing of the same checks. It is covered by five scenarios in `ax/tests/narrow/formal.rs` (on main since the fix `b03b0ff2a3`; run `cargo te ax::tests::narrow::formal` once the branch holds main).

## Run it

`docs/formal/incremental-drc/verify.sh <tier>` is the one command. Each tier compares what it sees with an `expected-*.txt` file in the same folder and prints `ok` or `FAIL` per line; the exit code is 0 only when every line is `ok`.

| Tier | What it runs | Where | Time |
| --- | --- | --- | --- |
| `protocol` | `AfterEdit.tla`: the clean model holds, seven deliberate breaks each give a counterexample | any machine with Java 17; TLC jar at `~/kelvin-build/tools/tla2tools.jar` (tla2tools 1.7.4) | 1 min |
| `scenarios` | `incremental_formal_tests` (7 scenarios), `incremental_tests` and `merge::tests` | build machine | 4 min |
| `mutations` | one-line breaks of the real code (`mutate.py`) in a scratch worktree, each against `expected-mutations.txt`; with `SWEEP=0` the scenarios, `incremental_tests` and merge tests decide | build machine plus a scratch worktree | 35 min |
| `sweep` | every corpus board named in `BOARDS` under four settings (default, every track error, refill off, and the agent's live check: every track error with schematic parity, on boards whose schematic gives a netlist; the others are counted as boards without a netlist): single edits, edge probes, planted findings, batches, chains of 8 edits, merge then edit | build machine | 10 min for the four default boards; a full corpus pass is one hour for boards under 1.5 MB |
| `model` | `IncrementalDrc.tla` through `run-all.sh`: breaks and clean runs against `expected-model.txt` | any machine with Java 17 | about 1.5 hours |

The quick path after a change is `protocol` and `scenarios` (5 minutes). Run `mutations` and `sweep` at a milestone, `model` when the model changes.

The build machine is the Windows PC of this repo (AGENTS.md "This machine"): `PC_SEAT=<seat> ~/kelvin-build/pc-sh <lane> '<command>'`, never `--release`, never a hand-run test binary under `deps`. `verify.sh` builds that prefix from `PC_SEAT` and `LANE`; set `BUILD_RUN` to replace it on another machine. Copy corpus boards before use: nothing opens or writes a file in place under `D:/kelvin/ref`.

## Read a TLC result

Read every TLC result with `/statechart`, by name: it shows each invariant violation as its shortest path in plain words, and when the model passes it draws how the system moves between states. The view files `IncrementalDrc.view.mjs` and `AfterEdit.view.mjs` in the same folder give it the words. Do not copy its commands or paths from anywhere into this skill or its scripts; its options change between releases. Random-simulation counterexamples (`SIMULATE=`) are plain TLC traces: read them from the `.out` file.

A counterexample is a finding only after you replay it against the real code (a scenario test in `incremental_formal_tests.rs`, one step per model action). If a step cannot happen in the code, the model is wrong: fix the model and say what was wrong. If every step happens, it is a bug in the code: report it with the steps in the code's words, and do not weaken the model.

## What each check covers

| Check | Verifies | Code it describes |
| --- | --- | --- |
| `IncrementalDrc.tla` | update equals full run, list and order, after up to 3 edits (exhaustive: 2 item slots, 2 zones, 7 cells) or 8 edits (random: 3 slots, 9 cells), rule sets 1 to 3; every deliberate break listed in `expected-model.txt` is caught or explained | `incremental/mod.rs` `check`, `update`, `Key`, `reach`; `incremental/diff.rs` `changes`; `incremental/fills.rs` refill and its spread; `incremental/merge.rs` `Plan::of` (nets closure, `nets_near`, `nets_whole`, layers), `scope`, `replaces`, `takes`, `merge` and its assertion; net propagation as `DrcBoard::finish_connectivity`; zone fill as `zone_fill` |
| `AfterEdit.tla` | the panel's label is true, a stopped check hands its base back, a cancel keeps the shown findings, a stale result is never shown as current, the output of a Run is a full run | `app/src/shell/checks/after_edit.rs` (`after_edit_due`, job start and cancel, `collect_after_edit`), `edit.rs`, `run.rs` (`run_drc`, `updated_after_edit`), `zone_fill.rs` (`checked_fills_merged`), `core/mod.rs` (`hand_over_filled_board`) |
| `locality.md` | for each of the 27 providers in `drc/registry.rs` `PROVIDERS`: what it reads (file and line), the radius beyond which an edit cannot change its findings, whether the incremental code covers it; plan obligations F1 to F12 | `drc/registry.rs`, each provider file named in the table, `drc/zone_query.rs`, `drc/copper_clearance.rs` `ZoneSegments` |
| `incremental_formal_tests.rs` | 45 scenarios pinned in the real code (`verify.sh scenarios`; groups by name: `flashing_`, `item_local_`, `near_`, `batch3::` with `misc_`, `diffpair_`, `courtyard_`, and `parity_`, the agent's live check with every track error and schematic parity): the first nine are a zone kept by a far pad, two tracks on one big free pad, a track at the largest clearance (violation edge is clearance minus 500 nm), a netless chain that loses its net, a kept narrow-connection finding and more; the groups pin the item-local providers (the flashing narrowing is reverted, its scenarios stay as output checks), the free-pad claim of copper clearance, edge and copper clearance, misc, diff pairs and courtyards. Each scenario asserts that incremental equals full in content and order at every step and that the findings toggle (non-vacuous) | the same files as the first row, plus the providers named in each test |
| `incremental/merge_tests.rs` | the merge lists zone-pair and sliver findings in the loop order of a full run (400 random rounds); it refuses to mix kept and fresh findings of one provider without an order key | `incremental/merge.rs` `Plan::replaces`, `takes`, `order`, `merge` |
| `incremental_sweep_tests.rs` | every corpus board under the size cap: single edits, probes at the violation edge, planted findings (also beside existing findings), batches, chains of eight edits each from the previous update's base, merge-then-edit; incremental equals full, list and order | `DrcInput::check_after_edit` as a whole |
| `ax/tests/narrow/formal.rs` | the route check follows an edit of a track listed in a narrow-connection finding of another net (five scenarios, run once the branch holds main) | `ax/narrow.rs` `Narrowed::carries`, `ax/scene.rs` |
| `mutate.py` | the checks above catch one-line breaks of the real code | anchors in `incremental/mod.rs`, `merge.rs`, `fills.rs` |

Sync commit: `ce8c093c6c`. Move this commit forward only after you have confirmed, by the maintenance steps below, that the verification describes the code at the new commit.

## When you change covered code

1. Run `verify.sh protocol` and `verify.sh scenarios` before the change (they must be green) and after it.
2. If a scenario or the sweep fails, replay it as above: bug or drift.
3. A change that moves a provider's radius, scope or sort key: update its row in `locality.md` (file and line, radius, scope), add a boundary scenario at radius minus 1, radius, radius plus 1 nm of the edge (the violation edge of a clearance is the rule value minus 500 nm, `drc_epsilon`), and run `mutations`: a one-line reduction of the radius must make a scenario or a merge test fail.
4. A change to `incremental/` that adds or removes a fallback, a provider scope, a merge rule or a fill rule: change `IncrementalDrc.tla` to match (one model step per code step, names from the code), run `model`, and add a deliberate break for the new rule to `matrix.txt` and `expected-model.txt`, and a one-line break to `mutate.py` and `expected-mutations.txt`.
5. A change to the app's after-edit flow: change `AfterEdit.tla`, run `protocol`, and add a break for the new rule.
6. Bring the verification back in line after changes that skipped this skill with `/maintain-formal-verification-skill`.

## Known bugs

- None open. The route check carried a narrow-connection (or starved-thermal) finding whose first item's net is not an edited net, though another item of its list is edited (`Narrowed::carries`); fixed on main in `b03b0ff2a3`, pinned by `ax/tests/narrow/formal.rs`.

## What this does not cover

- The model has points and two zones; long items and the real geometry are checked only by the scenarios and the corpus. A break that only a long item shows (for example a renetted track longer than the radius) is invisible to the model: `expected-model.txt` lists the breaks that survive and why.
- Bounds: up to 3 edits and checks in the exhaustive runs with 2 item slots; the Nets-scope breaks need 3 slots and run only as random behaviours (20,000 traces of up to 24 steps, 8 edits). No proof for unbounded edit sequences (no Apalache or TLAPS run: the model uses recursive operators).
- The corpus differential is only as sensitive as `expected-mutations.txt` shows: it lists which one-line breaks the checks catch and which they do not. Do not read "0 mismatches" as proof; read it with that list.
- Inputs outside the board (`.kicad_prl`, library files, drawing sheet, environment) are covered only by the digest in `incremental/outside.rs`; installed fonts are not.
- Findings that depend on iteration state inside a provider (`solder_mask` first-seen aperture net, silk carry) are argued in `locality.md`, not model-checked.
- The speed plan's later moves (universal order key, narrowing of the remaining providers, component decomposition of `sliver_checker`) are modelled as `Plan2` and `comps`; the code for them is not read until it lands.
