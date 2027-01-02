# Working with AI

This page explains how to enable or disable AI in Kelvin, pick between the three ways to run an agent, connect an external agent such as Claude Code or Codex, and review, accept, reject, or undo every edit an agent proposes.

AI is optional. Designing, checking, and exporting a board need no AI, no account, and no internet connection. Kelvin has no built-in model and no built-in terminal. Instead, it gives an agent tools to read and edit the design and lets you review each change before it lands.

## Three ways to use an agent

| | Agent bar | Outside agent over MCP | Headless command line |
| --- | --- | --- | --- |
| Where you type | Inside Kelvin (`Ctrl+J`) | In your agent's own terminal or editor (for example, Claude Code, Codex, or Cursor) | In a shell or script |
| Who starts the agent | Kelvin launches an agent you installed (`claude`, `codex`, `droid`, or `opencode`) | You start it | You, or CI |
| What it can touch | The design open in Kelvin, through Kelvin's tools only | Project files on disk (`kelvin mcp`) or the design open in the app (`kelvin mcp --attach`) | Project files on disk |
| Who reviews changes | You, in Kelvin (**Review**, **Auto-apply** or **Trusted**) | With `--attach`: you, in Kelvin. With `kelvin mcp`: the checked save, then you in the app or git | The checked save, then you |
| Needs the app open | Yes | Only for `--attach` | No |
| Best for | Quick edits to the board in front of you | Long jobs, scripts, and agents that also edit code or other files | CI, batch jobs, and tools without MCP |

## Turn AI on or off

During a KiCad import, **Use AI in Kelvin?** offers three choices. **Agent mode** opens Kelvin with bots that plan, draw, lay out and check boards. **Only in the editor** keeps the board in front with chat beside it. **No AI** skips the agent setup.

The first two choices show which agent configurations Kelvin can update. You can choose how much technical detail you want in replies. Review those choices before you finish the import.

Use **Preferences > Common > AI and agents** to change either setting later. The command palette also has two shortcuts.

- **Turn AI off** closes the agent bar, stops listening for agents, and ends running sessions. If Kelvin is set up in agents outside it, it then asks **Remove Kelvin from your agents too?** and lists their configuration files. Choose **Remove** or **Keep them**.
- **Turn AI on** restores them.

Kelvin saves your choice. While AI is off, the agent bar, agent commands, and MCP connections to the app are unavailable.

## Agent mode

When AI is on, starting Kelvin without a project opens **Bots** after setup. Write to **Chief** and describe the board in your own words. You can stay in the conversation. **View design** opens the drawing beside it. Press **F9** to work in the editor, then **F9** again to return to the same chat. **Ctrl+J** opens the agent bar in the editor.

**Accounts** lists the agents Kelvin found. Use the menu below your message to pick an account, model and reasoning effort for the next turn. If you run out of credit, you choose whether to switch accounts. **All conversations** opens earlier work. Search also matches messages and drafts.

### Start a board

Set the dimensions, power source, connections, quantity and parts budget in the brief. Add a case if you need one. Choose **Build it** when you agree with the plan. Projects checks the pin connections and part evidence before drawing. It may ask you for a missing part number or a decision that changes the design.

A board can be available to inspect while checks are still open. Read the unresolved points before you rely on it. The package needs verified checks, a fresh review, current supplier quotes and any requested case. Kelvin never places an order for you.

### Work on an open design

Choose a bot or type **@** in the message box. You can continue working while a bot works on its copy. **Review changes** lets you examine the proposal. If you both changed the same object, resolve the overlap before accepting. Undo reverses the accepted changes together. **Second opinion** gives Reviewer a separate look at the proposed work.

The button in the message box sets how far a bot may go. By default it waits for your word on the plan, on choices that matter, and before your project changes. **Full access** goes straight through without asking and can search the web. It saves a version of your project first.

Use **+** above the bot list to create a bot. Start from a job description, a copy of another bot or a conversation. Check the requested tools before granting access to an imported bot. Schedules run while Kelvin is open.

### Archive finished helper chats

Open **Crew** and hover over a finished helper. Press the minus button or focus the row and press Delete. Check the name and choose **Archive**. To clear several chats at once, choose **Archive finished**. This also includes stopped and failed helpers. The lead, running helpers and those waiting for an answer stay visible.

