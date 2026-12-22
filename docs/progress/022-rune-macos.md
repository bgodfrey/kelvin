# 022-rune-macos: Rune never changes AppKit's, QuartzCore's or winit's classes (follow-up to #43)

Branch `022-rune-macos`, from `main` at b9b7ec3300. Evidence: `~/kelvin-build/022/rune-macos/`.

## The rule

Rune never changes the class of an object it did not create, and never adds, replaces or exchanges a method on a class it did not
create (AppKit, QuartzCore, winit's classes, any private class). It may define and register classes of its own (`ClassBuilder`,
`declare_class!`, a new name), make instances of them, and use public API. A class or selector newer than macOS 11.0 is used only
after a runtime check with a fallback. `cargo xtask rune-class-check` keeps the rule (see "The check"); it reads only
`vendor/rune` and `crates`, so it cannot see what a dependency does. One exception is kept: AccessKit's adapter (row 20).

## Inventory

Found by `grep` over `vendor/rune/src`, `crates` and `xtask` for `set_class`, `object_setClass`, `method_setImplementation`,
`method_exchangeImplementations`, `class_replaceMethod`, `class_addMethod`, `ClassBuilder`, `declare_class!`/`define_class!`,
`dlsym`, `dladdr`, leading-underscore selectors and `performSelector`, then a read of every hit. `crates/app` and `crates/ax` hold
none (`crates/app/src/shell/bell.rs` calls `NSBeep`, `crates/app/src/navlib/loader.rs` calls `dlsym` for the 3Dconnexion library).

