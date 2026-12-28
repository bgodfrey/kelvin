# Kelvin MCP server: cancel, progress, annotations

The `kelvin mcp` server speaks MCP 2025-06-18 over stdio: JSON-RPC 2.0 messages, one JSON object per line, ended by a line feed, on stdin and stdout. Start it in the project folder: `do {path:"."}` opens the project there. One call runs at a time. Up to 16 requests can wait in arrival order. The server handles `ping`, `tools/list` and cancellation immediately. An overflow returns `-32000` and the request does no work.

Send independent reads together. For edits that depend on earlier results, batch them in one script or wait for each result. A failed edit can leave a queued save pending. Cancelling a waiting request removes it. Cancelling an active edit also refuses queued calls that could write. When a call returns a running job, poll or stop that job before sending more edits.

## Editing a title block

`kelvin.apply("board.set_title_block", {revision:"E"})` updates the revision and preserves the title, date, company and comments. Use an empty string to clear a field. Scripts that previously relied on omitted fields being erased must now pass `replace:true`. KiCad's `SetTitleBlockInfo` IPC message still supplies all fields and replaces the entire block.

## Reading only what you need

For a picture after an edit, include `look:"R1"` to see a part or `look:true` for the design. A failed picture appears under `look_failed`. Read the edit and save status before deciding whether to retry.

Use `search {query:"kelvin.find; type:Footprint; item.properties"}` to look up several names at once. Use `from` with the returned `next_from` to continue a long lookup. Use `do {code:"return kelvin.footprints()",select:"/*/reference"}` to get just the references. Use `job` with the returned result ID to read other columns from the same snapshot.

In a shell, `kelvin ax search 'items; item.properties'` works without a project. Run `kelvin ax query setup --args '{"page":"constraints"}' --project path/to/board.kicad_pro --json` to read project settings. For `items` and `footprint.candidates`, `--from` and `--limit` count rows. Pass `next_offset` as `--from` on the next call. Keep the same project and filters. Avoid specifying different bounds inside `--args` and on the command line.

For library names only, use `kelvin.lib.libraries({kind:"footprint", counts:false})`. This reads the tables without opening each catalog. Each page lists up to 40 libraries. Pass `next_from` as `from` to continue. Omit `counts` to get the size of each library or the reason it could not be read.

If you know the library, pass its exact nickname. For example, `kelvin.lib.find("0603", {kind:"footprint", library:"Resistor_SMD"})` limits both the search and the count. A missing or hidden library gives zero hits and a reason in `unread`. Omit `library` to search every visible library.

For a single footprint library, use `kelvin.query("footprint.candidates", {by_library:true, library:"Resistor_SMD", limit:5})`. The shell also accepts that query. Use `kelvin.query("library.items", {kind:"footprint", library:"Resistor_SMD", limit:5})` for a library's own list. The read-only shell excludes operations such as `library.items` that can contact a library server. In scripts, pass `next_offset` back as `offset`.

## Who is allowed what

`kelvin mcp` starts at level `project`, and `--level` or `KELVIN_LEVEL` can only lower it. At level `project` an agent edits the design, writes files in the project folder, simulates, and imports a design whose files are inside that folder. gEDA, LTspice and Altium schematics name other files, so their import needs level `all`.

To register Kelvin in an agent program, run `kelvin ax setup --install CLIENT`. `CLIENT` is `claude-code`, `codex`, `droid`, `opencode`, `cursor`, `claude-desktop`, `vscode`, `windsurf`, `gemini` or `zed`. The agent bar inside Kelvin starts OpenCode with its own private settings and Kelvin's tools only. Your MCP registration does not apply there.

## Replies while a person works

An attached reply can start with two lines. `here:` gives the view, and the selected parts with value, footprint, place, pins and nets. `person:` gives what the person moved, changed, added or removed since this session's last call, with the `kelvin.board.reroute` call when moved parts left connections open. Each line is sent only when it is new.

A bot's job may also change the project's own settings: net classes, design rules, text variables and the title block. They arrive in the chat as changes to accept, like any edit.

A save that would add a design rule error is refused, and the reply names the rule. If the person asked for exactly that, save again with `accept: ["error:hole_to_hole"]` and tell them what it breaks. Every other new error still stops the save.

## Drawing a schematic in sections

`kelvin.build` draws a new schematic of eight parts or more in titled frames. Pass `sections` to choose them and `notes` to print short facts beside them:

