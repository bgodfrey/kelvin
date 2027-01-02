# The window

This page explains how Kelvin's single window is arranged so you can open projects, switch editors, split the workspace, find commands, and move around the canvas.

Kelvin puts all of its editors in one window. The title bar holds the project name and the view switch, the canvas fills the center, editing tools sit in a strip at the bottom of the canvas, and **Checks** opens on the right.

![The Board view of a demo project: the appearance panel at the left, the Schematic, Board, and 3D switch in the title bar, the tool strip at the bottom of the canvas, and the Checks button at the top right.](images/window-board.png)

## Build your first board

Choose **Build your first board** on the welcome screen or in the Help menu. Kelvin opens a small LED project of its own and guides you through nine steps, from placing three parts to exporting Gerber and drill files. A step completes when your design shows that the work is done.

Choose **Pause** to save and hide the guide. Choose **Build your first board** again to continue where you left off, even after closing Kelvin. **Start the first board tutorial again** in the Help menu makes a new copy and keeps your earlier one.

## Projects and tabs

When you start Kelvin, the start screen lists **Recent projects**, or **Demo projects** if you have none. Choose **New project** or **Open Project** to create or open a `.kicad_pro` file. For a tool that needs no project, such as the calculator, the image converter or the plugin manager, search for it with `Ctrl+K` (`Cmd+K` on macOS).

Each project opens in its own tab. Click the project name in the title bar to open the project menu, where you can switch between open projects or use **Open Recent**, **Open Project...**, **New Project...**, **Editors**, **Show in Finder** (**Show in File Manager** on Windows and Linux), and **Close Project**. If the project is under version control, the menu also shows **Edit history** and the current git **Branch**.

**Close Project** (`Cmd+W` on macOS) asks to save and then shows the next tab or the start screen. With a dialog or palette open, `Cmd+W` closes only that layer. With no project open it closes the window.

### When a push is refused

If the remote has commits that you do not have, Kelvin offers **Pull first**. It brings them in and keeps yours, and you push again. If the remote only has the old version of commits you rewrote, Kelvin offers **Force push**. It replaces only those old versions, so it cannot delete someone else's commits.

When you and someone else changed the same board or schematic, a pull joins the two item by item. Kelvin asks only about items you both changed in the same way, for example the same part's value. It shows yours and theirs on the canvas: **Keep yours**, **Keep theirs**, **All yours** or **All theirs**, then **Join**. Nothing changes until you join. After joining, Kelvin fills the zones again and lists design problems that neither version had.

- To open another project in a new tab, run **Open Another Project** (`Ctrl+Alt+T`).
- To switch to the next or previous project tab, press `Ctrl+Shift+]` or `Ctrl+Shift+[`.
- To return to the start screen, run **Switch to Project Manager** (`Alt+M`).

Kelvin opens and saves the project's KiCad 10 files directly. If another program changes an open project file on disk (for example, an agent editing it through `kelvin mcp`), a dialog displays `<file> changed on disk` with two choices: **Reload** loads the updated project from disk, and **Keep this copy** keeps what the tab currently holds so your next save overwrites the change on disk.

## Views

Use the view switch in the title bar to pick one of seven views for the open project:

