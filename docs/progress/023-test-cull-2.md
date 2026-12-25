# Test cull, batch 2

Branch `023-test-cull-2`. Scope: every crate except `crates/engine`. Verdicts came from reading each test body.

| Crate | Before | After | Main reasons to delete |
| --- | --- | --- | --- |
| app | 697 | 568 | dialog drives over tested engine commands, settings read back, wording and layout, list against itself, tool walk-throughs |
| plugins | 245 | 233 | wording, a repeat of another test of the same rule; sandbox, trust, permission and export-safety tests stay |
| ax | 142 | 131 | layout and wording of pictures and hints; a preset compared with itself; speed only |
| cli | 137 | 132 | the same scenario twice; wording and tool lists |
| render | 124 | 118 | a table against itself, a subset of another outline case, GPU timing arithmetic |
| api | 66 | 61 | the same refusal twice, a gate with a stand-in beside the real one, a function against itself |
| xtask | 149 | 112 | false-positive cases of source checks (the gate shows them on the tree), benchmark tool helpers, a ledger table against a copy of itself |

The theme scan reads a file up to its first `#[cfg(test)]`. Test-only helpers that lost their last user stay where removing them shows older `ink_muted` uses to `theme-check` (footprint_editor, history, net_navigator, net_inspector, vertex_pane, form_report, jobset). `datasheet.rs` keeps `use super::*` for its Windows test.