```js
kelvin.build({parts, nets,
  sections: {"USB-C input": ["J1", "R1", "R2"], "3.3 V supply": ["U2", "C1", "C2"]},
  notes: ["Hold BOOT and tap RESET to load firmware."]})
```

Without `sections`, Kelvin groups the parts by the chip or connector that they serve. `kelvin.tidy_schematic({sections, notes})` redraws a whole sheet in the same way. If a frame would change a net or add a finding to the electrical rules check, the sheet is drawn without frames and `no_sections` says why.

## Cancelling a call

A client sends `notifications/cancelled` with the `requestId` of the running call. The server discards the call's job and sends no reply for that request. Discarding is not stopping: nothing of the call is kept where the command checks its job between steps.

What stops today:

- `board.autoroute` through the agent tools. The router checks the job between connections and stages, and a discarded run keeps none of its tracks, so the design is as it was before the call. `max_seconds` still applies on top, through the same job.
- A script stops between `kelvin.*` calls only where the call it makes checks the job. JavaScript itself runs to its next `kelvin.*` call.

What does not stop: every other command runs to the end, including zone fill and DRC until their owners add the job check. If such a call had already changed the design when the cancel arrived, the change stays. The next `do` or `open` reply then starts with a line naming the cancelled call, for example `call 3 was cancelled after it had changed the design; the change is still there. do {undo: "undo"} takes it back`. The server never undoes by itself, because a person attached to the app may have edited in between.

An agent with a running job ID can send `do {job:"j3", stop:true}` to keep checked work. Add `drop_copper:true` to drop it. See [long jobs and retained results](long-jobs.md).

Attached calls (the app holds the design) cancel differently: the cancel withdraws the proposal the call is waiting on, and the call returns the cancelled error to its caller inside the app. No MCP reply is sent either way. When the client closes stdin, or when a write to stdout fails, `kelvin mcp --attach` closes its connection to the app at once, which ends the running call, and exits; keep stdin open until the last reply has arrived. Without `--attach` the server still answers the requests it has read.

## The attach wire

`kelvin mcp --attach [PORT]` is one client of this wire. A script that holds the token can be another. The app listens on TCP at `127.0.0.1`, port 47913 unless `KELVIN_ATTACH_PORT` says otherwise. It listens only while AI is on and the first-run steps are done.

The app writes a new token, 64 hex digits, to `attach-<port>.token` in the KiCad settings folder each time it starts to listen. On Unix only the owner can read the file. `kelvin mcp --attach` takes `KELVIN_ATTACH_TOKEN` when it is set and reads the file otherwise. A headless app takes its token from that variable too.

Each message is one JSON object on one line, ended by a line feed. A line that a client sends holds at most 4,194,304 bytes, and a longer one closes the connection.

### Fields a client sends

| Field | Line | Value |
| --- | --- | --- |
| `hello` | first | the agent's name, a string |
| `token` | first | the token, a string |
| `run` | first | the run ID that the app gave an agent it started (`KELVIN_AGENT_RUN`); `null` or absent otherwise |
| `level` | first | `read`, `design`, `project` or `all`; lowers the level the person set and never raises it. A value that is not a string counts as none |
| `chat` | first | the chat of a bot that Kelvin started; the connection then carries one window call, below |
| `tool` | call | a name from the lists below |
| `args` | call | the tool's arguments, an object. `args.why` is shown to the person as the activity |
| `cancel` | cancel | `true` |

The first line must arrive within 5 s. The app sends nothing back for a good one. A tokenless line with a `hello` is answered with `this MCP client is older than the Kelvin app: it sent no attach token. Use the kelvin binary that ships with this app`, then the app closes its side. A wrong token, an unknown level word or any other first line closes the connection with no answer. At most 16 clients are attached at a time, and the next one is closed with no answer. At most 8 connections wait to send their first line; a ninth closes the oldest.

### Replies and cancel

Each call gets one line back: `{"ok": value}` or `{"error": "message"}`. For most of the named tools `value` is `{"text": "...", "png_base64": [...]}`, where `png_base64` can be absent. Engine queries and commands called by their own name, `apply_batch`, `preview_batch`, `redo`, `vcs` and `project` return the engine's own JSON.

