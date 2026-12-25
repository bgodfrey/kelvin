# Working with AI

This page explains how to enable or disable AI in Kelvin, pick between the three ways to run an agent, connect an external agent such as Claude Code or Codex, and review, accept, reject, or undo every edit an agent proposes.

AI is optional. Designing, checking, and exporting a board need no AI, no account, and no internet connection. Kelvin has no built-in model and no built-in terminal. Instead, it gives an agent tools to read and edit the design and lets you review each change before it lands.

## Three ways to use an agent

| | Agent bar | Outside agent over MCP | Headless command line |
| --- | --- | --- | --- |
| Where you type | Inside Kelvin (`Ctrl+J`) | In your agent's own terminal or editor (for example, Claude Code, Codex, or Cursor) | In a shell or script |
| Who starts the agent | Kelvin launches an agent you installed (`claude`, `codex`, or `droid`) | You start it | You, or CI |
| What it can touch | The design open in Kelvin, through Kelvin's tools only | Project files on disk (`kelvin mcp`) or the design open in the app (`kelvin mcp --attach`) | Project files on disk |
| Who reviews changes | You, in Kelvin (**Review**, **Auto-apply** or **Trusted**) | With `--attach`: you, in Kelvin. With `kelvin mcp`: the checked save, then you in the app or git | The checked save, then you |
| Needs the app open | Yes | Only for `--attach` | No |
| Best for | Quick edits to the board in front of you | Long jobs, scripts, and agents that also edit code or other files | CI, batch jobs, and tools without MCP |

## Turn AI on or off

The first-run screen asks **Use AI in Kelvin?** with two choices: **Use AI agents** and **No AI**. You can change this setting at any time from the command palette:

- **Turn AI off** closes the agent bar, stops listening for agents, and ends running sessions.
- **Turn AI on** restores them.

Kelvin saves your choice. While AI is off, the agent bar, agent commands, and MCP connections to the app are unavailable.

## The agent bar inside Kelvin

Press `Ctrl+J` (`Cmd+J` on macOS) or click the sparkle button at the right end of the tool strip. The agent bar replaces the tool strip at the bottom of the canvas. Type a request and press `Enter` (press `Shift+Enter` for a new line).

![The agent bar at the bottom of the canvas with a request typed in, the agent picker at its left, and the mode, Review, at its right.](images/agent-bar.png)

### Read the full conversation

Open the agent menu on the left of the floating bar and choose **Chat sidebar**. You can also use the sidebar button on the bar or **Full chat** in the History preview. Chat uses the same place on the right as Checks. Drag the divider to resize it, or double-click the divider to reset its width. Kelvin remembers the sidebar and its width.

![The Chat sidebar beside the board. A request is in a bubble on the right, the answer below it has a table and a list, and the request field is at the bottom.](images/agent-chat.png)

Click **4 steps** (the number varies) to see what the agent did for a request. You can select and copy any text. When you scroll up, a round arrow button takes you back to the latest message.

While an agent works, you can type the next request. The send button is a stop button until the run ends. A proposed edit appears at the bottom with **Reject** and **Accept**, and a click on its title shows the details.

The button with the small bar at the top of the sidebar moves the chat back to the floating bar, with the same draft and conversation. Opening Checks does the same.

### Choose a model and reasoning effort

Open the agent menu on the left of the bar and select **Codex** or **Claude**. Open the menu again and choose **Model** or **Reasoning effort**. On wider windows, the model button also opens the list directly. Choose **Default** in either list to let the agent decide that setting.

Kelvin remembers both choices for each agent in each project. Changing a choice starts a fresh agent session on the next message. Earlier messages remain in **History**. Wait for any active request to finish before switching.

Codex lists visible models from its local `models_cache.json`. If the list is empty, sign in and run Codex once, then reopen the menu. Choosing a model shows its reported effort levels and resets any incompatible effort to **Default**. Kelvin still ignores the user's Codex configuration and keeps the same tool restrictions. Claude Code uses model aliases. Availability and effort support depend on your CLI version and account.

### What it needs

The bar contains no model. It runs an agent program already installed on your computer and signed in with your own account:

| Program | Looked up as | Notes |
| --- | --- | --- |
| Claude Code | `claude` | |
| Codex | `codex` | Not offered on Windows yet. Kelvin starts Codex without your `config.toml`, so sign in with `codex login` or set your key in `agents.json` |
| Droid | `droid` | |

Kelvin searches your `PATH` and common install folders for these programs. Open the provider menu in the bar to see what Kelvin found, or choose **Rescan for agents** to search again.