| # | Place | What it did | Why | Risk | Outcome |
| --- | --- | --- | --- | --- | --- |
| 1 | `platform/macos/traffic_lights.rs` | Wrapped `-layout` of AppKit's `NSTitlebarContainerView` and `NSTitlebarView` (`class_addMethod` / `method_setImplementation`) | AppKit puts the buttons back at (9, 9) when it lays the titlebar out | Patch of two private AppKit classes; a macOS update can break it (the 0.2.1 abort of #43 came from the earlier subclass form) | Replaced: public notifications only. The window's resize, end of live resize, full screen in and out, key, resign key, screen, backing, deminiaturize and update, and `NSViewFrameDidChangeNotification` of the three buttons and the titlebar container reposition the buttons (`place_in` is idempotent: it sets a frame only if it differs) |
| 2 | `window/mac.rs` `scope_drag_regions` | `AnyObject::set_class` on winit's content view (`RuneDragRegions_WinitView`), overriding `mouseDownCanMoveWindow` | Only `.window_drag()` regions may move the window | isa swap of winit's view | Replaced: a subview of Rune's own class `RuneTitlebarGuard` over the titlebar band (`mouseDownCanMoveWindow` NO, `acceptsFirstMouse:` YES; every other event goes up the responder chain to winit's view). Sized to the band on each chrome sync, hidden in full screen |
| 3 | `platform/macos/drop.rs` `install` | `set_class` on winit's content view (`RuneDrops_WinitView`) with the five dragging-destination methods | winit takes file paths only; Rune takes file promises and image data | isa swap of winit's view | Replaced: the window's delegate becomes an object of Rune's own class (`RuneWindowDelegate`) that answers the dragging-destination messages and forwards every other message to winit's delegate (`forwardingTargetForSelector:`, `respondsToSelector:`); the window registers for the types (`registerForDraggedTypes:`); winit's delegate is put back when the window's guard drops |
| 4 | `frame/present_time.rs` `LayerHook` | `set_class` on the `CAMetalLayer` (`RunePresentTimed_*`) overriding `nextDrawable` | Present times for `--trace` and for a transparent window's shadow re-sampling | isa swap of a QuartzCore object that wgpu owns | Replaced: Rune's native Metal backend (the macOS default) acquires the drawable itself and now calls `Log::track`, which adds Metal's public presented handler. The wgpu Metal backend (opt-in) reports no present times, as the existing "this surface reports no present times" path says |
| 5 | `platform/macos/appearance.rs` | `method_setImplementation` on winit's `WinitWindowDelegate` `observeValueForKeyPath:` | winit force-casts the `effectiveAppearance` values to `NSAppearance`; AppKit reports `NSNull` while a frame view is rebuilt (ReplayKit) and the process aborts | Patch of winit's class | Replaced: winit's KVO registration is removed from the window (public) and an observer of Rune's own class (`RuneAppearanceObserver`) is added; real changes go to winit's delegate as the same message AppKit would have sent it. `AppearanceGuard` puts winit's registration back on drop (winit's delegate removes it when it goes) |
| 6 | `platform/macos/panel_bridge.rs` | `class_addMethod` of 15 forwards onto winit's window and view classes, with `dladdr` and `getsegmentdata` to tell Rune's callers apart | An overlay's non-activating `NSPanel` takes winit's content view, and winit's own window must still answer for it | Patch of winit's classes, and a caller check by code address | Removed with its only use: `Panel::adopt` returns `None` on macOS (overlays and non-activating panels are unavailable; Kelvin uses neither). `OverlaySupport` reports unsupported through the existing failure path |
| 7 | `platform/reopen.rs` | `class_addMethod` of `applicationShouldHandleReopen:hasVisibleWindows:` onto winit's app delegate | Dock click or `open` on a running app | Patch of winit's class | Replaced: a handler object of Rune's own class takes the reopen Apple event (`rapp`) (`platform/macos/apple_event.rs`) |
| 8 | `quit/mac.rs` | `class_addMethod` of `applicationShouldTerminate:` onto winit's app delegate | `App::guard_close` (ask before quitting with unsaved work) | Patch of winit's class | Replaced: the quit Apple event (`quit`: Dock Quit, logout, restart, shutdown, scripts) goes to a handler object of Rune's own class; the Quit item of the app menu gets a target of Rune's own class (`RuneQuitTarget`, action stays `terminate:`). A held window cancels (the Apple event answers "user canceled", which also refuses a logout) |
| 9 | `open_url/incoming.rs` | `class_addMethod` of `application:openURLs:` onto winit's app delegate | Double-clicked documents and Dock drops | Patch of winit's class | Replaced: a handler object of Rune's own class takes the open-documents Apple event (`odoc`); a window that listens installs it again, since AppKit's launch replaces handlers installed before it |
| 10 | `native_menu/macos.rs` | `class_addMethod` of `applicationDockMenu:` onto winit's app delegate | The jump list and `Location::Dock` | Patch of winit's class | Removed. AppKit reads the Dock menu from the app delegate only, so no public mechanism exists. `set_jump_menu` does nothing on macOS, and a menu with `Location::Dock` is refused with `MenuError::Backend`. Kelvin uses neither (stated in the deviation notes of `vendor/rune/KELVIN-CHANGES.md`) |
| 11 | `native_menu/standard_macos.rs` | `class_addMethod` of eight actions (`undo:` `redo:` `cut:` `copy:` `paste:` `selectAll:` `performMiniaturize:` `performClose:`) onto `WinitView` | Standard Edit and Window items must be enabled while a Rune window is key, or AppKit swallows the key equivalents | Patch of winit's class | Replaced: the standard items have a target of Rune's own class (`RuneStandardTarget`). It acts on the key window's Rune view, and otherwise sends the action down the responder chain as an item without a target would |
| 12 | `platform/macos/cursor.rs` | `performSelector:` of the private `_zoomInCursor` / `_zoomOutCursor` (guarded by `respondsToSelector:`) | The public selectors are macOS 15 and later | Private API | Replaced: public `zoomInCursor` / `zoomOutCursor` when NSCursor answers them, else the system's `zoomin` / `zoomout` cursor image from the cursor resource folder (as `move` and `cell` are), else the arrow |
| 13 | `platform/macos/cursor.rs`, `Cargo.toml` `macos-background-cursor` | `dlsym` of `_CGSDefaultConnection` and `CGSSetConnectionProperty` (WindowServer private API), feature off by default and off in Kelvin | Overlay cursors while the app is in the background | Private API | Removed (feature, code and the two doc mentions) |
| 14 | `system_material/macos.rs` | `NSGlassEffectView` (macOS 26) | Liquid Glass | none | Checked already: `AnyClass::get(NSGlassEffectView).is_none()` falls back to `NSVisualEffectView`; `setStyle:` is sent only to a glass view. Kept. Its host view is Rune's own class (`RuneMaterialHost`) |
| 15 | `platform/macos/surface.rs` `PresumeShown` | `setDelegate:` of a Rune-made stand-in (own class `RuneShownWindow`) on the `CAMetalLayer`, restored on drop | A window's first frame must read as on screen | none for the rule (public `CALayer.delegate`; no class or method change) | Kept |
| 16 | `native_menu/default_macos.rs`, `platform/macos.rs`, `system_material`, `popup_menu`, `drag_out` | `declare_class!` / `ClassBuilder` classes of Rune's own (`RuneOverlayPanel`, `RuneNativeMenuTarget`, `RuneMaterialHost`, popup and drag-out classes) | Rune's own views, targets and handlers | none: new names, Rune's instances | Kept |
| 17 | `platform/macos/cursor.rs` `image_cursor` | Reads `cursor.pdf` from HIServices' cursor resource folder by path (`move`, `cell`, now also `zoomin`, `zoomout`) | WebKit's cursors as winit loads them | Undocumented file path; no class or method change; a missing file gives `None` and the public cursor | Kept (fails safe) |
| 18 | `tooling/interaction/stack.rs` | `dladdr` over loaded images to name a stack frame | Debug stack dumps | Read-only | Kept (not a class change) |
| 19 | `crates/app/src/navlib/loader.rs` | `dlsym` into the 3Dconnexion library when present | Space mouse | Not a class change | Kept |
| 20 | `a11y/macos.rs` | `accesskit_macos::SubclassingAdapter::new` on winit's content view: AccessKit makes the subclass `AccessKitSubclassOfWinitView` and `object_setClass`es the view (the call is in the dependency, so no source grep of `vendor/rune` and `crates` sees it) | The window's children, focus and hit tests for VoiceOver | isa swap of winit's view | **Kept, the one exception** (same code as `main`). It swaps winit's own view class, not a private AppKit class; it is AccessKit's supported adapter for winit; the alternative (AccessKit on a subview of Rune's own) was built and broke VoiceOver focus, and no public setter restores it (see "Focus") |