Archive hides the rows in Crew and the sidebar. It keeps the messages in the crew journal. Choose **Restore** to bring back all archived helpers for that crew. A helper that resumes work reappears automatically.

### Check a board before you order

Open a new chat with a project and choose **Check it before I order**. The first time, Kelvin asks before it sends part numbers to LCSC or downloads datasheets. The bot lists faults first, then stock and prices, then replacements for parts that are out. Recommended fixes and replacements in the same package start ticked. Untick what you don't want, then send the rest. Kelvin changes nothing before that. With nothing ticked, one button makes the order files in the project's `order` folder: Gerbers, parts list, part positions and what to enter at JLCPCB.

### Try a case or a first program

Ask the **Case** bot for the case you want, such as a plain printed box, a clear lid or a curved aluminium body. It chooses the shape, material and way of making it, or you say which. Printing at home, resin, nylon, CNC, metal printing and moulding each have their own design rules. Kelvin checks that the board, its parts and the plugs fit, and shows a studio photo of the result with an ordering note for each piece.

Measure the board and check the mounting holes, openings and missing models before you make a case. The first build asks to download the case tools, about 250 MB. You can also check an existing STEP file that uses the board's origin and orientation. A clean part check still leaves plug access, fasteners and print tolerances to verify.

In **Firmware**, choose **Build a startup test** to check an Uno R3 and a single Adafruit BME280 breakout. This first program uses AVR Clang on Linux or macOS. **Save firmware** creates a new folder beside the project with the pin plan, assembly, binary and instructions. It leaves any existing files alone. Read the instructions and check the actual board and port before choosing **Upload to Uno**. The final confirmation replaces the program on that board using AVRDUDE.

## The agent bar inside Kelvin

Press `Ctrl+J` (`Cmd+J` on macOS) or click the sparkle button at the right end of the tool strip. The agent bar replaces the tool strip at the bottom of the canvas. Type a request and press `Enter` (press `Shift+Enter` for a new line).

![The agent bar at the bottom of the canvas with a request typed in, the agent picker at its left, and the mode, Review, at its right.](images/agent-bar.png)

### Read the full conversation

Open the agent menu on the left of the floating bar and choose **Chat sidebar**. You can also use the sidebar button on the bar or **Full chat** in the History preview. Chat uses the same place on the right as Checks. Drag the divider to resize it, or double-click the divider to reset its width. Kelvin remembers the sidebar and its width.

![The Chat sidebar beside the board. A request is in a bubble on the right, the answer below it has a table and a list, and the request field is at the bottom.](images/agent-chat.png)

Click **4 steps** (the number varies) to see what the agent did for a request. You can select and copy any text. When you scroll up, a round arrow button takes you back to the latest message.

While an agent works, you can type the next request. The send button is a stop button until the run ends. When a proposal arrives, click its title to inspect the changes. The bar shows who proposed them, the review mode and the design revision.

The button with the small bar at the top of the sidebar moves the chat back to the floating bar, with the same draft and conversation. Opening Checks does the same.

### Choose a model and reasoning effort

Open the agent menu on the left of the bar and select **Codex**, **Claude**, **OpenCode**, **Antigravity** or **Grok Build**. Open the menu again and choose **Model** or **Reasoning effort**. On wider windows, the model button also opens the list directly. Choose **Default** in either list to let the agent decide that setting.

Kelvin remembers both choices for each agent in each project. Changing a choice starts a fresh agent session on the next message. Earlier messages remain in **History**. Wait for any active request to finish before switching.

Codex lists visible models from its local `models_cache.json`. If the list is empty, sign in and run Codex once, then reopen the menu. Choosing a model shows its reported effort levels and resets any incompatible effort to **Default**. Kelvin still ignores the user's Codex configuration and keeps the same tool restrictions. Claude Code uses model aliases. Availability and effort support depend on your CLI version and account.

OpenCode lists the models that `opencode models` shows for your providers, with your own providers before the free `opencode/` models. The list takes a few seconds the first time. **Reasoning effort** appears only for a model that has variants.

### What it needs

The bar contains no model. It runs an agent program already installed on your computer and signed in with your own account:

