# Kelvin design bar

This is the current standard for Kelvin's interface. The editor decisions of 14 December 2026 take precedence over earlier pictures, motion examples and phase schedules. Section 8 owns the measurements. The [implementation plan](plans/2026-12-14-editor-ux.md) covers migration and verification. Existing screens may still be awaiting that work.

The owner set the bar on 2026-11-18: Kelvin must feel like the most pleasant software that a hardware engineer uses. KiCad is the function list, not the model of interaction. Parity means that every KiCad capability is reachable and that the KiCad keymap works. It does not mean that Kelvin copies KiCad's dialogs, toolbars, or batch runs.

## Skills

Load `design-engineering` first for every interface task. Then load `product-design` for an interaction decision, `emil-design-eng` for motion, and `design-slop` (audit mode) before a merge. Use `gather` for references only: its component libraries are for React, and Kelvin uses Rune.

## Editor decisions

The user approved the bottom editing palette, right Checks panel and compact agent interaction. The generated references show hierarchy and placement. Take geometry, connectivity, measurements, state, permissions and shortcuts from the live design. Use the benchmarks below for equivalent tasks in other editors.

| When the user… | Keep in view | Open on demand |
| --- | --- | --- |
| [Edits a board](design-bar/2026-12-14/board.png) | Quiet document header, primary views, search, Checks, left navigator, one bottom palette, grid and zoom | Other editors, detailed coordinates, history, infrequent tools and display options |
| [Selects a symbol](design-bar/2026-12-14/schematic.png) | Sheet tree and editable selection below it. Select stays in the same slot across editors | Full symbol properties, alternate units and libraries |
| [Fixes an issue](design-bar/2026-12-14/checks.png) | Checks on the right, list and selected finding together, relevant measurement on the drawing | Rule details, exclusions, options, report and comparison |
| [Asks an agent](design-bar/2026-12-14/ask.png) | One line in the palette's place. Provider mark, input, explicit review mode and send control | Provider names, access level, settings and transcript. Show restricted access or a change in authority before it matters |
| [Reviews a change](design-bar/2026-12-14/review.png) | Old and proposed geometry, concise change, preview toggle, Reject and Accept | Full change list, rule effects and run log |
| [Compares two views](design-bar/2026-12-14/split.png) | One selected object, a clear active pane and independent cameras | Link or unlink selection, swap and close |

**Keep the work still.** Changing tools, layers, selection, labels or panels leaves the target at its window position while it remains visible. Reserve space when fitting. A panel toggle never initiates a fly-to. If a panel would cover the active target, reveal it with the smallest translation and keep the scale. Opening Checks and navigating to an issue are distinct actions.

**Give each control a job.** The title bar identifies the document and switches views. Editing belongs to the focused canvas. Group related tools behind a named command or More. Keep the name and shortcut available on hover and keyboard focus. A short, fixed label can distinguish unfamiliar tools before the click. Changing the active tool must never insert text, reorder buttons or change overflow membership at the same width.

**Let the object explain the result.** Put a snap mark on its anchor, spacing between the measured features, clearance at the closest edges, and a proposed move beside the original. Keep the pointer, landing pad and next segment clear. Use a single local cue per decision and expose the same information through accessible controls. Remove the cue when the interaction ends.

**Protect work and attention.** Opening a menu, collapsing a panel or switching panes preserves drafts, selection, scroll position and outstanding decisions in the correct document. Never hide an error, changed access, an automatic write mode, a stale result or an unsaved edit to make a screen quieter. Remove sample prompts and redundant status text from ordinary editing.

## 1. Response comes first

- The canvas answers the pointer in the next frame. Engine work never blocks the interface thread for more than one frame.
- Work that takes longer than 100 ms shows progress and has a cancel command.
- Frequency decides motion:

| How often the user does it | Motion |
| --- | --- |
| 100 times a day or more: tool change, hotkey action, palette open and close, selection, layer change, snap | None. The result appears in the next frame. |
| Repeated pointing, list navigation, tool feedback, inspector changes | Immediate state and focus. Optional brief hover wash |
| Occasional dialog, popover or toast | A brief interruptible fade if it clarifies origin or dismissal |
| First run | Keep the experience skippable. Respect reduced motion |