One call runs at a time on a connection. During a call, any line but a cancel is dropped and answered with `a call is already waiting; cancel it first`, ahead of the first call's reply. `{"cancel": true}` has no reply of its own. A call that waits for review, waits its turn or runs beside the frame is answered with `{"error": "cancelled by the client"}`. A change that was already applied stays. While no call is waiting, a line that is not JSON ends the session.

Other errors a client can meet: `the app closed`, `the app has no project open`, `the user stopped this agent in Kelvin; it can do nothing more` and `unknown tool: <name>`. With no project open the text goes on with the design the session was last served: ``the app has no project open; this session last served `Board V2` (<path>). Ask the person to open a project: calls follow the design that is open``. When a dialog is open, the text names it instead: ``the app has no project open; Kelvin is asking 'Recover unsaved changes', and the person must answer it in the app first``. While a project loads it reads ``the app is opening `<file>`; repeat the call``.

### Names the app answers

The app answers more names than `tools/list` shows. They are part of the wire, and each call passes the session level before it runs.

| Name | `--attach` sends it | `--attach` with `KELVIN_MCP_TOOLS=legacy` sends it |
| --- | --- | --- |
| `summary` | yes | yes |
| `check` | yes | yes |
| `observe` | yes | no |
| `render` | yes | yes |
| `search` | yes | yes |
| `edit` | yes | yes |
| `save` | yes | yes |
| `undo` | yes | yes |
| `execute` | yes | yes |
| `plugin` | yes | yes |
| `query` | yes | no |
| `vcs` | yes | no |
| `project` | yes | no |
| `find` | no | no |
| `open` | no | no |
| `redo` | no | no |
| `apply_batch` | no | no |
| `preview_batch` | no | no |

`observe` takes `{calls: [{tool, args}]}`, 1 to 8 calls of `summary` or `check`, and answers `{replies: [{ok} or {error}]}` in the same order. The app reads all of them from the design at one moment. Each call passes the session level on its own; any other tool refuses the whole batch before a call runs. A `summary` that fails ends the batch. A cancel stops the calls that have not started. `--attach` uses it for the checks of one `do` and for `open` with `focus` or `check`; against an app that does not know it, the client sends the calls one by one.

`render` with `to: "window"` shows in the person's open Kelvin window instead of making a picture. The attached surface lists the argument; an unattached `kelvin mcp` refuses it. It takes `view` (board or schematic), `focus`, `sheet`, `box`, `violation` and `marks`, and frames the window to the same box a picture of those arguments would show. The window switches to the board or the sheet, flies to that box, and draws each mark (point, line or box with its label) as a temporary overlay. The overlay is not saved, is not in undo and is in no file. It goes when the person presses Esc or its Clear control, when `render {to: "window", marks: []}` runs, when the next show replaces it, or when another project opens. A show needs only the `read` level and no review: nothing in the design changes, and the reply is `{view, sheet, box_mm, marks, outside}` with no picture. `outside` names the marks that lie beyond the framed box.

### The window call of a bot

The first bot of a chat has the tool `app`. Each call is a connection of its own: a first line with `token` and `chat`, one line with the arguments, one reply line. It works only while the person has that chat on screen and no dialog open. `show` points at parts of the bot's saved copy beside the chat. `find` lists commands. `run` starts one of these commands:

| Command | Effect |
| --- | --- |
| `AppearanceLight` | light window |
| `AppearanceDark` | dark window |
| `ToggleUnits` | next unit |
| `InchUnits` | inches |
| `MilUnits` | mils |
| `MetricUnits` | millimetres |
| `OpenPreferences` | opens Preferences |
| `Hotkeys` | opens the shortcut list |

Every other command becomes a button in the chat. Nothing runs until the person presses it, and the bot reads what they chose in the reply to its next call.

`kelvin.sim.run` in a script and the queries `sim.run`, `sim.signals` and `sim.trace` simulate the schematic that is open, unsaved edits included. `kelvin.sim.run` also takes SPICE text as `netlist`, with no schematic. It needs level `project`, and at that level every line of the text that the simulator gets must be on a list of safe commands, so a command that reads a file outside the project or runs a program is refused, and the refusal names the line. The other `sim.*` operations need level `all`. The app hands the schematic to a separate `kelvin` process that gives up its access to files, programs and the network before it reads the circuit, so a command in the circuit cannot use them. The rules for an attached agent:

- Model files are read from the project folder, the KiCad library folders and `SPICE_LIB_DIR`: at most 16 MiB for one file and 64 MiB for one run. A file or folder whose name starts with a dot is not read below those folders; the hidden attribute of the operating system is not checked. Links and files with a second name on the disk (hard links) are not read. A model file from another place must be copied into the project first. When a run fails, the reply can name up to three files that were not read, each with up to 200 characters of its path and the reason. A run that succeeds names none.
- `timeout` bounds one analysis: 1 to 300 s. Left out, it is 300 s for the queries and 30 s for `kelvin.sim.run`, which has to fit in the time that the script gets in all: 120 s, or 900 s for a plugin that is built into Kelvin. When the circuit steps a value through several runs, each run gets the whole `timeout`.
- The process has `timeout` plus 120 s to answer, and 300 s at the most: that covers its start, every run and its reply. An answer that comes later is not used. Writing the open sheets for the process counts too. The time that a call waits behind another call and the delivery of the reply to the agent do not count. The process can take a moment more to go away.
- The process ends when the call is cancelled, when the agent disconnects, and when the person stops the agent, turns AI off, opens another project or starts the practice tour. This holds for a script, a plugin run and both scripts of a plugin test as well, whichever tab is shown. A call that still waits then does not begin.
- While a script waits for a simulation the window stays live, in every view: the person can look around, press Esc or stop the agent. The design itself stays closed to edits until the script ends, as for each script. A simulation that another agent asks for by a query in that time is refused, because it would see the unfinished edits of the script.
- **Stop the agent** in Kelvin ends every call that has not finished, of every agent, and turns those agents away.
- Memory is 2 GiB, and what counts differs. Windows refuses the process more committed memory. Linux refuses it more data memory (`RLIMIT_DATA`: heap and private writable mappings); the program, its libraries and shared mappings do not count, so the total can be higher. macOS has no such limit for one process: Kelvin reads its memory about 50 times a second and ends it above 2 GiB, so for a moment it can hold more.
- `ngspice` cannot be given. The other simulator queries are refused, as before.
- A model that opens a file while the circuit runs, such as `filesource`, does not work.
- The circuit is the one a save would write. In a sheet from an older KiCad the parts can come in another order until it is saved.
- Where the operating system cannot lock the process, the call is refused and says so.

The attached MCP client sends a `do {setup}` patch as data to `execute`. The app reviews it like any other script. An attached save still needs the app's approval and the usual checks. Standalone automatic approval of exact settings does not apply.

The wire refuses `open` because the app holds its own project. `redo` applies at once, as `undo` does.

The app also answers every engine command and every design query by its own name, with `_` for each dot: `item.move` is `item_move`. A command called this way goes to the person's review, like `edit`. The Git queries are not answered by their own names; `query` takes them. The command and query families grow with the engine. A new name of any other kind goes into the table above.

### Which design a session serves

A session works on the design of its own tab while it is busy, and follows the tab the person has in front of them once it is idle. Busy means a call that runs or waits, a proposal that waits for review, an agent started from the agent bar, or a last call that ended less than 60 s ago. When an idle session makes its next call and another project is in front (opened in a new tab, switched to, or left when its tab closed), the app moves the session and answers that one call, whatever it is, with `{"error": "design_changed", "moved": true, "applied": false, "bound": {"project", "path"}, "active": {"project", "path"}, "next": ...}` and does nothing else; the call after it works on the open design.

Each session also keeps the design it last read as its bound design. When the open design changes under a session (another project opens in its tab), the first write (`execute`, `plugin` run, `edit`, `apply_batch`, a command by its own name, `save`, `vcs`, `project`, `render` with `save`) is refused with the same fields (`moved` is false) and nothing changes. A whole `summary` that is not `format: "json"` (`open` reads one) reads the design that is open now and binds the session to it; reads of any other kind already answer from the open design. The `format: "json"` summary that `do` reads after a script never rebinds, so a `do` cannot save a design that its script did not edit.

The whole `summary` (`open` and `kelvin.summary()` in a script) carries `app: {pid, port, project}`: the process that answered, the port it listens on and the path of the open project file. A call that answers without this field was not answered by the app. A standalone `kelvin mcp PROJECT` session never has it.

A level refusal in an attached session reads `this session runs at level L: the app's Session access is X, the MCP server asked level Y (or: asked for no level), the project's .kelvin/agent-level is Z (or: the project has no .kelvin/agent-level file); the cap that holds is ...`. The client adds `this MCP server was started with --level Y, KELVIN_LEVEL=W` for the flags that it was started with.