To add another copy, or an agent with its own API key, create `agents.json` inside the `agent` folder of Kelvin's settings folder (`~/Library/Preferences/kelvin/10.0` on macOS, `%APPDATA%\kelvin\10.0` on Windows, and `~/.config/kelvin/10.0` on Linux):

```json
{
  "level": "project",
  "agents": [
    { "name": "Claude (work)", "like": "claude", "program": "claude", "env": { "ANTHROPIC_API_KEY": "$WORK_KEY" } }
  ]
}
```

Set `like` to `claude`, `codex`, or `droid` to pick the command-line syntax Kelvin uses. Set `program` to a name on your `PATH` or a full path. Any value in `env` starting with `$` is read from your environment, and `$$` writes a literal `$`.

For each request, Kelvin starts the agent with Kelvin's tools only, so the agent cannot run shell commands from the bar. Claude Code runs with its own tools disabled and only Kelvin allowed, Droid runs with `--only-tools MCP:kelvin`, and Codex runs with its shell, browser, and web search disabled and read-only file access.

### Review, accept, reject and undo

Use the mode button on the right of the bar to choose how edits apply:

- **Review** ("Accept or reject each proposal before it applies."): Each proposal appears as a card above the bar titled with the agent's name, for example **Proposal from Claude**. The card shows how many items were added, changed, and removed, whether DRC found anything new near the change (**DRC near the change**), and each field change as old value and new value. Kelvin previews the change on the canvas before you accept it; click the eye button to hide the preview.
  - To apply the proposal, click **Accept** or press `Ctrl+Enter`.
  - To discard it, click **Reject** or press `Ctrl+Backspace`.
  - To step through the edits inside a proposal, click the arrows on the card.
  - To stop a running agent, click **Stop** in the bar or press `Ctrl+.`.
  - To undo an accepted proposal, press `Ctrl+Z`. A proposal containing several edits undoes in one step.
  - When an agent asks to run a non-edit action (for example, a plugin or an operation), the buttons read **Allow** and **Don't allow**; **Allow** runs the operation once. If you edited the design while a proposal was waiting so it no longer fits, you can only dismiss it.
- **Auto-apply** ("Apply edits immediately. Keep or undo the whole run at the end."): Edits apply as the agent works, and the run ends with **Keep** (`Ctrl+Shift+Enter`) or **Undo run** (`Ctrl+Shift+Backspace`). **Undo run** reverts every edit made during the run.
- **Trusted** ("Apply edits and save inside the project without asking. Undo the run any time."): Choose it when you trust the session. Edits apply as in **Auto-apply**, and the agent can also save the project, render with a save, scaffold a plugin, and let a script write files, all inside the project, without a proposal for each step. Writes outside the project folder are refused as in every mode. Version control actions and project-file writes by an attached agent, and runs of Python plugins, still wait for you. The run keeps its **Undo run** button. The mode menu is unavailable while a proposal is waiting for you, while a run is in progress, with AI off, with no agent set up, or with no project open.

### Access

The access level limits what an agent can do regardless of the review mode. In the mode menu, this appears as **Session access**:

| Level | What the agent can do |
| --- | --- |
| `read` | Inspect the design. The bar shows **Read-only** |
| `design` | Read and edit the board and the schematic |
| `project` | Edit the design and write project files (default) |
| `all` | Edit files, use the network, and open programs |

Set your default level in `agents.json` (for example, `"level": "design"`). A project can lower the cap further by including a `.kelvin/agent-level` file in the project folder containing one word: `read`, `design`, `project`, or `all`. The lower of the two levels applies, so a project can never raise access.

### Conversations

Follow-up requests continue the same agent session until you start a new one. Open the provider menu in the bar for **Stop the run**, **History**, **New conversation**, **Rescan for agents**, and **Connect agents outside Kelvin...**.

**Stop the agent** (`Ctrl+.`, or `⌘.` on a Mac) ends all agent work that is in progress, also that of agents outside Kelvin, and turns those agents away. When no agent works, it ends the idle conversation or turns away the agent that the title bar shows.

## An outside agent over MCP

Kelvin includes an MCP server that works with any MCP client. Kelvin can configure Claude Code, Codex, Cursor, Droid, Claude Desktop, VS Code, Windsurf, Gemini CLI, and Zed automatically. There is no terminal inside Kelvin for this: you work in your agent's terminal or editor, while Kelvin acts as the tool server and (with `--attach`) the window where you review edits.

### Connect an agent

In Kelvin, open **Preferences > Common > Agents outside Kelvin** (the first-run screen offers the same list). Click **Connect** next to an agent to add a `kelvin` entry to its configuration file, or **Replace** to update an existing entry (the old file is saved as `<file>.bak`). Connect only the agents you use outside Kelvin.

