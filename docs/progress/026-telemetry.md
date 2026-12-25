# 026-telemetry

Usage counts in the app, ordered by the owner on 2026-12-25: usage sharing on by default with a switch in Preferences, a daily active count that has no switch, plus `usage.improve` (on for everyone, also after an update; the last first-run step and Preferences have the box) for speed, crashes, setup steps and the autorouter. Retention comes from `days_since_start`, so no copy needs an ID. The owner dropped a count of commands used.

- Core: `crates/engine/src/usage.rs` (state in `kelvin-usage.json`, no ID, one report a day, kept while offline). App hooks: `crates/app/src/usage.rs`. Agents: `initialize` in `crates/cli/src/mcp.rs`.
- Server: `site/functions/usage.js` (`https://trykelvin.app/usage`) keeps only known fields and passes them to PostHog.
- Proof so far: engine, app and command-line tests, five deliberate breaks of the counting and one of the first-run box, each caught. Snapshots judged: `first-run-3`, `first-run-none`, `preferences-packages`.
- Remaining: one real send from a release build to the live endpoint, then the PostHog charts. An edit by an agent that connects from outside the chat counts as `other`: the app does not learn its name.

Review of 25 December: opting out also strips days since the first use from a waiting active count, setup shows and saves the present choice, saves, checks, exports and autoroutes count when they finish, an agent edit counts as accepted when it was applied, a connected agent's totals are sent every minute at most, and the endpoint stops reading at 64 KiB.