| Program | Looked up as | Notes |
| --- | --- | --- |
| Claude Code | `claude` | |
| Codex | `codex` | Kelvin starts Codex without your `config.toml`, so sign in with `codex login` or set your key in `agents.json` |
| Droid | `droid` | |
| Antigravity | `agy` | Sign in with `agy login`. Kelvin reads the list from `agy models` |
| Grok Build | `grok` | Sign in with `grok login`. Kelvin reads the list from `grok models` |
| OpenCode | `opencode` | Version 1.19 or later, and OpenCode 2. Works with cloud providers and with local model servers such as Ollama and LM Studio. The model must be able to use tools |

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

Set `like` to `claude`, `codex`, `droid`, or `opencode` to pick the command-line syntax Kelvin uses. Set `program` to a name on your `PATH` or a full path. Any value in `env` starting with `$` is read from your environment, and `$$` writes a literal `$`.

For Antigravity and Grok Build, open **Accounts** and choose **Allow** beside the program. You can then select it in the agent bar or for Chief. Kelvin connects the program automatically. Review, Auto-apply and Trusted govern edits through Kelvin. Kelvin cannot restrict what these programs do with their own tools outside Kelvin.

Claude Code runs with its own tools disabled and only Kelvin allowed, Droid runs with `--only-tools MCP:kelvin`, Codex runs with its shell, browser, and web search disabled and read-only file access, and OpenCode runs as an agent that may call only Kelvin's tools. Press **Allow downloads** in chat or Checks to let agents search the web and download datasheets for this project. Searches send part numbers to a search engine. Ask again in the same chat.

### OpenCode

Kelvin starts OpenCode with your sign-in and your model settings: `provider`, `model`, `small_model`, `enabled_providers` and `disabled_providers` from your global OpenCode configuration. It leaves out everything else, including your MCP servers, plugins, custom tools, agents, permissions, instructions, formatters and any configuration in the project folder. A provider that signs in through a plugin does not work in the agent bar. If a setting that OpenCode takes from your organization or your computer's management adds tools, MCP servers or plugins, Kelvin does not start OpenCode and tells you why.

An API key held in an environment variable is not passed on by itself. Name it in `agents.json`:

```json
{
  "agents": [
    { "name": "OpenCode (OpenRouter)", "like": "opencode", "program": "opencode", "env": { "OPENROUTER_API_KEY": "$OPENROUTER_API_KEY" } }
  ]
}
```

### Review, accept, reject and undo

Choose how edits apply with the mode button on the bar.

- **Review** keeps each edit pending until you accept it. Click the title for details. Use the eye button to compare the proposed change with the original. **Show change** brings the proposal into view.
  - For an edit with no new local violations, click **Accept** or press `Ctrl+Enter` (`Command+Enter` on Mac).
  - If the preview finds new violations, **Review issues** opens the findings beside the drawing. Click a finding to mark it on the board. Use Up and Down in the list, or Home and End to jump to the first and last findings. The preview checks the area near the change. Use **Checks** for a full board check.
  - If the check could not run, **Review change** opens the reason. After review, use **Accept** in the panel or press the shortcut again to apply the edit. Esc closes the details and leaves the proposal waiting.
  - Use **Reject** or `Ctrl+Backspace` to discard a proposal. **Stop** or `Ctrl+.` stops a running agent. If the design has changed, refresh the preview when offered or dismiss the proposal.
  - Undo an accepted proposal with `Ctrl+Z`. A proposal containing several edits takes one Undo.
  - For a request to run an operation, **Allow** runs it once. **Don't allow** declines it.
- **Auto-apply** ("Apply edits immediately. Keep or undo the whole run at the end."): Edits apply as the agent works, and the run ends with **Keep** (`Ctrl+Shift+Enter`) or **Undo run** (`Ctrl+Shift+Backspace`). **Undo run** reverts every edit made during the run.
- **Trusted** ("Apply edits and save inside the project without asking. Undo the run any time."): Choose it when you trust the session. Edits apply as in **Auto-apply**, and the agent can also save the project, render with a save, scaffold a plugin, and let a script write files, all inside the project, without a proposal for each step. Writes outside the project folder are refused as in every mode. Version control actions and project-file writes by an attached agent, and runs of Python plugins, still wait for you. The run keeps its **Undo run** button. The mode menu is unavailable while a proposal is waiting for you, while a run is in progress, with AI off, with no agent set up, or with no project open.

### Agents outside Kelvin

An agent that joins an open project with `kelvin mcp --attach` has its own review setting. It does not follow the mode button in the bar. Open **Preferences > Common > Agents outside Kelvin** and choose **Review** (the default), **Auto-apply** or **Trusted**. The choice applies to every project on this computer after you save the preferences. If an agent waits for your approval and you want it to work on its own, change it here. The access level still limits what the agent may do.