### Edits made while the person works

A write that rests on an old read is refused, and nothing changes. Attached sessions in Trusted mode apply at once, so the app keeps, per session, the revision of the agent's last read (`open`, `render`, any query) or last passed write, and refuses the next write when a change that the agent did not make came after it. Review and Auto-apply are not guarded by default: Review shows a proposal to the person, and Auto-apply puts the person in front of each run. `if_revision` guards them too.

Guarded calls are `execute`, `plugin` run, `edit`, `apply_batch` and every command by its own name; `undo` and `save` are not. Three refusals, all `{"applied": false}`:

| `error` | When | Fields |
| --- | --- | --- |
| `stale_revision` | The design changed since the agent's read, or since the revision in `if_revision` | `you_saw`, `now`, `changed` (the last 4 changes: `by`, `what`, `items`, `more_items`), `earlier_changes`, `changed_unknown` (more than 64 edits since, so the list is partial), `next` |
| `user_is_dragging` | The person holds an item in a drag or a tool gesture | `next` |
| `design_changed` | The session moved to the design in front after it was idle (any call, `moved: true`), or another design opened under it and it writes (`save`, `vcs`, `project` and `render` with `save` are guarded too) | `moved`, `bound`, `active` (each `project`, `path`), `next` |

`do` takes `if_revision`, the revision a call rests on (`kelvin.summary().revision` in a script, `now` in a refusal). The app refuses the call when its revision is another number, in every mode. In a local `kelvin mcp` session the `do` tool makes the same check. The agent's own edits never count as a change, so its writes in a row pass. `open {}` reads the design as it is now, and the same call then passes.

`kelvin.patch(edits)` is one atomic step with one undo: `kelvin.patch([{ref: "R1", value: "4k7"}, {id, width: 0.3}])` sets `value`, `fields`, `pos` (mm), `angle`, `layer`, `net`, `width` (mm) and `locked` on symbols, footprints, tracks, vias, zones and pads, and checks every entry before it changes any.

## Progress

A call that carries `params._meta.progressToken` gets `notifications/progress` about every 2 seconds while it runs:

```json
{"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":"tok","progress":2041,"message":"Routing 12 of 40 (2 s)"}}
```

`progress` is the elapsed milliseconds, so it always increases; `total` is omitted. The message is the job's phase label, with `done of total` when the job has counts, plus the elapsed seconds in parentheses. A call without a token gets nothing, and nothing is sent after the reply. The server declares no progress capability in `initialize`; progress is for the person and the logs, not for the model.

## Tool annotations

`tools/list` carries a `title` per tool and `annotations` where a hint differs from the MCP defaults (`readOnlyHint` false, `destructiveHint` true, `idempotentHint` false, `openWorldHint` true). Only the differing hints are written, and there is no `annotations.title`; the tool's `title` carries it.

| Tool | readOnlyHint | destructiveHint | idempotentHint | openWorldHint | Why |
| --- | --- | --- | --- | --- | --- |
| `open` | false | true | true | false | `discard: true` throws away unsaved work; the digest alone changes nothing |
| `do` | false | true | false | true | runs commands, scripts and plugins; it carries no hints, so the MCP defaults apply |
| `render` | false | true | false | false | with `save` it writes a PNG inside the project |
| `search` | true | false | true | false | reads the API reference |

The attached surface marks its `open` read-only instead: it only reads the digest of the design the app has open, and has no `discard`. The legacy surface carries titles. In `--full-tools`, queries with no declared effects or output paths have a read-only hint. Clients should treat annotations as untrusted.

In `--full-tools`, `tools/list` returns 32 tools by default. Send the returned `nextCursor` as `cursor` until the server omits it. The first request can supply `_meta["dev.trykelvin/tools"]` with a name `prefix` or a `limit` from 1 to 500. Clients that fetch all pages still load the entire catalogue.

## Usage data

When a client connects, `kelvin mcp` reads the `name` in `clientInfo` and maps it to a known agent, or to `other`. It sends that agent's name once a day and a daily total of its tool calls and tool errors, without an ID, unless **Share anonymous usage data** is off in Preferences. One anonymous count a day that a copy is in use is always sent. Tool calls, prompts and designs are never sent. `KELVIN_OFFLINE=1` and `CI` stop both. The [manual](../manual/window.md#usage-data) lists every field.
