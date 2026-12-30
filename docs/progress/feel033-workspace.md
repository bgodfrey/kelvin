# Reopening a project and working in a narrow window

On Windows at 960 × 640 the navigator now leaves 716 points for the board. The baseline left 480. Properties and Checks share the right edge. One click, or the mapped Toggle Inspector command, brings up Properties. When it is tucked away, selection details stay with the navigator. A pin lets the user keep both sides open on a single drawing. With both sides pinned there are 480 points for the board beside Properties or 440 beside Checks. Grid and zoom stay accessible directly.

The split keeps two drawing areas at least 320 points wide. A tool, selection or measurement can stay in view when the dock changes. A compensating camera shift reverses only when the target and camera are still the same. Changing the target or navigating cancels the return. Opening and closing a dock takes effect at release. A spring on the parent used to move the hit area while its final bounds were already in use.

The editor stores the last view, split layout, link, panel visibility, layer, sheet path and both cameras in the user's Kelvin settings. A fitted view remains fitted. A project opened directly uses the remembered view. An explicit board or schematic wins over the last view. An unavailable sheet or an implausible camera falls back to fit. The tab owns its layout. Switching tabs does not write settings. Temporary proposal inspection does not replace the user's working camera.

## Input and results

Evidence lives under output/feel-033/implementation in the original checkout. Windows runs used the app's native event and PNG capture path with private copies of pic_programmer. The Linux runs used keyboard and pointer input in a private X11 display with no network and no user desktop. Each restart closed the normal window with Alt+F4 and started a new process.

- pc-narrow0 shows the old layout. pc-narrow1 exposed clipping on C1 and loss of a split when opening Checks. pc-narrow2 captured 109/109 cases. Inspected overview, sheet and view-only at 960 (dark, 1.5×) and 1440 (light), with linked-checks and sheet-checks.
- pc-narrow3 failed 8/19 pixel comparisons despite equal camera centers. pc-dock-before and pc-dock-after compared opening at 83, 150 and 300 ms from pointer down. Release occurred at 80 ms. The corrected build passed 22/22 drawing comparisons including 17 round trips.
- pc-dock4 produced 80/80 captures. verify_dock.py checked 320 control bounds, 26/26 drawing comparisons and 12/12 fresh picks. After opening Checks the script moved to the same GND pad 30, 130 or 570 ms after release and clicked 50 ms later. The right edge remained at x = 601 for all three. Inspected overview, checks, prop-click, pin, linked-checks, sheet-checks, angle-split-checks and c2-578-30-stay. One faulty input surfaced during the draft checks. The Inspector accepted 4x# as 4 mm. Numeric entry has its own replay.
- linux-reopen-ready/focus.png and second.png show the lost R1 view. linux-dock-ready/focus.png and second.png show the restored view. linux-dock-angle2/last.png and second.png retain the back side at −25°. Third opens the schematic and explicit opens the requested board. linux-child/before.png and after.png retain U1 on pic_sockets. Root opens the explicitly requested root schematic.
- linux-dock-final/before.png, after.png, switched.png and switchback.png show the same linked cameras through three processes at 960 × 640. The saved profile retains both centers and scales, the last view changes from board to schematic, and Checks switches from DRC to ERC. All seven design, project and library hashes agree.
- linux-dock-stale/missing.png and offscreen.png show fallback after injecting a missing sheet, an invalid layer and zoom, and then a center far outside the drawing and an invalid split. The support card appeared over the drawing on the fifth launch.

## Visual assessment

The board and schematic, split, panel geometry and return to the same target meet grade A for the captures above. The header is B for the truncated project name and a moving sidebar button. The fifth-launch overlay is C because it obscures work. These need a follow-up. The automated runs do not establish physical multi-monitor or native macOS behavior.

## Same controls after a second click

In pc-strip-before/sidebar.png and split.png, two clicks at one point opened a different menu on the second click. Hiding the navigator had moved its switch. Splitting the drawing had added a view chooser beside the split control. The menu and navigator switch now start at the window edge. The split chooser is available before and after splitting. The switcher keeps its center when there is room. A shortened file name exposes its full name through the truncation help and accessible label.

All 95 Windows DX12 captures in pc-strip1 completed. The verifier checked 570 bounds, 285 target sizes, 364 positions across states and six returns to the same drawing by click and shortcut. I inspected board-l960.png, right-l960.png, split-menu-l960.png, lock-d960.png, same-side.png and same-split.png. The header now meets A at these sizes. A locked project can still abbreviate a long name.

The support invitation now occupies a row under Recent projects on Home. The schedule, links and both dismissal choices are unchanged. It no longer covers the third project or sits on a working canvas. I inspected pc-strip-before/support.png, pc-intro2/support-prompt-d960.png, later-960.png, never-1440.png and linux-dock-stale2/missing.png and offscreen.png. All four Windows dismissal replays removed the row. At 960 and 1440 the row stays inside the window. Grade A. No external link was opened.

## Preference writes

On the same two-launch Linux task, the profile watcher saw 40 replacements of kelvin.json with 15 unchanged writes in linux-save-profile. It saw 18 and zero after saving bounds and state together in linux-frame-atomic. The combined migration markers reduced that to 17 and zero in linux-fresh-async2. All three restored x 16, y −16, 960 × 640, neither maximized nor full screen. These are observed file replacements, not wall-clock speedups. The file lock, invalid file refusal and atomic replacement still apply.

Parallel first-run captures previously shared a temporary settings tree. pc-intro1/first-run-none-installed-d960.log recorded a missing file during fixture creation, with 35 of 36 rendered. Each process now uses its own managed scene folder. pc-intro2 rendered 46 of 46, including those 36 and the support and tour cases. All 11 source checks passed.