| View | What it edits |
| --- | --- |
| **Schematic** | The schematic sheets (`.kicad_sch`) |
| **Board** | The PCB (`.kicad_pcb`) |
| **3D** | The board in 3D |
| **BOM** | The [bill of materials](schematic.md#bill-of-materials): the fields of every symbol in one table |
| **Gerber** | Gerber and drill files, for inspecting fabrication output |
| **Footprint** | Library footprints |
| **Symbol** | Library symbols |

Press `Ctrl+1` for **Schematic** or `Ctrl+2` for **Board**. On a Mac, use `⌘1` and `⌘2`. These shortcuts switched places in 0.2.7 to match the tabs. Press `Alt+3` to open the **3D** view, `Alt+B` to open or leave the **BOM** and `Ctrl+3` to open the **Gerber** viewer. To open the **Footprint** or **Symbol** view, run **Footprint Editor** or **Symbol Editor** from the command palette. In a narrow window, the view switch collapses into a **Views** menu.

## Split view

Split view places two editors side by side, each with its own camera. Click the split icon in the title bar, or press `Ctrl+Shift+\`, to turn it on or off.

Click the chevron beside the split icon to open the split menu:

- Choose **Split with Schematic**, **Split with Board**, or **Split with 3D Viewer** to pick the partner view for the active editor.
- Turn on **Link Selection** to share one selection between both editors. Selecting `U3` in the schematic then selects `U3` on the board.
- Choose **Swap Sides** (`Ctrl+Alt+Shift+\`) to exchange the left and right editors.
- Choose **Close Split** to return to one editor.

Press `Ctrl+Alt+Left` and `Ctrl+Alt+Right` to move focus between the two sides, and press `Ctrl+Alt+\` to expand the focused side to the full window width. If the window is too narrow for two editors, Kelvin keeps one open and says so on the split button.

## The tool strip

Editing tools sit in a strip at the bottom of the canvas. The tools match the active view, and the strip hides while the agent bar is open (see [Working with AI](ai.md#the-agent-bar-inside-kelvin)).

- **Board view:** **Select**, **Place** (footprints and vias), **Route** (single track, differential pair, and the three length tuners), **Zone** (filled zones and rule areas), **Draw** (line, rectangle, circle, arc, Bezier, polygon, text, text box, and table), and **Measure**.
- **Schematic view:** **Select**, **Symbol**, **Wire** (wires, buses, bus entries, junctions, and no-connect flags), **Power**, **Label** (label, global label, hierarchical label, and directive label), **Text**, and **Draw** (sheets, sheet pins, lines, rectangles, circles, arcs, Bezier curves, rule areas, and images).

A button with a small chevron contains more than one command. Hover over any button to see its name and shortcut. If the window is too narrow for the full strip, the remaining tools move under a **More tools** button. To choose which buttons appear and set their order, open the editor's **Toolbars** page in **Preferences** (for example, **PCB Editor > Toolbars**).

## Panels

Kelvin keeps secondary panels tucked around the edges of the canvas. Press `Ctrl+\` to hide or show all panels at once.

- **Sidebar (left):** Toggle it with the sidebar button in the title bar or by running **Show Sidebar**. In the board view, it holds the appearance panel (**Layers**, **Objects**, and **Nets**), layer presets, and viewports. In the schematic view, it holds the **Sheets** tree. At the bottom of the sidebar, the **Selection Filter** (`Alt+F`) limits which object types a click can select.
- **Checks (right):** Press `Alt+C` or click **Checks** in the title bar to run DRC, ERC, and schematic parity. See [Checks](checks.md).
- **Properties (right):** Press `Alt+I` to edit the selected item in the tab beside Checks. With nothing selected, it shows the board or the sheet, and you can edit the title block there.
- **Net inspector (bottom):** Run **Net Inspector** from the command palette. Choose **Rules table** to [compare and edit the rules for each net](checks.md#compare-net-rules).
- **Search (bottom):** Press `Ctrl+G` in the board or schematic editor. On the board, it lists footprints, zones, nets, ratsnest, text, groups, and drills. On the schematic, it lists symbols, power, text, labels, and groups.

The footer of the canvas displays the current grid size and zoom level.

## Search and the command palette

Click the magnifier in the title bar, or press `Ctrl+K` (`Cmd+K` on macOS), to open the command palette. With no prefix, it searches commands, parts, nets, and check findings together; an empty box lists your recent commands and suggestions. Choose a part or net to select it and bring it into view, or choose a command to run it. Every command named in this manual can be run from the command palette by name.

Type a prefix to limit the search to one category:

| Prefix | Searches |
| --- | --- |
| `>` | Commands |
| `@` | Parts, by reference or value |
| `#` | Nets |
| `!` | Check findings (DRC and ERC) |
| `/` | Menu items, by their path |

For text search inside the active editor, press `Ctrl+F` to open **Find**, then press `F3` and `Shift+F3` to step to the next and previous match. In the schematic editor, press `Ctrl+Alt+F` to open **Find and Replace**.

## Menus

All of KiCad's menus are present. On macOS, open them from the system menu bar. On Windows and Linux, open them from the **Menu** button in the title bar. Each editor has **File**, **Edit**, **View**, **Place**, **Route** (board only), **Inspect**, **Tools**, **Preferences**, and **Help**.

The **Help** menu gives you direct links and references:

- **Help > Kelvin Manual** opens the first page of this manual (requires an internet connection).
- **Help > Help** opens the manual page for the active editor: Board, Schematic, or Fabrication for the Gerber viewer (requires an internet connection).
- **Help > Coming from KiCad** explains the differences for KiCad users.
- **Help > What's new** lists what changed in the version you run. See [Updates and what's new](#updates-and-whats-new).
- **Help > List Hotkeys** shows the keyboard shortcuts.
- **Help > Report a problem** opens a short form. Type one line about what went wrong. Kelvin lists what it would share: the version, KiCad compatibility, your system, your graphics card and a one-line summary of each recent problem (what failed, after which command, how often). Your home folder shows as `~` and your user name is removed. Remove a problem line, or leave the whole section out, with the controls beside it. The text of a problem, your board's file name and its item counts join the report only when you tick **Include my board details**. With AI on and Claude or Codex set up in the agent bar, **Draft with Claude** sends your line and the facts above to that agent as plain text; the sentence next to the button says so, and nothing is posted to GitHub. Kelvin starts the agent with no tools, no connection to Kelvin and no saved session, with your own settings and hooks for it switched off; agents you configured yourself in `agents.json` are not used for this. Return in the line field does not start it. If you untick the board box after a draft was written with board details, the text stays but cannot be sent until you edit it, tick the box again or draft it again. With AI off the form opens with an empty title and description. Closing the form keeps your draft for this board file until you discard it or file it. Choose **Review and file** to see the exact text. If the `gh` command is installed and signed in, Kelvin names the GitHub account that gh has active, reads it again just before it files, and files the issue only when you confirm; if gh does not answer, Kelvin stops waiting and leaves it running. Otherwise **Open on GitHub** shows the exact title and text the address carries (and says if it was cut to fit), opens a new issue in your browser with it filled in, and **Copy report** puts the full text on your clipboard. Esc goes back one step or stops what is running. Nothing leaves Kelvin until you click.

## Updates and what's new

### Updates

Kelvin can look for a newer release on GitHub and install it for you. The first-run setup asks once whether it may check. Change the answer later in **Preferences**, on the **Packages and Updates** page, under **Updates**:

- **Check for Kelvin updates** turns the check on or off. Kelvin checks each time it starts and every hour while it is open.
- **Install Kelvin updates automatically** lets Kelvin download a new version in the background and install it when you restart. With it off, Kelvin waits until you press **Download update**.

When Kelvin finds a newer version, a card with the release notes opens in the corner of the window, also on the start screen. It opens again when the update is ready to install. While a project is open, an item in the status bar shows the same update, for example **Restart to update to Kelvin 0.3.3**. Click it to open or close the card:

| State | Choices |
| --- | --- |
| A version is available | **Download update**, **Remind me later** |
| Downloading | **Close** (Kelvin installs it when you restart) |
| The download did not finish | **Try again**, **Remind me later** |
| Ready | **Restart now**, **Later**. Unsaved changes get the usual save prompt first |
| Kelvin cannot update this copy, for example because its folder is not writable | **Open release page**, **Remind me later** |

Kelvin installs a release only when its checksums carry a valid signature that the app can verify, and it checks the download against them before it unpacks anything. On Windows and Linux it unpacks the new version into its own folder next to the old one, so the old version stays until the new one has opened. If the new version does not open, the next start uses the previous one. On macOS it keeps the previous app in `~/Library/Application Support/Kelvin/previous` until the next update. Open that app yourself if the new version does not start. Updating a copy of 0.2.0 is not supported, because 0.2.0 has no launcher: the first automatic update starts from 0.2.1.

An AppImage on Linux is a single file that Kelvin does not replace. The update card says that a new version exists and links to the release page. Download the new AppImage and use it in place of the old one.

From a terminal, `kelvin update --check` only looks for a newer release. See [Command line](command-line.md#update-kelvin).

### Usage data

Kelvin sends a few anonymous numbers so that its developers can see how many people use it and what to fix. Nothing it sends carries an ID.

| Setting | What is sent | Default |
| --- | --- | --- |
| None: this count is always sent | Once a day, that a copy of Kelvin is in use: the date, the Kelvin version (and the one before it, after an update), the operating system and processor type, whether the app or an agent started it, and whether it is new or the first use this week or month | On |
| **Share anonymous usage data** | Days since you first used Kelvin. Totals for the day: saves, checks, exports and autoroutes. For each agent, such as Claude Code or Codex: that it connected, its tool calls and errors, and the edits you accepted or rejected. An agent that Kelvin does not know counts as "other" | On |
| **Help improve Kelvin** | The slowest start, board opening and design rules check of the day, with a rough board size. How many crashes, failed saves and failed updates there were. How many connections the autorouter finished. Which setup steps you reached and after how many minutes, such as opening your first board | On. You can untick it on the last step of the first-run setup |

Both switches are in **Preferences**, on the **Packages and Updates** page. When you turn one off, Kelvin also drops what it had counted but not sent.

Kelvin never sends file names, folder names, designs, prompts, error messages or anything you type. The numbers go to `trykelvin.app`, which passes them without your network address to PostHog, the service that adds them up. Without a network Kelvin keeps the numbers and sends them later. What it has kept is in `kelvin-usage.json` in Kelvin's settings folder.

### What's new

After an update, choose **See what's new** above the canvas. The notice appears once and goes away when you start working. You can reopen it from **Help > What's new** or [Search](#search-and-the-command-palette).

The buttons take you to each new feature. Which ones are available depends on your editor and selection: in 0.2.7, for example, **Open parts panel** needs an open schematic. Press `Esc` or click the close button to dismiss the panel.

## View controls

| Action | Input |
| --- | --- |
| Zoom to fit the board or sheet | `Ctrl+0` or `Shift+1` |
| Zoom in and out | Scroll wheel, trackpad pinch, or `Ctrl++` and `Ctrl+-` |
| Pan | Drag with the middle or right mouse button, or scroll with two fingers on a trackpad |
| Cycle the grid size | `N` |
| Switch between inches, mils, and millimeters | `Ctrl+U` |
| Highlight the net under the cursor | `` ` `` (backquote) |

See [Keyboard shortcuts](keyboard-shortcuts.md) for the complete list.
