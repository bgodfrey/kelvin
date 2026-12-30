# Placement for 0.4.0

The board palette, CLI and agent share three commands. KiCad found zero errors and zero open connections before and after all six edits. One undo restored every board item in each case.

- `board.place_pattern` takes parts, pattern and at_mm. Line, circle and grid use pitch_mm, grid also uses columns. Schematic uses the first unit of each reference on one sheet and an optional scale.
- `board.stretch` takes start_mm, end_mm, side_mm and by_mm. Straight edges, trace ends and zone vertices move independently. Other graphics move by their anchor.
- `board.test_points` takes nets and diameter_mm. It lists exposed surface pads, candidate contacts on straight outer traces and missing nets. It makes no edit. Confirm clearance for the physical probe and assembled parts.

The edit commands refuse locked items and check connections and design errors after refilling copper. Placement follows trace ends at pad centres. Off-centre attachments that would disconnect block the edit.

## Evidence for 99182eb963

On kelvin-c-3, Cargo built kelvin-app, kelvin and a scratch engine example. No permanent tests added. Each edit ran as one apply_batch call followed by save and one undo. The example compared the complete debug representation of all board items. KiCad checked the saved files with pcb drc --severity-error --format json.

- In a copy of the ECC83 project with a four-pad board and three connected traces, R10, R3, R1, R2 became R1, R2, R3, R10 on a line, clockwise circle and two-column grid. Schematic placement used R1 to R3 from the copied schematic at 0.4 scale. A 5 mm stretch moved two parts, two trace ends and the outline.
- On a separate copy of the original ECC83 board, stretching 1 mm to the right of x = 145 mm changed 40 items.
- Test points returned SIG at R1 pad 1 and listed UNKNOWN. At 2 mm minimum, SIG moved to missing. The original ECC83 board reported no suitable surface pad for GND. No changes or undo entry. KiCad returned 0 errors and 0 open connections before and after the read.
- kelvin do previews exercised all three commands through kelvin.apply. A pad moved onto the board edge was refused with memory and disk unchanged.
- Inspected kelvin-app --snap images in ~/place040 on the box. line.png, circle.png, grid.png and schematic.png show the connected paths in the requested arrangements. stretch.png shows the longer middle span. real.png shows the stretched ECC83 board with the outline closed.

The first pass used coordinate entry only. The follow-up below supersedes that limitation. The shared target predates this lane and was left intact. The box had 4.5 GB free before its final pause.

## Canvas and probe follow-up

Open Stretch across a line from the board palette. Click the line endpoints, a point on the moving side and its destination. Escape cancels. The four clicks feed the same command as coordinates. The picker draws both segments and shows the displacement. The shared hooks are the palette entry, picker export and picker state. The report also needs one exception in palette/form.rs because a read-only command has an empty diff.

The first headless run moved only the two right pads, from 60 and 70 mm to 75 and 85 mm. The full UI at 800×560 clipped the hint and the report button was disabled. The second run used form check and Enter. All four combinations produced the report and an enabled button. The last picker step now puts the prompt in the displacement readout. MCP saved all three D1 to D24 patterns, schematic placement and stretch. Fresh KiCad found zero errors and zero open connections before and after each. A crossing copper arc, grouped item and overflowing displacement were refused.

The probe check subtracts mask shrinkage from pad width and avoids mounted part bounds. If no pad fits, it samples seven points per straight outer trace and checks a round contact with a mask opening on a private board copy. It reports the trace and coordinates without writing. This is a conservative two-dimensional screen. It cannot check probe angle or component heights. Grouped and generated edits are refused. No permanent tests added.

### Follow-up proof

The CLI and app built on kelvin-c-3. A temporary headless scene on the box opened the palette command, called the picker through its click and hover paths, and submitted the report through Enter. I inspected all 12 images under ~/place040/ui, named cut, after-cut and probe040 with light and -dark variants at 800x560 and 1280x820. The 15 mm displacement kept the left pads at 40 and 50 mm and moved the right ones to 75 and 85 mm. The toast reported five changed items and offered Undo. The report showed a candidate at 45, 50 mm and a missing net. No scene hook ships. OS mouse dispatch and a separate interactive MCP attachment were not exercised.

The stdio MCP do tool ran on copied projects. Shuffling all 24 names with seed 31 gave D1 through D24 in exact order on a line, a circle and a six-column grid. Each saved board changed 24 parts and 23 traces. Those three saves, schematic placement and a stretch all had 0 errors and 0 open connections in KiCad before and after. The deliberately netless copper example kept its 6 existing KiCad errors and 0 open connections. The group, arc and overflow refusals changed no file.

Five read-only MCP probe calls added no undo entry. A bare pad was selected, while a reduced mask opening, a part body and a covered pad each led to a new contact on the trace. KiCad found 0 errors and 0 open connections after adding the proposed 0.6 mm exposed contact to a separate scratch copy. A net with covered pads and no trace was listed as missing. Its one existing open connection remained open.

The last run confirmed a single unclipped destination prompt in all four cut snapshots. A separate unattached drawing moved from x = 90 to 95 mm through MCP. KiCad reported 0 errors and 0 open connections before and after. The box is paused.