From a shell, run `kelvin ax setup --print` to see what Kelvin writes, or install the configuration for one client directly:

```sh
kelvin ax setup --install claude-code
```

Supported client names are `claude-code`, `codex`, `droid`, `cursor`, `claude-desktop`, `vscode`, `windsurf`, `gemini`, and `zed`. Pass `--force` to replace an existing configuration after saving a `.bak` copy.

For any other MCP client, add Kelvin to its MCP configuration using the full path to the `kelvin` binary:

```json
{ "mcpServers": { "kelvin": { "command": "/full/path/to/kelvin", "args": ["mcp"] } } }
```

The binary lives at `/Applications/Kelvin.app/Contents/MacOS/kelvin` on macOS, `Kelvin\kelvin-cli.exe` inside the Windows install folder, and `Kelvin/kelvin-cli` on Linux. The installer does not add it to your `PATH`. Run `kelvin version` to confirm the path works.

### Work on files: `kelvin mcp`

`kelvin mcp [PROJECT]` serves a project directly from disk over stdio without needing the app open. The agent reads and edits the project through four default tools (`open`, `search`, `do`, and `render`), and every save runs Kelvin's checks first. Kelvin refuses a save that adds errors, changes rules, or leaves files unchecked unless the agent explicitly accepts those findings. Pass `--full-tools` to list all tools individually.

If the same project is open in Kelvin when an agent saves it, Kelvin displays `<file> changed on disk` and asks whether to **Reload** or **Keep this copy**. To review what the agent saved, use **Review changes** in the version control panel, `kelvin pcb diff` and `kelvin sch diff`, or `git diff`.

### Work in the open design: `kelvin mcp --attach`

`kelvin mcp --attach [PORT]` connects an outside agent to the design currently open in Kelvin over a local port (`47913` unless `KELVIN_ATTACH_PORT` sets another port). Edits appear in the app for review in the same way as edits from the agent bar, with the same mode, access level, **Accept**, and **Reject** controls.

An agent that is working stays on the tab it works in, and an agent that has been idle for 60 s moves to the tab you have in front of you on its next call. That call only tells it which project it left and which it is on now (nothing is done), and its next call works there. If you opened another project in the tab it works in, its first edit or save is refused and names both projects; it reads the design again and goes on. The overview of the design (`open`, `kelvin.summary()`) names the app that answered, with its process id and port, and the path of the open project, so you can tell a session that works in the app from a plain `kelvin mcp` that holds a project of its own.

When an agent is refused for its access level, the message names where the cap comes from: Session access in the app, the `--level` or `KELVIN_LEVEL` that the MCP server was started with, or the project's `.kelvin/agent-level` file, each with its value.

The app listens only while AI is on and the first-run steps are complete. Each time it starts listening, it writes a token to the settings folder, which `kelvin mcp --attach` reads. On macOS and Linux, only your account can read that file.

To use attach mode in your agent's MCP configuration, replace `"args": ["mcp"]` with `"args": ["mcp", "--attach"]`. Pass `kelvin mcp --level LEVEL` or set `KELVIN_LEVEL=LEVEL` to lower the access level for the session; the stricter setting wins.

## The headless command line

Without MCP, an agent or script can call Kelvin directly from a shell:

```sh
kelvin do board.kicad_pcb 'return kelvin.footprints()'
kelvin do board.kicad_pcb 'kelvin.apply("board.set_title_block", {revision:"B"})' --save
```

`kelvin do PROJECT CODE` runs one JavaScript script against a project. Without `--save`, the script runs as a preview: Kelvin shows its edits and rolls them back. With `--save`, the script applies the edits and writes the project through Kelvin's checked save. Run `kelvin ax search QUERY` to look up available calls. Exit codes are `0` (done), `1` (failed), `2` (bad command line), and `3` (`--save` did not save). See [Command line](command-line.md#agents) for the full reference.

## What an agent sees

By default, an agent sees four tools: `open` (a project digest), `search` (the API reference so the agent finds calls by asking), `do` (runs a script calling `kelvin.*` to preview or save edits), and `render` (renders an image of a part or the design).

Object names follow KiCad conventions: parts like `U1`, pads like `U1.3`, nets like `+3V3`, and layers like `F.Cu`. For long-running tasks, `do` returns a job that the agent polls or stops, and results stay readable by ID. See the [MCP reference](https://github.com/hridaya423/kelvin/blob/main/docs/ax/mcp.md) and the [long jobs page](https://github.com/hridaya423/kelvin/blob/main/docs/ax/long-jobs.md) for the full argument lists.
