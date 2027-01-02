# Checks

This page shows how to run KiCad's three design checks in Kelvin (**DRC** for the board, **ERC** for the schematic, and **Parity** between the two), work through findings on the canvas, manage exclusions and rule severities, and export reports.

All three checks live in the **Checks** panel on the right side of the window. You can also run the same checks headlessly from the shell; see [Command line](command-line.md#run-checks-and-exports-without-the-app).

## Open Checks

Press `Alt+C` or click **Checks** in the title bar. The button displays the error and warning counts from the last run, and its tooltip reports the current state: **Running**, **Incomplete**, **Cancelled**, **Out of date**, or **Not checked yet**. A result becomes **Out of date** whenever the design changes after a check finishes.

Use the segmented control at the top of the panel to switch between **DRC**, **ERC**, and **Parity**. DRC requires an open board and ERC requires an open schematic; if you open the panel from the wrong view, it tells you.

![Checks open on the right after a DRC run: the DRC, ERC, and Parity tabs, the error and warning counts, the list of violations, and the detail of the selected one.](images/checks-drc.png)

## Run a check

Click **Run DRC** or **Run ERC** at the bottom of the panel. You can also start them from **Inspect > Design Rules Checker** in the board editor, **Inspect > Electrical Rules Checker** in the schematic editor, or the command palette.

While a check runs, the panel displays the current phase and a **Cancel** button. If you edit the design while a check is running, Kelvin discards the result and prompts you to run it again.

Click the options button at the bottom right (**Options, reports, rules and markers**) to configure the check, save a report, clear markers, or edit design rules:

| Option | Applies to | What it does |
| --- | --- | --- |
| **Refill all zones before performing DRC** | DRC | Refills zones first so checks match the copper that will be fabricated |
| **Test for parity between PCB and schematic** | DRC | Includes the schematic parity test in the DRC run |
| **Report all errors for each track** | DRC | Lists every violation on a track instead of stopping at the first |
| **Cross-probe Selected Items** | ERC | Selecting a finding also selects its items on the schematic |
| **Center on Cross-probe** | ERC | Centers the schematic on the cross-probed items |
| **Show all errors** | ERC | Displays all ERC errors |
| **Save report** | Both | Writes the findings to a report file |
| **Delete all markers**, **Delete exclusions too** | Both | Clears markers from the design |
| **Edit design rules** | DRC | Opens the DRC rule editor |

## Read the results

After a run finishes, the panel shows the timestamp of the check and filter chips for **errors**, **warnings**, and **ignored** findings. Click a chip to show or hide that category.

Findings are grouped by rule. For DRC, the groups are **Violations**, **Unconnected items**, **Schematic parity**, and **Ignored tests**. Select any finding to see its description, the items involved, its location on the board or sheet, and (for clearance or size rules) the measured value against the rule limit.

- To jump to a finding on the canvas, select it and click **Zoom to issue**, or press `Shift+Enter` in the list.
- To select a specific item involved in a finding, click that item in the detail view.
- To step through findings in order, use the up and down arrows beside **1 of N**, or run **Next Marker** and **Previous Marker**.
- To copy a finding as text, click **Copy**.
- To search findings from anywhere in the window, open the command palette and type `!` (see [Search and the command palette](window.md#search-and-the-command-palette)).

## Exclusions and severities

Right-click a finding for its context menu, or use the buttons below the selected finding. Kelvin saves severities and exclusions in the project files so KiCad 10 reads them.

- **Exclude or restore one finding:** Click **Exclude** under the finding, or choose **Exclude this violation** in the menu, so it no longer counts. Use **Exclude with comment** to record a reason, and **Add comment** or **Edit comment** to update the note later. Choose **Remove exclusion** to restore an excluded finding.
- **Exclude or restore in bulk:** Choose **Exclude every '<rule>' violation** or **Remove every exclusion of '<rule>'** to change an entire rule at once. To act on a subset, select several findings and choose **Exclude N violations** or **Remove N exclusions**.
- **Change rule severities:** Choose **Make '<rule>' an error**, **Make '<rule>' a warning**, or **Ignore '<rule>'**. Ignored rules appear under **Ignored tests**, where a right-click changes their severity again. Choose **Edit violation severities** to adjust all severities, or **Edit pin-to-pin conflict map** on a pin conflict finding.
- **Quick fixes and markers:** On an ERC finding for a power pin with no driving output, choose **Add PWR_FLAG to this net**. To clear markers, choose **Delete marker** on one finding or **Delete all markers** from the options menu.

## Parity

Open the **Parity** tab to compare the board with the schematic and list any parts, nets, or fields that disagree. When they match, the panel displays **The board and the schematic agree on parts, nets and fields.** Enabling **Test for parity between PCB and schematic** runs the same comparison during **Run DRC**.

## Compare net rules

Open **Net Inspector** from the command palette and choose **Rules table**. The table shows preferred track width, minimum clearance, preferred pair gap, maximum length and target impedance. A blank gap means Kelvin found no matching differential partner.

Click a net name to see which class, board setting or custom rule supplies each value. Clearance depends on the other net. A range in the table opens the breakdown. **Assumed** means Kelvin evaluated the rule with a test track outside the board because a track was missing on that layer. A location rule can give a different answer once you route there. Run DRC on the actual layout before fabrication.

Click a single value, enter the new value and press **Enter**. Use **Escape** to cancel or **Undo** to reverse a change. For a different limit, click the net name and choose **Edit** beside the rule. The default edit writes a net-specific rule to the project's `.kicad_dru` file on save. Editing the source can change every net that uses it.

Impedance targets use the project's net classes and tuning profiles. A differential target applies to both nets. If other nets share the class, give the selected nets a separate class before changing their target.

## Check a rule preset

In the **Rules table**, click a net name, then **Presets**. Review the distances in your current units.

* **Hand solder** starts at 0.30 mm for width and first bend. Clearance starts at 0.25 mm or the strongest existing clearance, whichever is larger.
* **USB 2.0** and **USB 3** use both sides of a named pair. Check the proposed widths and gap for each layer against the board stackup. Both presets target 90 Ω differential impedance.
* **High voltage** requires approved values for clearance and spacing between layers. Kelvin cannot determine those values from voltage alone. A spacing check cannot establish electrical safety or verify creepage.

Refill zones before you choose **Check copper**. Kelvin checks how the trace fits across the pad, the distance from pad copper to the first bend and, if you enter an interlayer limit, the separation between copper surfaces on different layers. That last check uses saved copper fills and the stackup thicknesses. Review any skipped checks, including arcs that start inside pads. Choose **Show** on a finding to locate the copper.

**Apply rules** changes the KiCad routing rules in one undo step. It leaves existing tracks in place. The pad, first bend and interlayer checks run here on demand. KiCad DRC does not run them or store those limits. Repeat the checks after editing the layout and run DRC before export.

## Other inspections

To see why a clearance or rule applies to the current selection, open **Inspect > Clearance Resolution** or **Inspect > Constraints Resolution**. Run **Compare Footprint with Library** or **Compare Symbol with Library** to see how a placed part differs from its library entry. Open **Inspect > Show Board Statistics** to count the items on the board.

## Check the design against its datasheets

The **Chips** tab of Checks asks your connected AI agent to compare the chips and other parts with their datasheets before you order. It needs AI features turned on and an agent (see [Working with AI](ai.md)). Press **Check datasheets**. It takes a few minutes, findings arrive one at a time, and **Stop** ends the run.

- **What it can and cannot do:** In tests it found about 6 in 10 of the mistakes that board makers later had to fix, and about one warning in 40 was wrong. An empty list is not an all-clear. It does not check the layout, prices or stock.
- **Findings:** Select one to see the part on the board or schematic, why it is a problem, a suggested fix, and the datasheet page and words that show it. **Not proven** means Kelvin could not find those words on that page. **Out of date** means the circuit around the finding changed after the check. **Dismiss** asks for a reason, and a dismissed finding stays dismissed.
- **Not checked:** The agent lists the parts it could not check and why. A part with no order number is usually one of them.
- **Downloads:** Kelvin downloads no datasheets for a project until you press **Allow downloads**. Allowing it also lets the check and agents in chat search the web, which sends part numbers to a search engine. The permission is kept in your Kelvin settings, not in the project.
- **Stored datasheets:** They are kept in `.kelvin/datasheets/` inside the project and can take over 100 MB. Git and local history leave them out. **Clear datasheets** deletes the ones Kelvin downloaded; findings and files you put there yourself stay. **Open datasheet** opens only a PDF or a public web address.

## Checks and agents

When an agent saves through the MCP server or `kelvin do --save`, Kelvin refuses the save if the checks find new errors, changed rules, or unchecked files. See [Working with AI](ai.md).

## Signal checks

The **Signal** tab lists where the board differs from the signal types you set (see [Signal type](board.md#signal-type)): a track of the wrong width, a pair with the wrong gap, or no solid plane below it. Click a line to zoom to the spot. These are Kelvin's own checks. DRC and its reports do not include them.