Dependencies of Rune (winit, raw-window-metal, wgpu-hal) change or subclass AppKit classes in their own source; they are outside
`vendor/rune` and `crates` and outside this rule's check. winit is the pinned Rune revision; a change there is a source patch, not
a runtime one, and none is made here.

## The check

`cargo xtask rune-class-check` (module `xtask/src/rune_classes.rs`, allow list `xtask/checks/rune-classes.txt`, which starts empty and
may only shrink): scans every `.rs` file of `vendor/rune` and `crates` outside comment lines for `set_class`, `object_setClass`,
`method_setImplementation`, `method_exchangeImplementations`, `class_replaceMethod` and `class_addMethod`. `ClassBuilder::add_method` and
`declare_class!` only ever add to the class they are building, which Rune made, so they are not scanned. Run it with the other
merge-gate checks.

## Done

Inventory: 20 rows, above. Rows 1 to 13 replaced or removed, 14 to 19 kept (checked, or Rune's own classes, or no class change), row 20 kept as the one exception. A probe found row 20: it printed the content view's class (`RuneDragRegions_RuneDrops_AccessKitSubclassOfWinitView`), which no source grep can show.

### Focus (row 20)

Run on a Rune-only harness, not on Kelvin: a window with one autofocused `text_input`, built against `main`'s `vendor/rune` and the branch's (`focus/main.rs`), queried from inside the process (`focus/focus2.m`). Kelvin itself was not asked: a full `kelvin-app` build did not fit above the mini's 3 GB floor. The app was active and its window key in every run.

| Build | First responder | `window` and `NSApp` `accessibilityFocusedUIElement` | Log |
| --- | --- | --- | --- |
| `main` | subclass of winit's view | `AXTextField` "hello" | `focus/main.log` |
| AccessKit on a Rune subview (2764578240 before the rebase) | `WinitView` | the window (`AXWindow`); only the host view answered `AXTextField` | `focus/branch-host-view.log` |
| Row 20 reverted (this head) | `AccessKitSubclassOfWinitView` | `AXTextField` "hello" | `focus/branch-final.log` |

So the subview lost the focused control for VoiceOver. Public routes tried from the running process: `setAccessibilityFocusedUIElement:` exists on neither window, view nor app; `setAccessibilityApplicationFocusedUIElement:` and `accessibilitySetOverrideValue:forAttribute:` exist on all three and changed neither answer (`focus/branch-setters.log`). Making the host first responder was ruled out: winit's view keeps key and IME input.

The `AX window focused` difference recorded earlier (nil in `main`, `WinitWindow` in the fix) was this.

### The check

`cargo xtask rune-class-check` on the PC (seat-router): 0 problems (`pc-class-check-2.log`). Planted line `unsafe { object_setClass(view, class) };` in a new `vendor/rune/src/planted_class_swap.rs`: 1 problem, exit 1 (`pc-class-check-planted.log`); the file was removed after the run. The two unit tests of `xtask/src/rune_classes.rs` pass, and each failed when I broke what it names (counting comment lines; letting a file exceed its listed count by one), then passed again after the restore (`pc-xtask-tests.log`). The allow list `xtask/checks/rune-classes.txt` is empty. The check is named in rule 42 of `docs/briefs/lanes.md`.

### Mac mini run (macOS 27.0.1, own HOME, hand-made app bundle, probe dylib inside the app; no pointer use, nothing on the MacBook's screen)

Main's build against this branch's build, same probe. Logs and shots in `~/kelvin-build/022/rune-macos/` (`logs/probe-main.log`, `logs/probe-fix.log`, `logs/probe.m`, `shots/`, `shots (1)/`, `tabshots/`).

| State | Result |
| --- | --- |
| View tree after launch (2764578240, host view) | `WinitView (plain class) > RuneAccessibilityHost + RuneTitlebarGuard`. At the final head the content view is `AccessKitSubclassOfWinitView` (row 20) and no Rune subclass is on it. Main showed `RuneDragRegions_RuneDrops_AccessKitSubclassOfWinitView`. |
| Traffic lights at launch, settled, after two Tabs, resize bigger, resize smaller | Close, minimise, zoom at the same centres as main: (27, 26), (50, 26), (73, 26). My first build put minimise and zoom 12 points apart: `place_in` measured the pitch while AppKit's layout had moved the buttons. Fixed by measuring the pitch once per window (`PITCHES`), and the second build matches main. |
| Traffic lights, zoom, unzoom, full screen in and out, dark, light, system, minimise, restore, after drop | Fix build only (main's last probe run was cut after resize-smaller): back at (27, 50, 73 / 26) after every state except full screen, where AppKit's own spot (16, 39, 62 / 1032) stays, as in the placement code (`place_in` returns in full screen). |
| Picture, resize smaller (1000x700) | Main and fix build pixel-identical: 0 pixels differ by more than 8 (`shots (1)/main-resize-smaller.png`, `fix-resize-smaller.png`; judged by eye too). Resize bigger: the two runs had different window sizes (1600x800 against 1160x600), so no pixel comparison. |
| Dark and light switch, minimise and restore, project opened by the file-open event | The window's appearance went to `NSAppearanceNameDarkAqua` and back (log). `shots/fix-dark.png`, `shots/fix-open-ae.png`, `fix-relaunch.png` judged: the window renders with the lights in place and Kelvin's content unchanged; the title becomes the project's name after the open. The process stayed up through every state and the Apple events, and exited on the `quit` event. |
| Drag by a drag region | `performWindowDragWithEvent` called once for a click right of the lights (130, 19), not for the top band or the body, as in main (`>>> performWindowDragWithEvent`, `window drags started=1`). The hit test lands on `RuneTitlebarGuard` over the band and on `WinitView` in the body. |
| Drop | `draggingEntered:` answers 1 and `performDragOperation:` answers 1 on the window with `RuneWindowDelegate` as its delegate, which forwards everything else to winit's delegate; the window registers 11 dragged types, the content view none. The probe drops a project file; the title changes to its name (`b`) in the later run. |
| Reopen, quit | Apple events `rapp` and `quit` reach `RuneReopenHandler` and `RuneQuitHandler`; `odoc` reaches `RuneOpenDocumentsHandler` and the project opens. |
| Present time (`--trace`, transparent shadow) | Frames present in the screenshots I opened (launch, resize, dark, open); the wgpu Metal backend reports no present times by design (row 4). Not measured: the `--trace` numbers. |
| Accessibility | The window has 4 children (the AccessKit group plus the three buttons) in both builds; the tree has 5 nodes at launch and 29 once settled in both; hit tests return AccessKit nodes in both. |

Two Tabs show no focus ring in my build (`tabshots/03-tab2.png`) and no AX-focused node in either build's log; recorded as the same in both builds.

These Kelvin runs were made on 2764578240, with the host view. The head differs from it in `a11y/macos.rs` (now `main`'s file) and in words of the check message and docs; Kelvin was not rebuilt after that.

### Quit with unsaved work (row 8)

Rune-only harness on the mini (not Kelvin), built against `main`'s and the branch's `vendor/rune`: `standard_menus().guard_close(..)`, a guard that holds and logs each ask, `AppHandle::set_menu` twice at run time (as `crates/app/src/shell/native_menu.rs` does) and a second window through `open_window`. Driven from inside the process (`quit/quit.m`, `quit/main.rs`, logs beside them). Cmd+Q is a built `NSEvent` given to `mainMenu.performKeyEquivalent:`; the item is `performActionForItemAtIndex:`; the Apple event is sent to the current process and waits for its reply.

| Case | `main` | Branch |
| --- | --- | --- |
| 1 Cmd+Q, held | asked once, stays up | asked once, stays up |
| 2 Quit item, held | asked once, stays up | asked once, stays up |
| 3 `quit` Apple event, held | asked once, stays up, reply `errn=-128` | asked once, stays up, reply `errn=-128` |
| 4 Cases 1 to 3 after `set_menu`, after a second `set_menu`, after a second window | same; with two held windows each is asked once | same |
| 4 Quit items in the menu bar at each of those points | one, target nil (the delegate answers) | one, target `RuneQuitTarget` |
| 5 Guard released, Cmd+Q | exits; `on_quit` once in each of the 2 windows | exits; `on_quit` once in each of the 2 windows |

15 asks in each build. Other routes in `crates/app` (read, not run): Kelvin makes no `terminate:` call and no Quit item of its own. The bar's Close row (`common.Control.quit`, `quit_editor`) closes the editor to the project manager and asks about unsaved work itself; it never ends the app. `AppHandle::quit` is called only from `shell/leaving.rs`, after `ask_before_quit`; the update restart and the project manager both go through that same ask.

Not run: a real logout or restart, the Dock's Quit clicked by a person (it sends the same Apple event), and Cmd+Q typed on a keyboard.

### What stays untested

- VoiceOver itself: the focus result is from AppKit's query in the harness, not from a VoiceOver session on Kelvin.
- Rune's unit tests of the touched modules on the mini (`cargo test -p rune --lib -- window::mac platform:: native_menu:: quit:: open_url:: frame::present_time gpu::metal a11y::`): not run. The build was stopped three times by the lane's own disk guard (a fourth run died with the session) (free space 2.6 to 2.9 GB against the 3 GB floor; the mini's disk is shared with `target-022-attach-sim` and other lanes, which are not mine to delete); I did not lower the floor. The test cfg of `vendor/rune` also does not compile on this tree, in files that this branch does not touch: `gpu/metal/shader_tests.rs` reads `rune-fx`/`rune-light` shaders that are not vendored, and `overlay/lost_release_tests.rs:319` lacks `hold` and `hold_input` in `AppSpec`. I worked around both on the mini only (not in the worktree) to get past compile; the disk then stopped the build before any test ran, so no Rune test has run on the mini.
- Real macOS 26.1 (the reporter's version): no such machine. Only macOS 27.0.1 ran.
- Full screen, dark, minimise and the drop on main's build: its last probe run was cut after resize-smaller (an earlier full run's log was overwritten), so those states have no side-by-side with main.
- Overlay panels and non-activating panels (row 6) and the Dock menu (row 10) are gone on macOS by decision; Kelvin uses neither.
- `--trace` present-time numbers.

### Commits

`0799980cf2` (the first pass, written without a build) and the follow-up of this run (traffic-light pitch, class check, docs), then the row 20 revert. Windows (run again on the final head after the rebase onto e2c382eb5b, `pc-final.log`, exit 0): `PC_SEAT=seat-router pc-sh 022-rune-macos 'cargo check --workspace --all-targets'` finished with exit 0 (`pc-cargo-check.log`; the four xtask warnings are in `route_bench.rs` and `document_script.rs`, not in this branch's files).
