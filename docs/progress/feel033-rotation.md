# Inspect at an angle

This is part of [the approved 0.3.3 editor work](feel033.md). Implementation and evidence are in progress on ux/editor-feel-033. Start at b670284999. Local screenshots, native accessibility trees, projected measurements and saved test designs live in output/feel-033/implementation under the original checkout. Every scene used a private copy with the network disabled.

## What the user can do

Open the zoom menu, choose Rotate View and enter a clockwise angle. Enter and the return button accept. Escape restores the prior camera. Empty or invalid entries keep the field open. Click the angle to edit it again, or Reset to return to zero. Align View to Edge accepts a straight line or track under the pointer or in the selection. The component rotation command still turns the component.

The board camera converts between the board and the screen for drawing, hits, grid lines, the ruler, marking an area, zooming and panning. A grid nudge chooses the closest board axis to the requested screen direction. The autorouter area follows the board axes. A box selection stays rectangular on the screen and tests actual geometry against the projected area.

## Observed on Windows

- The first run failed to create the image shader. WGSL reserves the name `from`. After renaming it, all four affected shaders validated, covering 26 entry points. See shader-red.log and shader-ok.log. The Windows runs use the Intel UHD 770 D3D12 renderer.
- In pc-angle-box0 an empty crossing rectangle took in a diagonal track and the outline. A box fully around the diagonal could also miss it after rotation. In pc-angle4b all 20 contained, crossing and point checks selected only the intended VCC segment or nothing. The selection uses the engine's area tests with the current layer and visibility filters.
- In pc-angle3, repeated resets rotated around the Reset button and moved the board out of the viewport. The 13 pc-angle4b reset comparisons restored the same drawing area at the pixel level, excluding the strip containing the pointer and controls. These include eight consecutive turns and resets, a front and back flip, another angle entry, Escape, typing zero and an off-centre pointer. Clicking the held position picked the same GND via.
- The pc-angle4b run rendered 201 of 201 inputs. All 11 source checks passed. The 173 tracked inspection trials preserved existing project files. 158 also created local history files, described in [View only](feel033-view-only.md). There were no intersections in 819 comparisons of the editing bar with corner controls. At 90°, Right moved C1 from (110.49, 78.867) to (110.49, 78.367) mm. Both affected segments followed. Undo left zero changed positions and zero changed segments.
- pc-angle-matrix0 showed 12.5 mm between holes 12.7 mm apart and horizontal tick marks at 90°. In pc-angle4b all 26 ruler readings, 78 tick positions and 23 via selections matched the fixture at 1×, 1.5× and 2×. The ruler recognizes pad and via centres separately from general placement. It respects Never and Shift. The first movement no longer replaces the point of the original press.
- That run still showed Lock after five measurements in View only. A middle drag also coasted past the via after release. In pc-angle4c flipping during an Undo inspection then returning to R1 left the board off screen. The candidate in pc-angle5 uses a copyable measurement in View only, keeps a deliberate flick distinct from an ordinary drag, and saves the side and angle when visiting a change. The follow-up checks are in verify_matrix.py and verify_sight.py.

## Linux rendering

I changed reuse of rotated frames by one pixel in the disposable source. The existing panning check caught 1,990 wrong pixels at 25°. After restoring the source, five Vulkan tests passed, zero failed and 41 were filtered out. The checks compare reused pixels with whole draws after panning, split zooming, moving an item, editing in place and culling a large layer. The panning test covers two unrotated cases, 25° and a mirrored −90°, with seven movements each. See linux-pan-negative.log and linux-angle-gpu.log. This software renderer does not measure display latency.

The last 0.3 by 0.2 pixel step exposed 1,873 differing pixels in the existing split zoom and pan test (linux-sub-negative.log). The next archive preserved a source time older than the test binary. Cargo spent 0.18 s without compiling and repeated the failure (linux-sub-frame.log). After refreshing the affected files and observing kelvin-render recompile, all three affected tests passed, zero failed and 43 were filtered out (linux-sub-frame-refresh.log). The local transfer script now compares contents and dates only changed files at transfer time.

## Screenshots inspected

