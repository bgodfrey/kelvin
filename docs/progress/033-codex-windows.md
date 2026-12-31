# Codex on Windows, 0.3.3

Kelvin offers Codex on Windows. There it starts Codex in its built-in read-only mode with approvals off, and with the shell and the other tools of its own switched off, instead of with the permission profile used on macOS and Linux. The profile needs the elevated Windows sandbox, which needs an administrator: `codex exec` 0.180.0 stopped at thread/start with it on windows-2022 and windows-latest.

Evidence, with Codex 0.180.0 and a stand-in model that asks for every tool Codex has had (about 38 calls):

- windows-2022 and windows-latest, models gpt-6.3-astra, gpt-5.5, gpt-5.5-codex, gpt-6-mini and an unknown one ([run](https://github.com/hridaya423/kelvin/actions/runs/52798921924)): no command ran, no file was written in or outside the work folder, the file outside was not read, and the user's own MCP server did not start. No administrator step and no new Windows account.
- Kelvin's four tools answer in that mode: approval "never" refuses a tool without annotations, and Kelvin's are annotated.
- `interactive_codex_is_fenced_to_kelvins_tools_and_folder` runs `tools/agentbar/codex-hold.py` with the exact arguments Kelvin starts Codex with, on every system.

One thing the read-only mode does not hide: an apply_patch call on a path outside the folder is refused with a different message when the lines it names are not in the file. It tells a guess apart from a miss and shows no content.

The sign-in command uses Windows PowerShell, which every Windows has, and passed its eight cases on both images ([run](https://github.com/hridaya423/kelvin/actions/runs/52797915452)).
