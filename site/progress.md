# Kelvin site: progress

Kelvin runs at [trykelvin.app](https://trykelvin.app/). Cloudflare Pages project `trykelvin` uses direct uploads. A push to `main` that changes `site/`, `docs/` or the Site workflow runs the checks, then publishes the build. A failed check publishes nothing. The workflow uses the repository secret `CLOUDFLARE_API_TOKEN`. To publish by hand, run `pnpm build` in `site`, then `pnpm dlx wrangler@4 pages deploy dist --project-name trykelvin --branch main` from the same directory so Wrangler includes `functions/`.

## Run

- `pnpm install`, `pnpm dev` (or `pnpm build` and `pnpm preview`). `?nointro` skips the intro.
- `pnpm bake` rebuilds the slab data in `public/slabs/` from `bake/scenes.py` (needs python3 with numpy, scipy, Pillow). `python3 bake/scenes.py NAME ...` bakes single slabs. The current home page uses the intro, intro-m, everything and download slabs. The interactive benchmark charts read their data directly.
- `dev-slab.html?name=NAME&t=30&hold=1:0.4&done=1:9&pulse=1:1.5` shows one slab without the page (dev server only).

## Search and documentation, 24 December 2026

Cloudflare sends the default Pages hostname and www to trykelvin.app. Keep the preview hosts available. The short paths `/agents`, `/docs`, `/download` and `/faq` lead to the MCP guide, manual, installers and questions. The redirects keep query strings. Files under `/docs/` still serve the diagrams.

The 0.2.3 MCP bundle returned four tools by default. In full mode the 22 responses to `tools/list` contained 691 distinct commands. The README and MCP guide describe how to follow `nextCursor` so the instructions work when a release changes the count.

The five guides now include [pricing and licensing](https://trykelvin.app/pricing/). The search titles and descriptions for all ten manual chapters live in `scripts/manual.mjs`. The site builds its sitemap from the route list in `docs-chrome.ts`. The last change to each page supplies its date. `benchmarks.ts` uses the same measured data as the homepage to publish two HTML tables and [the CSV](https://trykelvin.app/speed/benchmarks.csv). Check the source measurements with `node scripts/measured.mjs --check`. Run `pnpm indexnow` after confirming the production sitemap.

The [CI example](https://trykelvin.app/ci/#libraries) pins Kelvin 0.2.3. On fresh Linux settings, the PIC programmer demo produced 41 DRC and 44 ERC warnings. The example installs the stock library tables in an isolated configuration directory. With that change the commands copied from the built page passed both checks and produced the 12-file Gerber archive. Five fabrication warnings remain on the demo. The published GitHub Actions timings still describe the 0.2.0 run.

## Homepage and guides, 24 December 2026

The local revision runs through the copper intro, animated PCB layout, speed and memory, agent tasks, six views of a board, command palette, file compatibility, open source, FAQ and downloads. The manual and the four guides share search and navigation.

- `src/main.ts` assembles the sections. Most layout and motion live in `src/styles/home.css`, `stage.css`, `performance.css`, `views.css` and `copper.css`. The six views use a sticky stage with scroll progress from `src/ui/pin.ts`. With reduced motion, tabs switch views without pinning or a wipe.
- `src/board/programmer.svg` uses the traces, pads, zones and footprints of Jean-Pierre Charras’s KiCad PIC programmer demo. The opening motion follows DATA-RB7. Open `/bake/board.html` in the dev server to regenerate the three matching board images for the gallery. Save the WebP files in `public/board/`.
- The intro runs the WebGL2 shader in a worker when the browser can transfer frames from an offscreen canvas. The page requests one frame at a time and stops the worker on skip or completion. The main thread uses the same animation if the worker cannot start. The final frame supplies the copper for the logo handoff. The two lower canvases share a renderer, start on approach and stop requesting frames when the surface settles. Without WebGL, the file diagram uses the copper mask. Names, extensions and links are ordinary HTML.
- `src/content/every.json` holds all 140 rows of `docs/speed/scoreboard.json`. Two lack a complete comparison. The homepage and `/speed/` share formatting and measurements from `src/ui/jobs.ts`. Both views sort by descending gain. They calculate peak memory savings from the original byte counts. Use `node scripts/measured.mjs --check` to check the data.
- `src/docs/guide.ts` and `src/docs/figures.ts` enhance the manual and guides. `docs-chrome.ts` supplies the page list, search index and shared navigation.
- The hero keeps “PCB design, reimagined.” The tagline in `src/content/copy.json` reads “Route by hand or by prompt. Check the whole board in seconds.”
- `src/ui/everything.ts` displays 14 import sources and a separate row for the five native KiCad extensions. The desktop and phone versions of the copper traces share one texture set. Each view has seven pins per side. If the list changes, update `everything()` in `bake/scenes.py` and the row count in `src/styles/copper.css` together. Run `python3 bake/scenes.py everything` to rebuild the artwork. The import table comes from `docs/manual/from-kicad-and-altium.md`.
- Chrome and WebKit checks covered the homepage and import guide at widths from 320 to 1440 pixels, including rotation, reduced motion and the WebGL fallback. The notes below describe earlier versions.

## Seen in headless Chrome (1440x900 and 390x844) on 2026-12-07

All sixteen blocks at both sizes; `pnpm build` passes; no console errors in the captures. dist is 4.0 MB, of which the 17 slabs are 2.3 MB.

## Not done

- No deploy, no commit, no domain.
- Not tested in Safari or Firefox, or on a real phone. The reduced-motion path is written but not checked. Frame rate is not measured.
- On phones the hero, speed, views, palette, files and everything sections show no copper band.
- The boards are stylised layouts, not real Kelvin boards.
- The features section maps each feature to a capture in `copy.json` (`everything.features[].shot`); a missing file falls back to the board capture.
- Captures to judge before publishing (`public/shots/index.json` says what each shows): `pcm` shows the app's placeholder sample packages, `git` is a throwaway repository with a demo author, `welcome` lists KiCad demo boards as recent projects, `checks` shows 237 errors and 68 warnings on the demo board, `3d` is the pic_programmer board while the other views are RoyalBlue54L. Unused so far: `board-dark`, `schematic-dark`, `welcome`, `calc`, `palette`.
- Capture recipe: on the PC, `C:\kelvin-build\perf-bin\kelvin-app.exe --scene NAME --size 1600x1000 --scale 1 --at SECONDS --snap out.png [--script FILE.json] project.kicad_pro`; scenes used: board, palette, 3d, welcome, pcm, appearance-dark, appearance-dark-sheet, checks-drc, route-shove, simulator-ac, manager-calculator, vcs-ready.
- The intro ends with a fade and zoom, not the wordmark travelling into the nav.

## Polish pass (started 2026-12-07, the owner: "ok please work towards fixing all of that")

The audit and the owner's points: the 140-well grid "looks like slop"; the stat row in `open` goes; the name answer in the FAQ gets the Lord Kelvin story. Full list of findings is in the session; the work items:

1. Shared system (done): `stage.ts` exports `X0 = 120` (one left edge) and `T` (the only `fs` values: display 96, title 60, lead 22, body 18, small 15, micro 13.5, figure 40); `section(id, slab, height)` takes any height and the slab is baked at the same height; 12 px floor on placed text; `--ease` is the strong ease-out; `.btn:active` scales to 0.97; hovers gated by `(hover: hover) and (pointer: fine)`; monospace only for commands, file names and figures.
2. Copy (Neon, writes `src/content/copy-patch.json`, I merge): name answer, repeated facts cut (10.0.8, 7x, 138, 650, licence, 47913), new `every` chart copy, `agents.scene`, beta warning, `open` without facts.
3. Sonnet agent owns hero, views, everything, open, faq, download, nav, thermo, index.html: proof strip cut, left-aligned heads, sliding tab underline, crossfades, gliding feature highlight, direct download links, copyable commands, FAQ animation, skip link, og tags, ScrollTrigger for the thermometer.
4. Mine: `every` as a chart (one row per board, pads on a log axis from 1x, hover shows the job), speed (labels ride the pour, multipliers land at the bar end), memory, palette, agents as one staged scene, loop (no numbers, readable inactive steps), cli, files, importers; section heights to content; intro wordmark travels into the nav logo.
5. After those: phone versions with copper (hero, speed, views, palette, features), then a full look pass at 1440, 768 and 390, reduced motion, build.
Tools: `scratchpad/audit/shots.mjs W H outdir` (puppeteer-core, system Chrome headless) captures every section; `measure.mjs W H` lists font sizes, heading edges, small targets.

### State of the polish pass (2026-12-07 20:32)

Done, each seen in headless Chrome at 1440x900 and 390x844:
- Every `h2` is 54 px at 1440 and starts at x 108 (`X0`), except the hero and the download close, which stay centred on purpose. No placed text is under 12 px. `measure.mjs` reports no long lines.
- `every`: chart of 140 pads on a log axis, one row per board, three marks (closest, median, fastest), two dry pads for the jobs KiCad did not finish, tooltip on hover, focus and tap. On touch a tap picks the nearest pad, because a pad is 9 px wide at 390.
- speed: multipliers sit at the bar ends; on phones the Kelvin bar is copper and the KiCad bar is a grey groove (CSS, no canvas).
- memory, palette, cli: one left edge, heights to content.
- agents: one scene. Eight traces from a via field to staggered pads; `bake/scenes.py` solves each meander so all eight lengths are equal (manifest `spread` is 3e-7 s), so the pours land together. The task card shows the prompt and three steps that follow `t0`, `tune` and `end` of the manifest. One connect snippet. The terminal card, the fake Pause and Undo keys and the meander ornaments are gone.
- loop: no step numbers; inactive step names are `--ink-2` and not faded; the return track clears the text and the thermometer label.
- files: three points as one list on the left, the picture on the right; on phones the picture shows with its two labels.
- importers: eleven rows fan into one Kelvin pad (the old version ran off the right edge).
- intro: the wordmark hands off to the nav logo. `ui/intro.ts` `land()` flies a copy of the nav mark from the slab's word box (`introWord()` in `slab/index.ts`) to the nav in 900 ms; the intro canvas fades in 240 ms and the ceramic cover fades from 520 ms.
- Copy merged from Neon (`copy-patch.json` is deleted): Lord Kelvin answer, repeated facts cut, chart copy, `agents.scene`, beta warning.
- The Sonnet agent's sections (hero, views, everything, open, faq, download, nav, thermo, index.html) are in. Stage heights it set: views 1080, open 560.
- Bug fixed: `run()` in `slab/index.ts` replaced the `onUpdate` of the tween it received, so the palette pulse and the feature heat never ran. It now calls the first callback too. Seen: a palette row fires its track; the hot feature pad follows the selected row.
- Reduced motion: intro skipped, every scene in its end state, no console error. `pnpm build` passes.

Not done:
- Phones show no copper in the hero, views, palette and features sections (`slab/slab.css` hides those canvases).
- On phones the feature picture sits below the ten rows, so a tap on an upper row changes a picture that is off screen.
- No `og:image`: `public/brand` holds only an SVG. The `og:` title and description are typed into `index.html` and do not follow `copy.json`.
- Not tested: Safari, Firefox, a real phone, 768 px width in this pass. Nothing is committed or deployed.

### Second pass (2026-12-07, the owner: "improve & improve further ... think of a guy")

Read as one visitor: a KiCad user on a laptop who followed a link, gives the page a few seconds, and shares one screenshot.

Done, each seen in headless Chrome:
- Intro: ends at 2.3 s (was about 3 s before the handoff). The hero is no longer hidden under it: `.reveal` moves only, so the `h1` paints at 0.2 s (measured with a `largest-contentful-paint` observer). It plays once per browser (`localStorage`); `?intro` replays it, `?nointro` skips it. `index.html` sets the ceramic background inline, so there is no dark first frame.
- Views: on desktop the stage pins for 1.3 screens and the scroll steps through the six views (`scenes.views` in `slab/index.ts` sends `kelvin:view`; `views.ts` selects the tab). No pin on phones, with reduced motion, or when the stage is over 1.1 screens tall.
- Palette: when it first comes into view it types `drc`, runs the first result (the copper pulse fires) and clears. Focus or a pointer press cancels the demo.
- Heading and lead of each section rise 16 px and fade in once (`will-arrive` / `is-in` in `main.ts`). Nothing else has a scroll entrance; the slabs are the entrance.
- The agent-loop section is cut: it repeated the agents section as a five-step list. Its file, scene, slab, styles and copy are removed. A copy of the source before this pass is `assets/brand/site-concepts/site-src-before-pass2.tgz`.
- Copy cut with the `clean-copy` ladder: speed lead and footnote (the footnote now says which two rows are timers inside each program), memory lead, views lead and the "GPU time is not measured" clause, palette lead and hint, CLI lead and caption, importers lead, download lead, chart legend, the connect caption, the three file points, two feature lines. Unused keys are deleted (`agents.prompt`, `buttons`, `terminal`, `every.stats[].label`, `speed.board_caption`).
- Link preview: `public/og.png` (1200x630, rendered from the intro slab) with `og:image` and `summary_large_image`. The address comes from `VITE_SITE_URL` in `.env`.
- Phones: the feature picture is sticky above the ten rows, so a tapped row changes a picture that is on screen.

Not done: copper on phones for hero, views, palette and features; Safari, Firefox and a real phone are untested; `measure.mjs` hangs since the views pin was added (the script, not the page, is the suspect: it was not investigated).

### Third pass (2026-12-07): chart, copper, download, motion

Done, each seen in headless Chrome:
- Pours are capped at 1.9 s (`POUR` in `slab/index.ts`).
- `#every` is a ranked chart: one bar per kind of job at its median gain, KiCad as the 1x line, a tooltip with the runs behind each bar (`ui/every.ts`, `bake/scenes.py` `every`).
- Copper is brushed metal with a dark-to-light range, sheen bands and a rim (`slab/shader.ts` `envMap`). A flat version was rejected by the owner.
- Download: OS logos on the buttons (`ui/os-icons.ts`); the beta warning, licence line, "Room temperature." and the macOS quarantine command are cut.
- The motion audit's 36 findings are applied by a Sonnet agent. Its three open questions: the returning nav covers the pinned views heading on an upward scroll; a tab click before the pin starts jumps the page into the pin; the `#every` tooltip keeps its 0.97 scale-in under reduced motion.

### Fourth pass (2026-12-07, the owner: "can we use this [portalgl.com]? ... keep the user engaged and hooked")

PortalGL's idea is used, not its package: one WebGL context for the page, and one scroll-driven thing that crosses section boundaries.

Done:
- One context. `slab/engine.ts` has one hidden WebGL2 canvas and one program (`Gpu`); each section canvas is a 2D canvas that receives a copy of its slab after the draw. Textures upload one per frame; a far slab frees its textures and its canvas (`park`).
- Scroll pours the wiring. A track baked with `Slab.rail()` (group 200 in `tim.png`) arrives by position instead of time: its clock is the height of a front line at 76% of the window (`FRONT`), so copper fills as the visitor scrolls, stays filled on the way back, and the head is molten in proportion to scroll speed (`flow.heat`). On load the front sweeps from the top in 1.4 s. At the page end the front rises to the bottom edge so the last section completes.
- Three buses now join sections (`FEED_A`, `FEED_B`, `feed_c` in `bake/scenes.py`): hero screenshot → left margin through speed, every, memory → views screenshot; views → left margin through palette, agents, cli, files → a five-pad header in features; features → the Kelvin chip in importers. A bus that continues carries its lag so heads do not jump at a seam.
- Charts and races keep their timed pours. Phones and reduced motion show every rail filled and cold.

Measured in headless Chrome at 1440x900, DPR 2, one scroll down and up at 30 px a frame, with the intro (script: scratchpad `audit/amb-perf.mjs`; the machine was shared with another agent, so the frame numbers are indicative):

| | before | after |
|---|---|---|
| WebGL contexts | 14 | 1 |
| program links | 23 | 1 |
| context losses | 18 | 0 |
| frames over 34 ms (of 772) | 23 | 0 to 6 |
| worst frame | 97 ms | 31 to 46 ms |
| texture uploads | 138 | 138 |

Reduced-motion captures before and after the engine change differ only inside the product screenshot image.

Not done: phones have no scroll pour (their slabs are cropped, so the buses cannot join); FAQ has no slab, so nothing crosses it; a texture upload still costs about 6 ms on the main thread, which is why a few frames stay over 20 ms; Safari, Firefox and a real phone are untested; `public/og.png` shows the old copper. The visual audit (`audit/findings-visual.md`) is not applied.

Typography (same day, a Sonnet agent, report in scratchpad `audit/fix-type/report.md`): Science Gothic at weight 460 for headings and figures, Archivo for text, Red Hat Mono for code; 27 of the audit's 29 findings applied (two no longer had a target). Curly apostrophes, the multiplication sign and non-breaking spaces before units are now in `copy.json` itself; the built bundle is byte-identical to the one the agent's build-time rewrite produced. Open: the 900 to 985 px range still drops some text under 13 px (the fix is a 1200 px desktop breakpoint, which also moves the copper layout); `kicad-cli` is set in mono inside the CLI heading; list titles at weight 600 sit next to headings at 460.

## Intro sharpness and pour seams (2026-12-08)

- The bake scale is now set per slab (`Slab(..., scale=)`). The intro bakes at 2.4: 3840x2160, time map 1920x1080, 410 KB in total, up from 240 KB. The other slabs stay at 1.6. The SDF is stored in 1.6-scale units, and the shader's `uTexSize` is `W*1.6, H*1.6`, so glow and noise look the same at every bake scale.
- Seam where the feed bus meets the wordmark: the late-filling wordmark edge now ignores edges within `lead` of existing copper.
- Streaks where the exit bus meets the wordmark: the exit tracks are stamped as pending before the wordmark, then filled only where still pending. They start from the wordmark's own arrival time at their start pixel.
- Glow wedges: glow outside the copper averages 8 time-map taps on a 14-unit ring. Before, glow came from the nearest copper pixel, which left hard diagonal edges where two copper regions met.
- Evidence: `scratchpad/audit/i3/` (intro frames and the `zA`/`zB` crops) and `scratchpad/audit/zs-*.png` (scroll pours at DPR 2).

Typeface (2026-12-08, a Sonnet agent, report in scratchpad `audit/fix-font/report.md`): Schibsted Grotesk replaces Science Gothic and Archivo for headings and text (Instrument Sans was tried and rejected); Red Hat Mono stays for code. Headings and figures are 520 with negative tracking, nothing is heavier than 600, and Schibsted figures are proportional because its tabular period leaves a visible gap. Fallback metrics were re-measured and the preload points at the new woff2. The wider face needed three width fixes in the chart and feature list at 900 to 1280 px. `tsc` and the build pass; captures at 1440, 1024, 390 and 360 were judged by eye. Safari, Firefox, a real phone and the intro are not checked.

## Sub-pixel edges in the bake (2026-12-08)

The user still saw the intro as very low resolution after the scale bump. Cause: `finish()` took its distance fields from a thresholded mask (`groove > 0.5`, `copper > 0.5`), so rims, highlights and the copper SDF were stepped on every curve and diagonal.

- Each stamp now also writes an exact signed distance (`gsd`, `csd`). `refine()` uses it to correct the mask's distance by at most 0.8 px. The wordmark's distance comes from its 3x supersampled mask.
- Fillets have 19 points, up from 7. Stamp boxes are padded by `PAD = 8`.
- Shader: the five linear maps sample with a -0.6 LOD bias, so the 3840 intro is not blurred by mip blending at 2880.
- Engine: the canvas cap is `max(2880, manifest.w)`, so the intro renders up to 3840 px wide on wider retina screens.
- All 15 slabs rebaked; `public/slabs` is 2.4 MB. `tsc` and `pnpm build` pass.
- Evidence: `scratchpad/audit/i4/px-c.png` (before) against `i5/px-c.png` (after), `i5/mid.png`, `i6/sheet.png` (intro at 1728x1117, DPR 2), `zs-cmp.png` (a section, old and new), `sh2/sheet.png` (full page).
- Open: the sections stay at bake scale 1.6 (2560 px), which is a 1.1 to 1.35 times upscale on retina laptops. Raising it costs upload time per texture; not measured.

## Persuasion pass and simplification (2026-12-08, state at 14:27)

The user's steer through the day: "try to make it simple. ur making it look like noisy slop", then for the hero "the ss and that text is enough".

- **Page order:** hero, speed, memory, agents, views, palette, everything, import, open, faq, download. The `cli` and `files` sections, their slabs and their copy keys are gone.
- **Hero:** h1, one sentence, one download button (auto-detected OS), the board screenshot. No figures, no second button, no version or size string anywhere.
- **Header:** three links (Speed, Agents, Features). Star and Sponsor are outlined pills in `cta.css` (`.nav-pill`): the star fills and turns 72 degrees on hover, the heart fills and beats. The star count shows from 50 stars (`STARS_SHOWN_FROM` in `nav.ts`); labels hide between 900 and 1179 px; Sponsor hides under 480 px.
- **Intro:** the temperature readout is gone. The feed lines stop at the K's edge (`Slab.wordmark_edge`), and the bevel inside the wordmark uses the wordmark's own distance (`Slab.own`), so no line leaves a ridge in the K or the n. The exit lines sit 7 units above the n's base (intro and download).
- **Speed:** h2 "Faster than KiCad at all 138 jobs." Race rows are sorted by gain (27, 19, 12, 11, 6, 4), KiCad's bar first and Kelvin's second, the multiplier on Kelvin's line. The chart shows the best run per kind of job (`max`), not the median. The tooltip is a three-column table (board, KiCad 10, Kelvin) that opens under its row at the chart's axis.
- **KiCad is flat disabled grey** (time-map groups 100 to 199, `shader.ts`); Kelvin is the only copper. Memory rows have a copper and a grey bar; memory h2 is "Up to 90% less memory."
- **Agents:** h2 "Your agent edits the open board.", two figures (650 MCP tools, 12x faster than kicad-cli), the clients line, and a two-line terminal with the same Gerber export under both commands (`copy.agents.lines`). No config card, no copy button.
- **Feature section:** h2 "A full replacement for KiCad." with a sub about switching back; it replaces "All of KiCad is here" and "Your files stay KiCad files".
- `watchSections()` in `thermo.ts` only sets `aria-current` on the header links; the side ruler is gone.
- Copy by Neon through Droid: scratchpad `neon/copy-patch.json`, `audit/neon-copy-3.json`. The feature h2 is the user's own wording.
- Checks: `tsc` and `pnpm build` pass; a walk of all 11 sections at 390x844 and 1440x900 has no page error and no horizontal overflow (`audit/rv6/sheet-m.png`, `sheet-d.png`). Evidence for the rest: `audit/i8/sheet.png` and `i9/` (intro in slow motion), `rv6/tip0s.png`, `rv6/checks.png`, `rv6/nav-hover.png`, `rv6/top.png`.

Later the same day:
- Page order is hero, speed, memory, agents, views, palette, everything, open, faq, download. The `import` section and slab are gone; the importer names are one line under the feature window (`copy.everything.importers`).
- Race bars are normalised per row: KiCad's bar is always the full span (380 units), Kelvin's is its share. `RACE` in `bake/scenes.py`, `SPAN` in `speed.ts`, per-row counting in the `speed` scene.
- Memory rows show KiCad's bar first. Feature rows show names only. The footer strip under the download section is gone. The FAQ answer on stability says yes, beta because early (the user's statement).
- Launch work started under `docs/launch/`: `seo-aeo.md` and `seo/` (Sonnet), `outreach.md` and `reddit-rules.md` (Sonnet), `reach.md` (Sonnet), `posts-draft-1.md` (Neon through Droid). None of it is installed in the site yet.
- The dev server task reached its 2 h limit and was not restarted; `pnpm dev` in `site/` starts it.

## Sources diagram, footer flicker, SEO install (2026-12-08, state at 15:03)

- `#everything` is the sources-into-Kelvin copper diagram again: KiCad 10 (bold) and the 11 importers on the left, twelve tracks into one Kelvin pad. The ten-row feature list is gone (`everything.features` and `everything.imports` removed from `copy.json`). Scene: `everything()` in `bake/scenes.py`; rows in `src/ui/everything.ts` follow its centre line 540 and pitch 42. Nav "Features" goes to `#views`.
- Phones show that diagram too: canvas at 2:1, view `[870, 540, 1240]`, the "Kelvin" label placed on the pad with container units (`sections.css`), the twelve names in two columns below. Seen at 390, 360, 820 portrait, 1024 and 1440.
- Footer hover flicker, root cause: a slab stops drawing 1.2 s after the pointer rests, and the molten ripple read the global ticker time, so on the next move it jumped ahead by the idle time. `Slab` now keeps its own `flowClock` that advances only while it draws (`src/slab/engine.ts`). Mean frame difference between the last frame at rest and the first frame after: 0.853 (max 20) before, 0.163 (max 3) after.
- SEO drafts from `docs/launch/seo/` are installed:
  - `static-content.ts` (a Vite plugin) writes the whole page as plain HTML from `copy.json` into `#app`; `main.ts` replaces it. Built page without scripts: 1 `h1`, 9 `h2`, 8 `h3`, 2 tables, 835 words. Seen with scripts off (reads top to bottom) and on (1 `h1`, 1 `main`, 10 canvases, no console error).
  - `index.html`: canonical, robots, Open Graph, X card, icons (`favicon-96.png`, `apple-touch-icon.png`), JSON-LD (`WebSite`, `WebPage`, `SoftwareApplication`, `SoftwareSourceCode`, `Person`).
  - `seo/{robots.txt,sitemap.xml,llms.txt,llms-full.txt}` are templates; the `crawlFiles` plugin in `vite.config.ts` writes them into `dist/` with `VITE_SITE_URL`, `VITE_KELVIN_VERSION` (both in `.env`) and the build date.
  - `copyMeta` used `replace`, which left the second `{{description}}` in the built page; it uses `replaceAll` now.
- Claims the SEO agent found false, fixed in `copy.json`:
  - Views: "KiCad starts a separate program for each of these six" was false (KiCad 10.0.8 opens its editors as windows of one process). Now "Six views, one window." and "KiCad gives each of these six its own window. In Kelvin they are views of one."
  - Agents: editing the open board needs `kelvin mcp --attach` (`crates/cli/src/main.rs`); the sub and the FAQ answer say so.
  - FAQ: "every claim on this page is a measured time or size" is now "every speed and memory figure".
  - `meta.title` is "Kelvin: PCB design in Rust, compatible with KiCad 10"; `meta.description` has no number.
  - A trademark line (`copy.legal`) closes the page.
- Headline (state at 15:14): the owner agreed to drop "KiCad, reimagined." for the trademark. Neon wrote 45 candidates in `docs/launch/headlines.md`; the owner chose "PCB design, reimagined." (`hero.h1` and the README tagline). Six candidates were rendered in the real hero (scratchpad `audit/rv8/heroes.png`).
- Credit to KiCad (found by the reach research: no AUTHORS or NOTICE file, 2,135 ported files name no KiCad author): root `NOTICE`, `docs/credits/KICAD-AUTHORS.txt` (KiCad's `AUTHORS.txt` at tag 10.0.8), The visible credit (README "Credit" section, site credit sentence and "Donate to KiCad" link) was taken out again on the owner's word; whether `NOTICE` and the authors file stay is open. The packager copies `NOTICE` and the authors file into each release's licences folder (`xtask/src/package.rs`, two lines, not built yet: the 0.2.0 packaging run is its first test). Both files must be committed before that run, or the packager stops at "copy NOTICE". Not done: copyright lines in the ported Rust files.
- Launch posts: `docs/launch/posts.md` is the set to use (written in the voice of the phonedriver posts after the owner called Neon's two passes monotone and too narrow); `posts-final.md` keeps the kits for Hacker News, the KiCad forum, r/rust and r/mcp, the press sheet and the other languages.
- Site icon: the app icon itself (`assets/icon.svg`: ink k on the porcelain tile), cropped to the tile and without the drop shadow; the owner chose it over a copper tile. `public/favicon.svg`, `favicon.ico` (16, 32, 48), `favicon-96.png`, `apple-touch-icon.png` (180, full bleed). Seen at 16, 32, 48, 96 and 180 px.
- Owner's decisions of 2026-12-08: release `0.2.0`, every number (the 650 tools included) is updated in one pass after 0.2 is finished.
- Not changed, the owner decides:
  - "650 MCP tools" (`agents.stats`): the 0.2.0 server lists 4 tools by default and 668 with `--full-tools` (the SEO agent's run of 8 December; `crates/cli/src/session.rs`).
  - README: `"command": "kelvin"` is not on PATH after an install; README says "extreme beta" while the site says stable beta.

## Deploy (2026-12-08, state at 16:16)

- Initial deployment on the temporary domain and `https://kelvin-five.vercel.app`. Checked with curl: page 200 with the right title, h1 and canonical; `robots.txt`, `sitemap.xml`, `llms.txt`, `llms-full.txt`, `favicon.ico`, `og.png`, `shots/board.webp` and a slab manifest all 200.
- Source on GitHub: branch `site` of `hridaya423/kelvin`, commit `3d21cdee9`. It is a worktree at `/Users/hridyaagrawal/Honey/kelvin-site`, branched from `origin/main`, and holds only `site/` (no `node_modules`, `dist`, `__pycache__`, `progress.md`). The working copy for edits stays `site/` on `v02`, where it is untracked.
- Vercel: team `hridaya423s-projects`, project `kelvin` (`prj_6Vp0J0JmDNLg7FE7LY6kJIXzgnOa`), root directory `site`, Vite, `pnpm install --frozen-lockfile`, `pnpm build`, output `dist`. Production deployment `dpl_93gNiSdSohXrsAsxRqLNUMSfPqHc`, made by tool from ref `site`.
- Since 2026-12-09 the site lives in `site/` on `main` (merge 01e13b302); the `site` branch is deleted. The project's production branch is `main`. Ignored build step `git diff --quiet HEAD^ HEAD -- .` skips pushes that do not touch `site/`.
- To redeploy: `rsync -a --delete --exclude node_modules --exclude dist --exclude __pycache__ --exclude progress.md site/ ../kelvin-site/site/`, then in the worktree (detached at `origin/main`): `git fetch origin main && git checkout --detach origin/main`, rsync, commit, `git push origin HEAD:main`. A push that touches `site/` deploys production.
- Spaceship delegates `trykelvin.app` to Cloudflare. The apex and `www` use the project target `9d6fa76c70e44c87.vercel-dns-017.com`. Vercel redirects `www` to the apex.
- `VITE_SITE_URL=https://trykelvin.app` in `.env` supplies the canonical link, Open Graph URLs, sitemap, JSON-LD and llms files.
- Downloads (since 16:24): every link goes to `releases/download/v$VITE_KELVIN_VERSION/<file>`, now `v0.2.0` (`src/ui/release.ts`, `static-content.ts`, the JSON-LD, the llms files). The tag does not exist yet; the release at 18:00 must use tag `v0.2.0` and the 0.1 asset names `Kelvin-windows-x64.exe`, `Kelvin-macos-arm64.dmg`, `Kelvin-linux-x86_64.tar.xz`, or the buttons answer 404.
- Speed rows: each multiplier is centred on its pair of bars (`y0 + 45`), right edge at 748 units, 32 units further right between 900 and 1199 px so it clears the KiCad label. Seen at 900, 1024, 1440, 1920.

Open:
- Numbers wait for the user's new run (hero meta description, speed, memory, the 12x).
- No measurement supports "more token efficient with our MCP": `docs/ax/scoreboard.md` shows Kelvin's MCP arm using more tokens than KiCad's scripting arm. `copy.agents.stats` takes a third figure when one exists.
- An autorouter section (the user's idea for section 2) waits for a real capture and numbers; the last lane figures are in `docs/progress/v02-orchestrator.md` (2026-12-08 01:58).
- Dead CSS of the removed parts is still in the files (`.cli-*`, `.files-*`, `.chips`, `.mcp`, `.points`, `.late`). `copy.alts` holds old alternates.
- `og.png` shows the old copper and type. Screenshots will be retaken by the user (`route.webp` is hazy because the app dims the board while routing).
- Phones still get a link to the download section, not a way to send the link to a desktop.
- Only headless Chrome was used. Safari, Firefox and a real phone are untested.

## Scroll performance (2026-12-08)

- Cause measured in headless Chrome at 1440x900, 2x: every visible slab redrew at full 2x resolution each scroll frame, 9.07 Mpx shaded per frame. Lazy slabs uploaded their textures inside animation frames: under 4x CPU throttle 5 of the 6 slow frames (over 20 ms) landed on an upload (up to 29 ms).
- Fixes: while the page scrolls (and 140 ms after), slabs render at 1.2 device px per CSS px and the 2D canvas scales the result up; the first still frame redraws at full resolution (`engine.ts` `MOVING_PX`, `index.ts` `movingUntil`). Texture uploads run in `requestIdleCallback` (Safari: `setTimeout`). On desktop a slab drops its textures only 6 viewports away (phones keep 2.5), so scrolling back up no longer re-uploads.
- Result, same run: 3.85 Mpx per frame; under 4x throttle slow frames 6 to 0 and 1 in two runs, none on an upload. The settled render matches the old one pixel for pixel by eye. Measured with `audit/perf.mjs` in the session scratchpad; a real Safari and a real phone are not measured.
- Seams between sections (2026-12-08): each section's copper was lit from its own position, so neighbouring sections were lit differently and the copper changed shade at every join. The reflection used `uv`, which restarts at the top of each section, and so did the surface noise; the light offset came from the section's centre. Now the reflection follows screen position (`sp`, `uView`), the noise follows page position (`uPageY`), and the scaled copy during scrolling is inset by half a pixel so no row from outside the drawn area bleeds into a one-pixel line. Checked on six frames captured mid-scroll (`audit/midscroll.mjs`): no seam left.
- Stale sections while scrolling (2026-12-08): visibility came from an IntersectionObserver, whose callbacks arrive late during fast scrolls, so a section on screen could be skipped and keep an old frame (the cut-off hot band the owner saw). The render loop now measures each canvas with `getBoundingClientRect` when the page moved or a section booted. Debug log over wheel bursts at 1512x982, 2x: 5 stale frames of 1,203 before, 0 of 1,147 and 0 of 1,152 after.
- Numbers of 2026-12-08 (owner): memory with the Jetson board open, median of 3: `kelvin mcp` 240 MB, pcbnew 594 MB (2.5x), Kelvin app 1,523 MB (0.1: 1,827 MB). Default MCP list 4 tools in 3,179 bytes; full list 670 tools; about 858,000 lines of Rust. The memory pair is now the board-open figure (h2 "2.5× less memory."); the table keeps the per-job peaks of the speed run until new ones arrive. The pair blocks shrank to 440 so the Kelvin block clears the table; `memory.ts` places the labels from the same formula as `bake/scenes.py`. More numbers are coming from the owner.

## SEO/AEO pass (2026-12-18, branch `seo-aeo`, uncommitted)

Skill: `~/.agents/skills/seo-aeo` (OpenAEO vendored + Jam's prompts verbatim). Audit data in `../aeo/` (repo root).

Done:
- Reviewed the earlier agent's uncommitted SEO work (guide pages `public/{mcp,kicad,speed}`, footer guide links, FAQ items, llms.txt). Kept it; fixed its wrong facts: `kelvin pcb fab --house` → `--preset` (`crates/ax/src/fab.rs`); token run was KiCad 10.0.7, not 10.0.8, and non-cache tokens are 131,091 / 350,416 (`docs/audit/2026-12-16/round5/README.md`); "100% offline" claims replaced by what the code supports (HTTP libraries, remote parts, PCM and git remotes use the network); llms.txt lead no longer says "built on KiCad 10's engine".
- Sitemap `lastmod` per URL from `git log` of its source files (`{{LASTMOD paths}}` in `seo/sitemap.xml`, `lastChanged` in `vite.config.ts`); dirty or untracked paths use the build date.
- `kelvin-five.vercel.app` 308s to trykelvin.app through the Vercel project's domain setting (a `vercel.json` host redirect did not fire on that host and was removed).
- Test `guide pages repeat the measured figures...` in `scripts/measured.test.mjs`: fails when a guide page's figures drift from copy.json / llms-full.txt / measured.json. Seen red with 9.3→9.4, green restored. `pnpm build` passes; 5/5 tests pass.
- Live checks: all AI crawlers 200, robots open, homepage schema valid, http/www 308 to apex, 404 correct. Guide pages 404 live until deployed.

- Audit (Claude, 63 runs): Kelvin recommended 0/43; report, findings F1–F28, actions S1–S15 and N1–N11, 60-day plan and three drafted fixes in `../aeo/` (local, not committed: it holds unsent pitches).
- From the audit: guide page titles and first lines now answer the questions Claude lost (p23 "faster editor that opens KiCad files", p24 "let Claude Code edit a KiCad board", p08 speed); homepage FAQ adds that question and FAQPage JSON-LD; the Mac app is described as notarized (it is); ngspice ships on Windows and macOS; the stability answer matches the release notes; kelvin.ai disambiguation; "not a KiCad MCP server" reworded to what Kelvin is.
- Google Search Console: domain property trykelvin.app verified by DNS TXT (Cloudflare Domain Connect), sitemap Success. Bing Webmaster Tools: imported from GSC, sitemap submitted. IndexNow key `public/df10b799619672f42225e38b70387928.txt`; run `pnpm indexnow` after each deploy.

Deployed 2026-12-18 (`71358c2f7`): four pages 200, IndexNow 202 for 4 URLs.

Analytics (2026-12-18): PostHog, organization "Kelvin", project "Kelvin site" (id 827910, US cloud), the user's own account. `public/analytics.js` holds PostHog's snippet; every page loads it with `defer`. Cookieless (`cookieless_mode: 'always'`, project setting `cookieless_server_hash_mode` 2, IPs anonymized): no cookies, no storage, no banner, no GeoIP. No autocapture, no replay, no surveys. Events: `$pageview` (with referrer and utm) and `download_clicked` (`file`), on any link to `/releases/download/`. `vercel.json` proxies `/a/*` to PostHog so tracker blockers that block posthog.com hosts don't drop the events (the Aside browser blocked `us-assets.i.posthog.com` in a local test).

Listings (2026-12-18): AlternativeTo "Kelvin PCB" submitted (free queue, 9 alternatives linked, `alternativeto.net/software/kelvin-pcb/`); Brave URL submit Success for 4 URLs; Glama already indexes `glama.ai/mcp/servers/hridaya423/kelvin` (backlink on `/mcp/` for the awesome-mcp-servers PR). mcpservers.org submitted on the free plan (review within 2 weeks; approval email goes to the user).

Remaining: `../aeo/actions.md` N1–N11; Core Web Vitals (PageSpeed API quota was exhausted on 2026-12-18).

## Mobile load (2026-12-18)

- Live Lighthouse before (mobile, slow 4G, 4x CPU): score 59, LCP 4.2 s, TBT 810 ms, 751 KiB; desktop 98. The hero is a 2560 px, 300 KB screenshot sent to phones; the crawler copy in `#app` also fetched it before JS replaced it.
- Fix: `pnpm shots` writes 800/1280/1920 px copies of each screenshot (`scripts/shot-sizes.mjs`, cwebp q85 sharp_yuv); hero, views, preload and the crawler `<img>` use `srcset`/`sizes`. `/assets/*` (hashed) now `immutable` for a year (`vercel.json`; was 4 h).
- Local static server, before → after, 3 runs each: mobile score 75 → 79, LCP 5.6 → 4.6 s, 807 → 563 KiB; desktop 1,435 → 1,249 KiB. An iPhone (390 px, 3x) gets the 1280 copy; crop at device pixels matches the 2560 original by eye.
- Deployed 2026-12-18 (`d06ceed55`). Live mobile, 3 runs: score 89/94/93, LCP 3.3/2.7/2.8 s, TBT 20–40 ms, 504 KiB (hero 53 KB). TBT was 810 ms in the single run before; the change does not explain that drop, so read the earlier figure as noise. IndexNow 200 for 4 URLs.
- Left: LCP waits for the intro (plays on every load, by decision) and JS-built hero. TBT in Lighthouse is mostly WebGL texture upload under software GL; a real-phone trace is needed before acting on it. 105 KiB unused JS is GSAP/ScrollTrigger.
- GSAP lazy (2026-12-18): `slab/` and the views pin (`src/ui/pin.ts`) load by dynamic import; `intro.ts` imports `introWord` when the logo lands. Main chunk 224 → 89 KB (brotli about 28 KB); GSAP+ScrollTrigger and slab code are separate chunks with `modulepreload` (`introChunks` in `vite.config.ts`), so the intro download still runs beside the main chunk. Throttled mobile (150 ms, 1.6 Mbps, 4x CPU), 2 runs each: intro canvas starts at 2,516–2,521 ms both before and after, first paint 2,556 → 2,340 ms. Without the preload the intro started about 100 ms later. Views pin checked at 1440x900: tabs advance Board → Gerber → Footprint → Symbol.

## Docs pages (2026-12-18)

The owner asked for the guide pages to meet the homepage's standard.

- `/mcp/`, `/kicad/`, `/speed/` and the new `/ci/` are Vite pages (`mcp/index.html` and so on), no longer static files in `public/`. Each page holds only its title, description and `<main id="doc">`. `docs-chrome.ts` adds the shared head (canonical, Open Graph, TechArticle and BreadcrumbList JSON-LD, analytics), the homepage header, the docs sidebar, the "On this page" list, the pager and the footer. `DOCS` in that file is the list of pages; `vite.config.ts` builds every page in it that exists.
- Styles: `src/styles/docs.css` on top of the homepage tokens and `base`, `sections`, `cta`, `polish`. Class names must not clash with the homepage: `.tabs` did, so the docs use `.doc-tabs`.
- Behaviour: `src/docs/main.ts`. Copy buttons on terminals that hold a command (`.cmd` spans) or carry `data-copy`; client tabs with a sliding chip and arrow keys; a copper via that follows the current section in "On this page"; race bars that grow at one rate so Kelvin's stops first (`--w` is the Kelvin/KiCad ratio, static under reduced motion and without JS).
- Content is real output: the review screenshot, `render` images of the PIC programmer demo, an `open` digest and a `do` reply from Kelvin 0.2.0, the SHA-256 round trip, and the workflow and timings from a real GitHub Actions run (`aeo/ci-run.md`). Figures were checked against `docs/speed/scoreboard.json`, `site/measured.json` and `docs/ax/agent-tokens.md`.
- Seen in headless Chrome at 1440, 1024, 768 and 390: layout, tabs by mouse and keyboard, the TOC via, race timing (KiCad bar linear over 1.1 s, Kelvin's done first; static under reduced motion), copied text, queued analytics events. Locally the only console error is the `/a/` PostHog proxy, which exists only on Vercel.

## Analytics (2026-12-18)

Cookieless PostHog, project 827910. `public/analytics.js` turns on click autocapture for links and buttons, heatmaps, dead clicks, exceptions and web vitals, and sends `download_clicked` (file, version, platform, location) and `outbound_click`. `src/ui/seen.ts` sends `section_viewed` for homepage sections and docs headings; the docs send `docs_copied` and `docs_tab`. No cookies, no storage, no consent banner. Dashboards, alerts and definitions are described in `aeo/posthog-setup.md`.

## Runtime lag on integrated GPUs (2026-12-18)

Reported on Windows 11 (Acer Aspire A315-24PT, Ryzen 5 7520U, Radeon 610M 2-CU iGPU, 1080p @ 125% scaling = 1536×864, DPR 1.25).

Root causes measured in headless Chrome at 1536×864 @ 1.25 DPR (HW Metal, 4× CPU throttle, and SwiftShader software GL):
- **Fragment shader ran full copper/glow/FBM math on 84–95.5% empty ceramic pixels** (`shader.ts`): 87 `hash()` calls (four 4-octave FBMs), 17 texture fetches (including the 8-tap `glowHeat` loop even on cold slabs), and ~25 transcendentals per pixel before `mix(ceramic, copper, 0.0)`.
- **WebGL2 → 2D canvas `drawImage` blit dominated frame time** (`engine.ts`): copying a 1920×1536 WebGL2 framebuffer onto an alpha 2D canvas added 2.55 ms/draw on M4 Pro (5× the shader draw itself) and 55 ms on SwiftShader, across every visible section at full section height (including off-screen pixels) plus all ~150 frames of `#intro`.
- **Scroll downscaling (`MOVING_PX = 1.2`) did almost nothing at 1.0×/1.25× DPR** (`1.2 / 1.25 = 0.96`), leaving Windows 1080p laptops rendering ~92–100% of full pixels while scrolling.
- **Synchronous texture upload stalls** (`engine.ts`, `index.ts`): `intro` and `hero` both ran `load(now = true)` together (12 huge textures back-to-back = 133 ms freeze on M4 Pro, 283 ms under 4× CPU throttle); lazy `texImage2D(R8)` uploads blocked 17–18 ms each under 4× CPU throttle, causing 24 dropped scroll frames; `tim.png` used `RGB8` (`UNPACK_ALIGNMENT = 1`, 4× slower than `RGBA8`).
- **Wasted redraws and layout thrashing** (`index.ts`, `thermo.ts`, `pin.ts`): 3,249 `getBoundingClientRect()` calls per scroll; `#views` redrew 60 fps while pinned; `speed` overwrote unchanged `.textContent` every tick; `watchSections` rewrote `aria-current` every scroll frame; `#intro` leaked its 2D canvas after finishing; desktop `reach = 6` parked and re-uploaded top slabs on scrolling back up.

Fixes:
- `src/slab/shader.ts`: precomputed 128×128 seamless `uNoise` texture (4-octave FBM + value noise), structured early-skip on empty ceramic and cold copper, CPU-computed `uFlags` (`timedHot`, `railHot`, constant `uLod`) gating `uSdf`/`uTim`/`glowHeat` and precomputed 8-direction offsets, steel early-exit. Shader-only cost on 1920×1536 dropped 0.43 → 0.05–0.07 ms on M4 Pro (6–8.6× faster).
- `src/slab/engine.ts`: direct WebGL2 rendering inside `#intro` (0 blits during intro, 1 snapshot on fade-out, DOM node and canvas removed on dispose); `{ alpha: false }` opaque 2D canvases; visible-viewport slice scissoring + partial `drawImage` after initial full draw; `RGBA8` for `tim.png` and `LINEAR_MIPMAP_NEAREST` for linear maps; 384-row `texSubImage2D` strip uploads in idle queue (visible-first priority) and yielded half-height uploads for `intro` (`now = true`); `MOVING_PX` replaced with `min(0.75, 1.15 / k)`.
- `src/slab/index.ts`, `src/ui/thermo.ts`, `src/ui/pin.ts`: `hero` loads via idle queue while `#intro` plays; desktop `reach` raised to 14; batched `syncRect()` once per scroll tick (0 `getBoundingClientRect` on pointer/idle); skip scroll redraws when `rect.top` didn't move (pinned `#views`); faster rail cooling cutoff (`tau = 0.28s`, cutoff `0.015`, gated on `railHot`); tighter pointer linger (`500 ms`); adaptive GPU frame-budget controller (`tier 0/1/2`) scaling active motion (`1.0 / 0.72 / 0.52`) and pacing non-essential scroll/pointer redraws only when frame times exceed 24/42 ms, snapping back to crisp 1.0 at rest; cached DOM mutations in `speed`, `memory`, `agents`, `thermo`, and `pin`.

Matched before → after at 1536×864 @ 1.25 DPR:
- **HW (M4 Pro)**: intro 56.8 → 60.0 fps (max frame 133.4 → 16.8 ms, 0/0/0 jank; blits 159 → 35); scroll 60.0 fps, total MPix 1,232 → 440 (2.8× less), `gbcr` 3,249 → 1,480; pointer `gbcr` 329 → 0. Retina (1440×900 @ 2×): 59.5–60.0 fps across all phases.
- **4× CPU throttle**: intro 48.8 → 54.8 fps (max 283.4 → 66.7 ms); scroll 55.3 → 58.4 fps, p95 33.3 → 16.8 ms, jank >18/34/50 ms 24/5/1 → 8/2/0; pointer re-uploads 3 → 0.
- **SwiftShader (software GL proxy for weak GPU)**: scroll 3.4 → 17.1 fps (5.0×), p50 283.4 → 16.8 ms (16.9×), total MPix 1,035 → 129 (8.0× less); post-scroll 6.6 → 42.9 fps (6.5×); pointer 5.6 → 35.3 fps (6.3×), p50 183.3 → 16.7 ms.
- Visual parity checked across 13 desktop/mobile captures (`d-hero` mean diff 0.83/255, `d-speed` 0.86/255, `d-palette` 0.73/255); E2E verified intro handoff, all 6 pinned views tabs, palette demo, reduced motion, and `?nointro` with 0 console errors; `pnpm build` and 5/5 tests pass.

## 24 December 2026 · Finding an editor by file extension

The comparison index links to the existing KiCad page and guides for all 14 entries in the import list. Each guide starts in `site/compare/*.md`. The comparison script uses the manual renderer to write the HTML at build time. The same Markdown is available at each guide's `index.md`. Run `pnpm compare` after editing a guide in a running development server. Dev startup and the production build run it automatically.

The source names on the homepage and in the manual link to their respective guides. A filename typed into the index stays in the browser. Ambiguous extensions keep all matching editors in view. The finder and guide pages work as ordinary links without JavaScript. The KiCad guide explains the Rust port. The MCP guide uses a converted HiFive1 board for a read-only example.

Local release checks passed on 24 December. The six site tests and measured data check passed. The static crawl found 31 pages with 5,653 link and asset references and no errors. I inspected the new guide, search, table, homepage and cross-link views in Chrome on the Mac mini. The initial mobile table headings overlapped. After the fix the final run passed 154 checks at 320, 390, 768 and 1440 pixels, including keyboard navigation and the no-script paths. The four shell commands on the comparison pages ran on the public inputs in a temporary folder. The MCP open call matched the published part, net and layer counts. The imported board's checksum stayed unchanged.

The 31 pages and 187 assets on Cloudflare matched the comparison build. Chrome passed 84 checks on the live site. All 14 Markdown responses linked to their HTML pages as canonical. IndexNow accepted 31 URLs on 24 December.

PageSpeed flagged a mismatch between the visible and accessible names of the Star and download links. The memory sort control had the same problem. The homepage also maintained two copies of the guide links, both missing the new comparison index. The footer now uses the docs list in the initial HTML and remains in place as the app loads. I inspected the 390 and 1440 pixel views. The local build passed 54 footer, keyboard and accessibility checks and all 154 editor checks across four widths. The crawl checked 5,654 references with no errors.

A second accessibility pass found 41 instances of keyboard-inaccessible scroll areas across 30 docs pages at 390 and 1440 pixels, including repeats at different widths. It also caught missing spaces in the raw text of the Star and download links. The docs now put overflowing areas in the tab order and remove the stop when the content fits. In the local build, axe 4.14.1 reported zero violations for the tested WCAG 2.0 and 2.1 A and AA rules and the label check across all 31 pages at four widths. Chrome passed 38 keyboard and resize checks. I inspected the focus rings on the shortcuts list, shortcuts table and CI example. Automated checks do not establish accessibility conformance.

The editor list moved when the filter appeared. With the application script delayed one second, Chrome recorded a layout shift of 0.085 at 390 pixels and 0.035 at 1440. The filter now reserves its space while loading and stays out of the way when scripts are disabled. With a 4.6 second delay the docs fallback also hid working controls after startup. The docs entry point restores the interactive styles when it finishes. The same checks passed after the fix. Four widths gave zero shift in the delayed test, all 154 editor checks passed, and I inspected the phone view of both results for sensor.BRD.

The displayed commands on the Altium page ran together even though Copy preserved the line break. The same style collapsed nine multiline samples in four guides. Long code now preserves whitespace while wrapping to fit narrow screens. Chrome showed one line per sample before the fix. The comparison of displayed text with source passed for all nine examples at 390 and 1440 pixels after it. I inspected the command block at both widths.

### 24 December · Search and image discovery

The closed search dialog repeated 137 links on each of the 30 documentation pages. The guides now share one search index and create the links when a reader opens search. The built HTML fell from 1,362,727 bytes to 988,556 across the 31 pages. All 137 destinations and labels matched the old index. A crawl with scripts and dialogs excluded reached every page within two links of the homepage.

The sitemap lists 18 image references across seven pages. Five guides use a screenshot from the guide in their link preview and structured data. The static homepage links to all six board views. The KiCad guide shows where to find the demo in the Linux package and how to try the Rust autorouter.

Six site tests, 1,553 static references and 72 browser checks passed at 320, 390, 768 and 1440 pixels. After a release, pass changed paths to IndexNow, for example `pnpm indexnow / /kicad/`. It rejects paths missing from the live sitemap. With no arguments it still submits every page.
