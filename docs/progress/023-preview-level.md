# 023-preview-level

A plugin test of an agent attached to the app ran the plugin's separate preview script with the permissions of the manifest, not with the agent's level. Release 0.2.2 has the fault (`invoke.rs`, `run.rs`, `host.rs`, `trust.rs`, `ax/plugin.rs` and `plugins/agent.rs` are the same at tag `v0.2.2` and at 543d53e574).

## What changed

- `policy::Caller` is `User`, `Server(level)` or `Attached(level)`. `Runner::new(caller)` and `Script::agent(source, caller)` take it, and neither has a default. `Invocation` has no level any more, so a main script and its preview cannot get two different ones.
- `Runner::script` applies the Python rule (level `all`) and the permissions of the caller. `Runner::session` starts the session. `start` and `start_preview` both go through them.
- `HostState::new` reads "attached" from the script, so no session starts without it. `Session::attached()` is gone.
- An agent's `execute` and `plugin run` in the app are attached too. Before, only the plugin test was. With `preview: true` they now refuse a worksheet outside the project, as the run without preview does.
- The user's own panel run, panel preview, and the `kelvin plugin` commands are `User`: the same rights as before. A plugin called inside a script keeps the state of its script and gets no more than its permissions. The plugin watch starts no session.

## What 0.2.2 exposed at level `project`

- The plugin had to come from the user: a project plugin with network or program permissions runs only after the user trusts it, and the trust is a hash of the whole folder, preview script included. A plugin in the user's own folder needs no trust. No built-in plugin with a preview script asks for the network or for programs.
- Kelvin's own tools write a scaffold only (manifest and main script). An agent with its own file tools can write the preview script, but every edit takes the trust back.
- In such a plugin's preview script, `kelvin.parts.search` could reach the network, and `kelvin.sim.run` could run ngspice in the app process, with a library path of the script's choice.
- Preview mode itself stopped the rest: no file is written, Blender does not start, a part import is refused, and design edits are taken back. A path outside the project was refused in both scripts.

## Evidence

- `contract_the_preview_script_of_an_attached_agents_plugin_is_refused_what_its_main_script_is_refused` (kelvin-plugins) and `contract_a_test_an_attached_agent_asks_for_holds_the_preview_script_to_the_agents_level` (kelvin-app) fail with `User` in `start_preview` and pass with the fix. Logs: `~/kelvin-build/023/preview-level/old.txt`, `fixed.txt`.
- The case of a file outside the project passes before the fix too, because preview mode checks the path. The case that shows the level for files is `design`: `kelvin.export.ibom()` ran there before the fix.