- An action that the keyboard starts has no animation.
- Anchor a popover to its trigger. Keep repeated controls at full size and use the pressed fill.
- The first tooltip has a delay. The next tooltips appear immediately while the pointer stays in the same group.
- A drag captures the pointer and follows it 1:1. Object placement stops on release. Only navigation may coast, and only once per gesture.
- Reduced motion keeps fades and removes travel.

## 2. Interaction decisions

- Every edit can be undone. Therefore a reversible action has no confirmation dialog. Only an action that history cannot undo gets one (for example, an overwrite of a file outside the project), and it names the object and the consequence.
- A control label names the action and its scope: "Delete 3 tracks", not "OK".
- A function is placed where the user's task needs it (inspector, canvas, palette), not where KiCad's menu or dialog has it. Placement is structure and is expensive to change later: decide it when the function is built, not in the polish phase.
- Inline comes before modal. Properties change in the inspector or in place on the canvas. A dialog is for a task with its own flow (plot, fab output, board setup). No dialog opens above another dialog.
- Design every state that the user can reach, not only the full one: no project, empty board, load in progress, load failed, very large board, missing library, missing font, missing 3D model, agent connected, agent lost, proposal pending, check in progress, and a filter with zero results (this is a different state from an empty list).
- An error names the file or object, the cause, and one command that recovers.
- Each flow completes with the keyboard alone, with visible focus. Each pointer gesture has a command equivalent.
- One name for each object in the interface, the CLI, the MCP tools, and the documents. Use KiCad's terms.
- The user's input is never lost. Text in a field survives when its panel closes. The command log restores the session after a crash.

## 3. Visual discipline

- Tokens only. No colour, radius, spacing, type size, or duration literal exists outside `crates/app/src/theme`.
- One accent. One radius system with concentric nested corners. Three elevations. A shadow only on a surface that floats. A hairline only where it organises content.
- These fail review: a gradient, glow, or glass effect as decoration; a purple or blue wash; an emoji as an icon; a pill without a fact in it; a row of icon cards; uppercase labels with letter-spacing; invented sample data in a panel; a layout that centres everything.
- Density is high and calm. Numbers use tabular figures. Coordinates, references, and net names use the mono face. Elements share edges.
- Text and hairlines sit on the pixel grid at scale factors 1.0, 1.5, and 2.0.
- One icon family with one stroke weight.
- Interface text uses sentence case and concrete verbs.

## 4. The canvas

- Direct zoom holds the point under the cursor. In Kelvin mode, the same scroll distance must produce the same scale whether it arrives in one event or many. Reversing the gesture returns to the starting scale away from limits. Keep pinch independent of wheel sensitivity. Preserve explicit navigation preferences. Stop coasting on new input. The target is 120 frames per second on the largest corpus board.
- A snap shows its target before the user commits.
- The cursor shows the state of the active tool.
- A preview is the real result: a route preview is the track that the router will place, with live clearance.
- In Review, show the proposed change before any write. Auto-apply stays explicit throughout the run. An applied change and a pending proposal have different actions.

## 5. The first pass and the owner's phase

The owner, 2026-11-19: "the starting point should still be the best the model can do by its own with the skills, like thinking of really deep UX and stuff like that, about the user, and most conviencnce and beauty to user. and then ill be using it hard, and giving you full direction to do the high bar."

"Polish later" does not permit a weak first pass. Each interface slice is the best that its agent can make on its own, on the first pass. The owner's later phase raises a high start to the top bar. It does not repair a mess.

For each slice that touches `crates/app` or a render scene, the agent does these steps in this order:

1. **Skills.** Load `design-engineering` first, then `product-design` for the interaction decision, and `emil-design-eng` for motion and detail.
2. **The user's task, before the code.** Write in a few lines in the progress file of the scope: who does this task, how often, and what the shortest path is. KiCad's dialog layout is the list of functions. It is not the model of the interface.
3. **The build.** Apply the editor decisions and sections 1 to 4. Design every reachable state (empty, loading, error, disabled, selected, edited, long text, many rows). Complete the flow with the keyboard. For spatial or motion changes, compare the same pointer path before and after and inspect intermediate frames.
4. **The look.** Write `--snap` PNG files for each affected state, open them and correct visible faults. Follow the [screen grades](screen-grades.md) and [verification commands](plans/2026-12-14-editor-ux.md#verification).
5. **The audit.** Run `design-slop` in audit mode on the snapshots before the report. The report lists the snapshot files and the faults that were corrected.

At the merge the orchestrator judges the snapshots of each interface slice against this file. It sends a slice back when the slice is a copy of KiCad's dialog with no thought about the user's task, or when it shows a hard fail of section 3.

Fix shared defects at their source and recheck each affected screen. Record missing evidence separately from a passing grade.

The editor work in the 14 December plan can proceed independently of the intro film. Before each release, audit the snapshot scenes with `design-slop` and complete the main flows with the keyboard alone.

## 6. References

Use the six editor references above. Judge a new screen by its task, hierarchy and behavior. A schematic viewer, export form and parts table each need different controls.

## 7. Intro film (late item)

Kelvin gets a cinematic intro for the first run after the editor is complete; the work is part of the owner's phase (section 5). The owner's direction: a blueprint look, futuristic, built around the Kelvin wordmark. The reference for the level is the onboarding film of the owner's project `slashy-local`. The film plays one time, the user can skip it, and its last frame becomes the first-run screen. Load `video` for this work.

### What the reference film does (study of 2026-11-18)

- **A scripted 3D film.** One Python script builds the whole Blender scene from nothing, and the physics is baked to a file, so any machine renders the same film again. No hand-made scene file is kept.
- **One continuous take of 7.8 seconds.** 2112 x 960 at 30 frames per second, no cuts. The story comes from timed changes of light, focus, and camera: a low camera with a small sway, a rack focus to the hero object, a crane up, and a dive into the last frame.
- **Real depth and material.** A 30 mm lens at f/2, volumetric haze, floating dust, motion blur, bloom, film grain, and a vignette. Flat shapes with faked blur were tried first and the owner rejected them as sloppy.
- **A subject from the product.** The film shows the product's own object (letters, for a mail client). The Kelvin equivalent is the board: copper, traces, and the blueprint sheet.
- **The hand-over.** The film fades to the colour of the first screen. Then the mark stamps in with an overshoot, the wordmark wipes in, a greeting is typed, and the mark flies to its place in the first screen. The first screens reuse the rendered material of the film.
- **Respect for the user.** Any key or click skips it with a short fade. It plays one time. The first screen appears alone if the film cannot start in 1.6 seconds or if reduced motion is on.
- **No sound.** The reference film is silent. If the Kelvin film gets sound, load `real-sound` and `earshot`.
- **The owner's method for quality.** A fresh critic compares each piece blind against the first-run flows of the best products (Arc and Raycast for the reference), and the work repeats until it wins.

## 8. Measurements and shared controls

Use the 9 December control sizes as the baseline. The editor dimensions in section 8.2 are starting values for the new layout. Test them with long names, real designs and narrow windows before fixing the defaults.

The [9 December template](design-bar/window-mock.tpl.html) and its three window pictures are historical. Follow the [current editor references](#editor-decisions). Sizes are in points. Use the tokens in `crates/app/src/theme`.

### 8.1 Colour (porcelain; the dark values are U5's)

| Role | Value | `Colors` field |
| --- | --- | --- |
| Ground | `#f7f6f3` | `ground` |
| Panel | `oklch(0.985 0.003 85)` | `panel` |
| Raised | `oklch(0.995 0.002 85)` | `raised` |
| Overlay | `#fff` | `overlay` |
| Well | `oklch(0.948 0.006 85)` | `well` |
| Ink | `oklch(0.215 0.006 85)` | `ink` |
| Muted | `oklch(0.52 0.008 85)` | `ink_muted` |
| Faint | muted at 0.55 | |
| Edge | ink at 0.11 | `edge` |
| Rule | ink at 0.075 | `rule` |
| Hover | ink at 0.04 | `hover` |
| Active | ink at 0.07 | `active` |
| Pressed | ink at 0.09 | `pressed` |
| Accent | `oklch(0.62 0.135 48)` | `accent` |
| Error | `oklch(0.55 0.19 25)` | `error` |
| Warning | `oklch(0.62 0.13 70)` | `warning` |
| Warning text | `oklch(0.45 0.1 70)` | |
| Layer data: top, bottom | `#cb5343`, `#427cdb` | layer palette |

### 8.2 Layout

1. Start with a 244 left navigator and 52 top bar. Board and Schematic show selection fields in the Properties tab beside Checks on the right (#204). While something else holds that column, they sit below navigation, with independent scrolling.
2. Start Checks at 320 on the right, resizable. Docks run the full height below the title bar with a 1 px hairline (`rule`) and no shadow. The window radius is 12.
3. Centre one editing palette near the bottom of the focused pane. Keep grid and zoom in the lower corners. Account for the palette in fit, pointer handling and overlay placement. Move secondary controls into menus before they collide. Preserve the user's panel choices through temporary width changes.
4. In a tall dialog, keep the title, cancellation and primary action reachable while the body scrolls. Reveal the focused field and its error together. In dense tables, preserve column identity, selection and the user's place through filtering and validation.

### 8.3 Rows and lists

1. A row is 28 high (`space::ROW_H`), radius 6 (`radius::ROW`), 8 inset left and right (`space::ROW_PAD`), 10 gap. The list container has 8 side padding.
2. A selected row is the `active` fill with the name at weight 500.
3. Hover uses one `hover` fill, radius 6, on the row under the pointer. Keyboard focus and selection are immediate and distinct.
4. A list group header is 26 high, 12 pt, muted, with a count in tabular figures.

### 8.4 Controls

| Control | Value |
| --- | --- |
| Icon button | 28 by 28 (`space::ICON_BUTTON`), radius 7 (`radius::BUTTON`) |
| Button | 26 high, radius 7, 12 pt at weight 500, inset 1 px edge, `raised` fill |
| Primary button | ink fill, near-white text, no inset; 32 high in a form |
| Segmented control | 28 high, 2 padding, radius 9. Buttons 24 high, radius 7, padding 0 12, weight 500. Selected fill uses `overlay`, 0.5 edge and a 1 px 2 px shadow |
| Small segmented control | 26 and 22 high, radius 6 |
| Search field | 28 high, radius 8, `hover` fill with a 1 px `rule` inset |
| Key cap | 18 high, minimum width 18, radius 4, 11 pt at weight 500 |
| Switch | 26 by 16, radius 8 |

### 8.5 Fields and inspector

1. Header: padding 14 16 10, a 28 by 28 icon tile (`active` fill, radius 7), name at weight 600, one 12/16 muted line.
2. Sections: padding 8 16 10 with a rule above; section title 12 pt at weight 500, muted.
3. Label and value rows: a grid of a 76 label column and the value, 8 gap, minimum height 28. The label is 12 pt muted.
4. A field is 24 high, radius 6, `hover` fill, no border, padding 0 8, trailing unit or chevron in 12 pt muted. Two fields in a row have a 6 gap.
5. A warning line is 12/16 in the warning text colour with a 7 pt diamond.
6. A list of pads in the inspector has 26 pt rows.

### 8.6 Docks and headers

1. The dock header is 40 high, padding 0 8 0 16, with a rule below.
2. Tabs are 18 apart. The selected one is ink at weight 600, the others muted.
3. Counts and filters are small buttons 24 high, radius 6, 12 pt.
4. One primary action per view, at the right end.

### 8.7 Type

1. Body 13/20 at weight 400 (`text::BODY`), secondary 12/16 (`text::LABEL`), key caps and badges 11 (`text::MICRO`).
2. A heading inside a panel is 13 at weight 600 (`text::BODY_STRONG`). A panel has three sizes: 13, 12, 11.
3. Inter with its alternate digits (`cv11`, `ss03`). IBM Plex Mono at 12 only for coordinates (`text::MONO`).
4. Every number that changes has tabular figures (`text::FIGURE`).
5. Kelvin's own words are in sentence case; KiCad's own names keep KiCad's capitals (the glossary).

### 8.8 Elevation and colour use

1. Docked panels, bars and dialog bodies have a hairline and no shadow.
2. A shadow only on what floats: the tool strip (`overlay` fill, 36 high, radius 10, 0.5 edge, 1 px 2 px and 6 px 16 px at 16 percent), menus, popovers, tooltips (ink fill, 26 high, radius 6, 12 pt). Dialogs float and take the dialog shadow.
3. Use colour for layers, nets, severity (error dot, warning diamond, ignored ring, 7 pt), direct geometry feedback and the active provider mark. Pair colour with shape or text. Keep other controls in ink and its washes.
4. One filled near-black action per view.

### 8.9 Motion (frequency decides)

1. A panel toggle resolves its layout once. Keep the camera steady under the editor rules. Never animate the camera to accommodate chrome.
2. Layer, tool, tab, focus and selection changes take effect on the next frame.
3. Hover may fade in place for up to 80 ms. Keep the highlight on the actual target.
4. Show press with the pressed fill. Keep the glyph and hit area fixed.
5. The first tooltip waits 450 ms and its neighbours show at once.
6. On explicit pointer navigation to a violation, one short ring (up to 260 ms) may identify it. Keep a static marker for keyboard and reduced motion.
7. Reduced motion keeps opacity changes and drops movement.

### 8.10 Historical token migration (9 December)

| Bar value | Before | Change | Closed by |
| --- | --- | --- | --- |
| Row radius 6 | `radius::ROW` 8 (= `PANEL - INSET`) | `ROW` = 6; `INSET` stays | U0f |
| Status rail 26 | `STATUS_H` 28 | `STATUS_H` 26 | U0f |
| Icon button 28, radius 7 | no token, radius 6 below 36 | `space::ICON_BUTTON` 28, `radius::BUTTON` 7 | U0f |
| Field radius 6, segmented 9 and 7 | one `CONTROL` radius 10 | `radius::FIELD` 6, `SEG` 9, `SEG_THUMB` 7; `CONTROL` stays for the cards that use it | the first user: U1a, U2b, U2h |
| Dock header 40 | `DIALOG_HEADER_H` 48 | `space::HEADER_H` 40 | W3A; dialogs move to it in U1a |
| Control heights 24, 26, 28, 32 | `space::CONTROL` 36 for rows and buttons | `space::FIELD_H` 24, `BUTTON_H` 26, `PRIMARY_H` 32; `CONTROL` stays for the tool strip height (36) | U1a |
| Inspector label column 76 | `NAME_WIDTH` 144 | `space::KV_LABEL_W` 76 | U1a |
| Dialog and inspector rows use the same parts | hand-built for each dialog | `shell/parts.rs` (field row, header bar) | U1a |
| Selected, hover and pressed tell apart | washes of 0.04, 0.07, 0.09 | the values stay (they are the approved ones); weight and structure make them read | U2b |
| Panel motion 240 ms drawer curve, 450 ms tooltip delay, one ring | springs `FAST`, `MODERATE`, `SLOW`; `TIP_ENTER` 0.08; `breathe` loop | new motion tokens | U2j |
| Dark theme | primary is the pale blue accent | a token pair | U5 |

### 8.11 The three shared parts

Dialogs, popovers and menus are built from these (U1a, U2h):

1. The **dock panel** (`chrome::panel`, built by W3A): `substrate` fill, no shadow, no radius, a 0.5 rule on the canvas side.
2. The **label and field rows** of the inspector. U1a moves them into `shell/parts.rs` as `field_row(label, control)` and `section(title, rows)`.
3. The **list row** with the shared hover, pressed and selected states (`chrome::glide` and `chrome::row_state`).

### 8.12 Judging

Compare the affected scenes against the nearest [editor reference](#editor-decisions) and [screen grades](screen-grades.md). Verify the same task at normal and narrow widths, in light and dark, by pointer and keyboard. Record any unchecked native interaction separately. A screenshot grade alone cannot establish input behavior.