### Follow an agent

When an agent changes the design, a cursor with its name appears on the board or sheet it edited, and the changed items are outlined for a moment. Click **Follow** beside the name to keep the agent's latest change in view. Following stops when you move the canvas or change the view. The command palette has the same command: **Follow or stop following the agent**.

### Access

The access level limits what an agent can do regardless of the review mode. In the mode menu, this appears as **Session access**:

| Level | What the agent can do |
| --- | --- |
| `read` | Inspect the design. The bar shows **Read-only** |
| `design` | Read and edit the board and the schematic |
| `project` | Edit the design, write project files, simulate the circuit, and import a design whose files are inside the project folder (default) |
| `all` | Edit files, use the network, and open programs. Also needed to import gEDA, LTspice and Altium schematics, which can name other files |

Set your default level in `agents.json` (for example, `"level": "design"`). A project can lower the cap further by including a `.kelvin/agent-level` file in the project folder containing one word: `read`, `design`, `project`, or `all`. The lower of the two levels applies, so a project can never raise access.

### Conversations

Follow-up requests continue the same agent session until you start a new one. Open the provider menu in the bar for **Stop the run**, **History**, **New conversation**, **Rescan for agents**, and **Connect agents outside Kelvin...**.

**Stop the agent** (`Ctrl+.`, or `⌘.` on a Mac) ends all agent work that is in progress, also that of agents outside Kelvin, and turns those agents away. When no agent works, it ends the idle conversation or turns away the agent that the title bar shows.

## An outside agent over MCP

Kelvin includes an MCP server that works with any MCP client. Kelvin can configure Claude Code, Codex, Cursor, Droid, OpenCode, Claude Desktop, VS Code, Windsurf, Gemini CLI, and Zed automatically. There is no terminal inside Kelvin for this: you work in your agent's terminal or editor, while Kelvin acts as the tool server and (with `--attach`) the window where you review edits.

### Connect an agent

In Kelvin, open **Preferences > Common > AI and agents** (the first-run screen offers the same list). Click **Connect** next to an agent to add a `kelvin` entry to its configuration file, or **Replace** to update an existing entry (the old file is saved as `<file>.bak`). Connect only the agents you use outside Kelvin.

From a shell, run `kelvin ax setup --print` to see what Kelvin writes, or install the configuration for one client directly:

```sh
kelvin ax setup --install claude-code
```

Supported client names are `claude-code`, `codex`, `droid`, `opencode`, `cursor`, `claude-desktop`, `vscode`, `windsurf`, `gemini`, and `zed`. Pass `--force` to replace an existing configuration after saving a `.bak` copy.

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

## What an agent can do

An agent works with the design by name, in one script per job. It can, for example:

- **Parts and nets:** change values, footprints and symbols, swap a symbol and keep each net on the pin with the same job, remove parts, rename parts and nets everywhere, compare every pin with a wiring list, keep build variants, and write a bill of materials.
- **New work:** add parts wired, placed and routed, repeat a sheet or a group of parts several times, draw a schematic from a board that has none, and make a library part from its package sizes.
- **Board:** set the outline (also from a DXF file), mounting holes, keep-outs, milled slots, copper pours, printed text and solder paste, set the solder mask and paste openings of single pads, match track lengths, and route several traces at once.
- **Rules:** write spacing rules for nets by name, plus rules for track width, vias, layers and distance to the board edge.
- **Checks and output:** run DRC and ERC, measure the gap and the copper path between two pads, check a fabrication folder, simulate with SPICE, list what changed since it opened the project, and export Gerbers, pictures and single layers.
- **Files:** read and write text and CSV files in the project folder, resolve Git merge conflicts in KiCad files, and read a folder or zip of Gerbers back into nets and pads.

The script reference is the `do` tool's own description, and `kelvin ax search NAME` explains one call. A save still runs Kelvin's checks first.

## Work on the same design as your agent

With `kelvin mcp --attach` or the agent bar, the replies that the agent gets also tell it what you are looking at and what you did:

- A `here:` line names your view and the parts you selected, with their pins and nets. You can say "this resistor" and the agent knows which one.
- A `person:` line names what you moved, changed, added or removed since the agent's last call. If you moved parts and left connections open, the line gives the call that routes them again.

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
