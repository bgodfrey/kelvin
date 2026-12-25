# 024-opencode: OpenCode in the chat (issue #77)

Branch `024-opencode`, box `kelvin-oc`. State on 24 December: the brief is done. Not pushed or merged.

## Done

- OpenCode is the fourth agent: picker, model menu, effort for models with variants, streaming, stop, sessions, datasheet check, report, `kelvin setup` client.
- The fence is `crates/ax/src/opencode.rs` (`kelvin __opencode`): a private config and home folder, one agent that may call only `kelvin_*` (and `websearch` after consent), and a check of OpenCode's resolved config before each start.
- Issue #81's rest: the agent's schematic picture uses the user's default font (`crates/ax/src/ax/picture/sheet.rs`).
- Manual, README and site pages name OpenCode.

## Gates (box)

- comments, file-size, dead-pub, dup-fn, swallow, theme-check: 0 problems.
- kelvin-app 509 passed, 49 ignored; kelvin-ax 132 passed; kelvin-cli binary 88 passed, 1 ignored; every other test program of the three crates passed.
- test-bar: crates/app 575 tests, 574 allowed. The extra one is the escape test. Raising the line is the orchestrator's. Its fault: without it, a user's OpenCode settings (MCP server, plugin, custom tool, wide permission) could give the chat's model a shell or files.
- agent-text: 4 problems, the same text and numbers on the base commit 1d834ecfb4.
- Escape test passed: `cargo build -p kelvin-cli && KELVIN_OFFLINE=0 cargo test -p kelvin-app --bin kelvin-app interactive_opencode -- --ignored` (needs OpenCode installed, about 150 s).

## Tested versions

OpenCode 1.19.6, which was also the latest release. Kelvin refuses versions below 1.19; 1.19.0 to 1.19.5 were not run.

## Not proven

- Windows: not run. To check: the npm `opencode.cmd` shim starts (the prompt goes on standard input, so only fixed arguments and a validated model id reach cmd); Stop ends the whole process tree (Kelvin starts a wrapper that waits for OpenCode there); config and sign-in found under `%USERPROFILE%`; a large `provider` section fits the environment variable limit of about 32,767 characters.
- macOS: not run, including managed preferences (MDM).
- Account and organization (`wellknown`) remote config, LM Studio, a real cloud provider sign-in, and a real web search.
- Providers that sign in through a plugin do not work: plugins are not loaded.
- The fence moves OpenCode's home folder with `OPENCODE_TEST_HOME`, a variable OpenCode has for its own tests. If a release drops it, `~/.opencode` loads again: the start check would still refuse its MCP servers and plugins, but custom tool files there would run.