I inspected pc-angle3/{control,wide-reset,rotate-multi}, pc-angle-matrix0/{ruler-25-s1,ruler-90-s1,ruler--33.3-s1,ruler-25-back-s1,scale-small,zoom-via,pan-via}, pc-angle4b/{view-small,wide-invalid,wide-apply,reset-x8,align-pointer,align-selected,align-up,fit-color,angle-save}, pc-angle4c/{compact,compact-flip,active-flip,pad-ready,pad-click,peek-here,peek-show,peek-turn,peek-back,peek-mirror,start-locked} and pc-angle5/{finished-0,finished-25,finished-25-back,copy-distance,copy-distance-back,pos-legend,vert-legend,back-legend,pad-short,peek-here,peek-back,peek-turn-back,peek-mirror}. Each name ends in .png.

## Return to the same spot

- pc-angle4c/peek-mirror.png showed the properties for R1 beside an empty board. After Undo, Show C1, Flip Board and Back, the editor now restores the saved side, angle, magnification, center and selection. Follow and agent review use the same camera bookmark.
- In pc-angle5, 129 of 129 runs rendered and all 129 design file comparisons passed. At 1×, 1.5× and 2×, clicking a via after a middle-button drag found that via in all 15 trials. There were 19 matching P1 pad hits, 22 live distance checks, eight diagonal ruler checks and 63 projected tick checks. All 95 protected captures excluded the edit controls. Typing a distance remains available on an editable, eligible pair.
- In pc-angle7, a 120 by 6 point drag lasting either 0.45 or 1.3 seconds left the first via at 802, 459, the release target. A fast 0.1 second flick continued by 38 points. In pc-angle4c, the ordinary 0.45 second drag coasted 22 points past release. The earlier 1.3 second screenshot in pc-angle5 was taken mid-drag. The end-slow capture runs past release.
- The pc-angle5 confirmation overlapped Reset. In pc-angle7 all nine copy notices left room for the reading and angle, including widths from 800 to 1,600 points. Reset worked with the notice visible at all five widths. On short spans the number now sits outside the dimension line.
- In pc-angle6 the same SH pad label changed after a double flip at close zoom, with 729 pixels differing by more than one channel step. Keeping the original paint scale for a side switch fixed the difference. One more case, Show C1, Flip, Flip, Back, had 84,082 differing pixels in pc-angle7. A fractional pan could leave the last frame rounded to a whole pixel when the renderer could reuse no pixels.
- The existing Linux app test moved P1, undid the move, cancelled a copy and expected unsaved edits. Undo now returns to the last save. The test checks both cancellation there and cancellation after redoing the move. The first Linux run also lacked the stock Package_SO footprint table. With the local stock tree, all 11 selected app tests passed. Two release tests remained ignored, covering dialog traversal and a physical printer. See linux-angle-nav.log and linux-angle-clean.log.

I inspected pc-angle6/{small-800-copy,small-960-copy,copy-distance,close-0,close-90,close-45,close--45,close--90,pad-short,peek-mirror,cmp-mirror-explicit} and pc-angle7/{actual-board,actual-pic,actual-pic-fit,inspect-pad-25,inspect-pad-copy,finished-25,pad-short,close-0,close-90,close-45,tiny-0,tiny-25,tiny-90}. The files use the .png suffix. The side-switch return went from D to A. The copy action went from C to A. Short spans went from C to B because nearby silkscreen can still cross a dimension extension. See output/feel-033/inspect.html for a comparison.

After requiring the final frame at the precise center, pc-angle8 rendered 46 of 46 cases. All 12 exact image comparisons passed, including the two flips and a 1.5× dark board. The comparison uses the 810 by 570 point drawing area between the fixed controls. All 15 via clicks, 178 toolbar comparisons, 46 file comparisons and 11 source checks passed. I looked at pc-angle8/{cmp-mirror-explicit,peek-here,cmp-theme-flip,actual-board-double,copy-distance-back,small-960-reset}.png.

## Still to check

Recheck split panes, project reopen, rotated routing and output equivalence. No physical 3Dconnexion device or macOS runtime has been exercised.
