# 030-check: the datasheet check

Branch `030-check`, from local `main` at a6b2551f55. Evidence: `~/kelvin-build/030/check/`. Nothing is merged, pushed or released.

## What exists

| Piece | Where |
| --- | --- |
| Parts list, checked findings, datasheet folder | `crates/engine/src/datasheet_check/` |
| Agent calls `kelvin.check.design`, `report`, `findings`, `datasheets` | `crates/plugins/src/check.rs` |
| `kelvin check parts\|findings\|allow\|dismiss PROJECT` | `crates/ax/src/check.rs` |
| "Chips" tab in Checks | `crates/app/src/shell/checks/datasheets.rs` |

A finding is a pin of the existing review sidecar (`<project>.kelvin-review.json`) with a `finding` field. Datasheets are in `.kelvin/datasheets/` with `index.json` (address and SHA-256).

## REPORT 1: steps 1 to 4 (2026-12-22)

### Step 1: the parts list

No existing query gave every part and net in one go (`find` answers one kind, in pages), so `datasheet_check` reuses the netlist exporter and reader that ERC uses, in the format of the trial's `design.txt`.

`kelvin check parts` against `kicad-cli sch export netlist` (KiCad 10.0.8), `step1-parts-vs-kicad.txt`:

| Project | Parts, ours / KiCad | Parts that differ | Nets with same name and pins | Pins | Bytes of the list |
| --- | --- | --- | --- | --- | --- |
| pic_programmer | 63 / 63 | 0 | 111 / 111 | 236 | 11,255 |
| complex_hierarchy | 68 / 68 | 0 | 53 / 53 | 165 | 7,875 |
| video | 189 / 189 | 0 | 588 / 588 | 2,033 | 68,770 |
| stickhub | 94 / 94 | 0 | 47 / 47 | 266 | 16,838 |
| kit-dev-coldfire-xilinx_5213 | 160 / 160 | 0 | 278 / 278 | 803 | 31,893 |

Compared: reference, value, footprint name, and the set of (part, pin) on each net. Not compared with KiCad: fields, pin names, pin types, the not-fitted flag. A board with no schematic is read from its footprints; that path has unit tests only.

### Steps 2 to 4: on pic_programmer, from the command line

`step4-cli.txt` has the whole run. What it shows:

- `kelvin.check.datasheets({urls})` before permission: refused, "the user has not allowed datasheet downloads for this project; the sites asked are www.ti.com".
- After `kelvin check allow`: two PDFs downloaded (run with `KELVIN_OFFLINE=0`):
  - https://www.ti.com/lit/ds/symlink/lm317.pdf, SHA-256 `1646fb2e4f8cf8c2cbd93aaf22edad368571619ad062476deca8ee29f95c65d3`
  - https://www.ti.com/lit/ds/symlink/lm340.pdf, SHA-256 `49391342cf3b05f89ae94607257ef03f678ae9f1a3bdd388252adb8b00da043d`
  - A wrong address (`lm7805.pdf`) was reported: "the site answered HTTP 404".
- A report whose quote is on the named page: `proven: true`. A report whose quote is not: `proven: false`, "the quoted words are not on page 17 of the datasheet". A report naming pin `U3.9`: refused, "there is no pin "U3.9" in the design".
- `kelvin check findings` shows both; `kelvin check dismiss 2 "..."` marks the second as dismissed with the reason.

The two findings are invented to show the mechanism. They are not faults of the board.

### Decisions and limits

- A report is written at once, also in a preview run of `do`: it is a note, not a design edit. A download in a preview run also stays. The `do` reply then still says "nothing was written", which is about the design.
- Only the user can allow downloads or dismiss (app or `kelvin check`); scripts cannot, and `vcs.pin_remove` and `vcs.pin_resolve` refuse a finding.
- "Out of date": a fingerprint of the parts, their pins and the nets on them. On a net with more than 12 pins only its name and its power outputs count, so a change far off on ground does not age every finding.
- A PDF that the user drops in `.kelvin/datasheets/` can be read by name but is not in the `datasheets()` list.

## REPORT 2: steps 5 and 6, the button (2026-12-22)

Checks has a fourth tab, "Chips" (shown when AI features are on), with one button, "Check datasheets". The tab is not called "Datasheets" because four equal segments leave about 72 pt each and that word was cut to "Datash…".

The button sends the agent the fixed instructions in `datasheet_check::PROMPT` through the same path as the chat bar. Findings appear while it runs, Stop ends it, selecting one moves to the pin on the board or the schematic and shows why, the fix, the datasheet file, page and quote. Dismissing asks for a reason and stays.

Snapshots, scenes `checks-datasheets-*` on a temporary copy of pic_programmer, 1440x900 at scale 2, in `~/kelvin-build/030/check/snaps/`. The findings in them are invented.

| File | Judged |
| --- | --- |
| `no-agent.png` | One sentence, "Connect…" and "Look again". No check button. |
| `ready.png` | The button and one sentence saying that the agent reads the design and datasheets and that it takes a few minutes. |
| `running.png` | "Checking... 1 finding so far.", the finding, Stop. |
| `findings.png` | Three findings, the selected one with why, fix, datasheet page and quote; markers on the pins; board dimmed around U3. |
| `unproven.png` | Orange diamond, "Not proven", and the reason in words. |
| `stale.png` | "Out of date" and "Run the check again." |
| `nothing.png` | "The agent reported no problems. That does not mean the board is correct." |

Fault left at that time, fixed in REPORT 3: the two buttons under a finding did not line up. Markers show only while the tab is open.

Not tried: a live click through the running app. Stills cannot show motion. "Open datasheet" opens the file in the system viewer, not at the page.

## Tests

Engine `datasheet_check`: 8 tests. App `checks::datasheets`: 2 tests, plus one in `agentbar` that runs the check with the stand-in agent. Each was run with the behaviour it names broken and failed, then passed restored. Two of the engine tests did not fail at first (folder escape, paging) and were rewritten.

## Step 7: the trial's 20 cases extended to 50 (2026-12-22)

- Blind copies: `~/kelvin-build/030/check-50/`, `B01` to `B20` copied from the trial, `B21` to `B50` new, in random order. Each has the design before the fix, `netlist.xml` (exported by `kicad-cli`) and `WHERE.txt`. Title blocks removed, main files renamed to `board.*`, no absolute paths.
- Key, apart: `~/kelvin-build/030/check-50-key/` (`key.tsv` with the maintainers' own words, `notes.txt`, `rejected.txt`, `cases.json`).
- 30 new cases from 25 repositories, at most 2 from one. 28 of the 30 are from repositories with under 100 stars (the other two are the same 676-star instrument project). All maintainer words are commit messages of the fix.
- Not run through any reader.
- Limits: some fixes sit in larger revision commits, and a few messages describe a robustness change (pull-ups made stronger, a resistor rated for more current) more than a fault. Legacy schematics were converted by the trial's script; 5 of them differ from their own board file on a few nets (`notes.txt`), 1 has no board to compare.
- Rejected candidates are listed in `rejected.txt`: 8 had no symbol library to convert from, 1 changed no connection, the rest were Eagle files, layout only, too broad or not a fix.
- Disk: 202 MB of blind copies and 79 MB of shallow repository copies; conversion output deleted.

Sources (git, shallow and blob-filtered; the commit hash pins the content). Licence as GitHub reports it; nothing downloaded is in this repository.

| Repository | Licence | Fix commits |
| --- | --- | --- |
| https://github.com/4ms/pcb-SCMv3 | none stated | af82433f00c5 |
| https://github.com/akaFunk/BlinkyBar | CC-BY-4.0 | 1e802fafe7be |
| https://github.com/arxwtf/2023_PiezoPreamp2 | MIT | 4cf047c486aa |
| https://github.com/cardonabits/haxo-hw | NOASSERTION | e3e813708b9a, 28a57dc0c2ac |
| https://github.com/coderkalyan/picofusion_h20 | none stated | b42ba5bba905 |
| https://github.com/cracked-machine/CommonSlotPSU_TouchScreenController_HW | none stated | a4e6abd46eab, 7ef6caf9fd9e |
| https://github.com/davidday99/6502-sbc | none stated | 3cf47c303aab |
| https://github.com/evanorsouw/panelclock | MIT | a36cc54d56ef, cce1276c39e6 |
| https://github.com/fallberg/MySensorsNode | NOASSERTION | 0c326c48fd02 |
| https://github.com/ihartwig/rpi-labio | CC-BY-SA-4.0 | a154e5806cac, a0931c4e5d54 |
| https://github.com/jamwaffles/optiplower | none stated | 0578d6189b0d |
| https://github.com/jkent/esp32-caliper | MIT | 5312a4c860b0 |
| https://github.com/JohSchneider/piboy-zero | MIT | c74c2cbc4a65, 389d705791f5 |
| https://github.com/lhr-solar/MPPT | MIT | 72677e98df02 |
| https://github.com/little-red-rover/little-red-rover | none stated | 58993b3fd479 |
| https://github.com/madworm/YauDL | none stated | f8b3960d375b |
| https://github.com/OpenHydroponic/rootmaster | CERN-OHL-W-2.0 | dd1345e79f84 |
| https://github.com/pwzj/ohdsp | NOASSERTION | 5cc14dd91c78 |
| https://github.com/QuantumManiac/qboard | GPL-3.0 | a4cd858a8bce |
| https://github.com/Schenktronics/ST03-attenuverter | NOASSERTION | 940e679a9947 |
| https://github.com/SeraphimlabsLLC/Crystal | AGPL-3.0 | e8c4f8813faa |
| https://github.com/shannon-greenlight/bonkulator | GPL-3.0 | fdadaefa27eb |
| https://github.com/stanford-ssi/samwise-avionics | none stated | fa255d29ec49 |
| https://github.com/Swyter/psdaptwor | CERN-OHL-S-2.0 | adc3acd4d069 |
| https://github.com/TU-Darmstadt-APQ/PDH_photodiode | NOASSERTION | 96b3582b5bca |

## REPORT 3: the orchestrator's review (2026-12-22)

| Item | Result |
| --- | --- |
| 1. Web search | On for a check, only after "Allow downloads". The consent text says that part numbers go to a search engine. The chat bar's arguments did not change. All three CLIs can be limited: Claude `--tools WebSearch`, Codex `web_search="cached"` (not offered on Windows), Droid `--only-tools MCP:kelvin,WebSearch`. Only Claude ran for real. |
| 2. Real agent | Done, below. |
| 3. Prompt | A step for serial links (TX/RX, RTS/CTS, MOSI/MISO, clock and data, pairs, bit order). Not fitted is read from the flag, the value or any field, and such a finding is marked. Two tool limits are now named (8 addresses, confidence 0 to 100). Not tuned on any of the 50 cases. |
| 4. Dismissed findings | A different problem on the same pins is listed; the dismissed one stays dismissed. |
| 5. Agents and findings | `vcs.pin_remove` and `vcs.pin_resolve` refuse a finding, from scripts, MCP, the CLI and the compare view. |
| 6. Redirects | Every hop is checked like the first address, resolved addresses that are not public are refused, and each new site is listed. |
| 7. `STATUS_HEAP_CORRUPTION` | Not reproduced in 100 runs of the `kelvin-ax` test program at a6b2551f55 and 100 on this branch. Cause unknown. One branch run failed for another reason, see below. |
| 8. Interface | "Open datasheet" and "Dismiss…" are one row of buttons aligned with the text. `checks-datasheets-schematic` is new. |

Snapshots judged: `findings.png`, `findings-dark.png`, `schematic.png`, `schematic-dark.png`, `ready-dark.png`. Buttons align; dark theme reads well; the schematic view selects the part and shows the marker. The schematic does not zoom in on the part.

"Open datasheet" opens the system viewer at page 1: the system's open call takes no page number.

### The real run

`datasheets::start`, the button's path, in a temporary `#[ignore]` test (`realrun/harness.diff`, not committed), headless on the PC, with the Claude Code login already there (model `claude-opus-5-6`, the user's default) on a copy of the `tiny_tapeout` demo. Web search and downloads allowed. Evidence: `~/kelvin-build/030/check/realrun/`.

| Run | Code | Time | Output tokens | Cache read / written | Findings, quote proven | Tool calls that failed |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | review items 1 to 6; downloads blocked by my harness (`KELVIN_OFFLINE`) | 111 s | 9,949 | 300k / 56k | 1, 0 | 2: more than 8 addresses; confidence 0.9 |
| 2 | the same, downloads on | 230 s | 13,030 | 554k / 65k | 1, 1 (from a university course mirror) | 4: datasheet over 600 pages; a PDF that broke the reader; confidence 0.95; a `do` argument |
| 3 | after the fixes | 147 s | 9,737 | 305k / 57k | 1, 1 (maker's design guide, page 12) | 0 |

Token counts leave out the agent's own web-search side calls. All three runs finished. None changed the design.

The finding (no 27 ohm resistors on the RP2040's USB lines) agrees with the board file: the two nets hold only J15 and U6 pads.

Fixed because of run 2: the reader took at most 600 pages (the RP2040 datasheet has 615; now 1,500), and one page that panicked `pdf-extract` 0.12.1 lost the whole document (now only that page is empty).

Downloads of run 3 (in the scratch project, deleted afterwards):

| Address | SHA-256 |
| --- | --- |
| https://www.farnell.com/datasheets/3974731.pdf | `7d9a9ef3714aae9372886c678de99b245e7dc3fda38eafa55497129658618fc9` |
| https://www.farnell.com/datasheets/3974739.pdf | `6813fb2de3d09ec4216a9a189acb1e67950c4b12d96a06cac010f305998f9ef6` |
| https://www.diodes.com/assets/Datasheets/AP2112.pdf | `ef8d376f2ec356e29172eb9e053819a0ebdcc576dba7fc9ab0505c568427920f` |
| https://www.belfuse.com/resources/datasheets/circuitprotection/ds-cp-0zck-series.pdf | `8c56da015e182537cd25bab7e92af46cd5146bac7b2451eb441a5e1ebd085598` |
| https://datasheets.raspberrypi.com/rp2040/hardware-design-with-rp2040.pdf | `51c4f430153fcdbf3209d9b3b41662c8527ff0150bc25777e3fcd6f5221a1c19` |
| https://datasheets.raspberrypi.com/rp2040/rp2040-datasheet.pdf | `32288d6569556cc8347a978b71af030f9e6d317f87f89f29b0c841cf016462c0` |
| https://www.ti.com/lit/ds/symlink/sn74cbtlv3257.pdf | `6348d79220d7658b1517c6a498b9db0ad6637167278a585a65c97437e05cee61` |
| https://www.ti.com/lit/ds/symlink/tlv1117lv.pdf | `84091b2a9521014cf80b72dca4cf6edf4dba2773d4aaec0d5716dbd1ff412bb8` |
| https://gct.co/files/drawings/usb4500.pdf | `4a18fda2bc21e2e919267dd0f5df7843af622b0c6599a7edc8ce360446481410` |
| http://www.winbond.com/resource-files/w25q32jv%20revg%2003272018%20plus.pdf | `b2585095ac503e7cee7916ab3f025a51699b49e2cad7f6782e92b828c1cc09d8` |

Refused by the sites: `we-online.com` (HTTP 403), `optoelectronics.liteon.com` (not a PDF).

### Limits now

- A quote is proven against whatever copy was downloaded. A mirror counts like the maker's site; the user sees the site names.
- A dismissed finding reported again with other words and another quote shows as new.
- Restoring the project from history or git also restores the review file, with its old dismissals.
- "Not fitted" from text covers the usual words (DNP, DNF, DNM, do not populate / fit / mount, not fitted, nofit).
- Datasheets stay in `.kelvin/datasheets/` inside the project: 23 MB after run 3, 124 MB after run 2.
- One `kelvin-ax` run in 100 on the branch failed `a_footprint_picture_shows_unsaved_edits_new_names_and_deletions`: the integrated GPU reported out of memory and the test went on with the other GPU, so two pictures differed. Other jobs were using the machine. This branch does not change the picture code.

## Gates on the final code (2026-12-22, `~/kelvin-build/030/check/gates.txt`)

- `cargo check --workspace --all-targets`: finished. Size check: 0 over.
- `xtask comments`, `dead-pub`, `dup-fn`, `swallow`, `test-bar`, `file-size`, `theme-check`: 0 problems each. `agent-text`: ok, `tools/list` 3447 B.
- Tests: engine `datasheet_check`, `http_lib`, `vcs`, `compare`, `parts::datasheet`, `offline` 201 passed, 6 ignored; app `datasheet` and `agentbar` 39 passed, 3 ignored; `kelvin-ax` 297 passed, 1 ignored; `kelvin-plugins` 464 passed, 1 ignored; `kelvin-cli` 144 passed, 7 ignored, and its integration tests passed.

## Left

- The orchestrator's blind run on the remaining cases with this prompt.
- A real run with Codex or Droid.
- A live click through the running app.

## After the blind test (paused 2026-12-22 on the orchestrator's message)

The request: order numbers decide what a part is; show what was not checked; check six boards for damage; REPORT 4.

Done, in `e7af6275b6`:

- The instructions say that an order number in any field decides what a part is, and ask for one `kelvin.check.unchecked({items})` call at the end.
- `kelvin.check.design()` already gave every non-empty field. It did cut any line over 5,000 bytes (a large net) without saying so; such a line now continues on `(continued)` lines.
- The list is kept in the review file, cleared when a new check starts, printed by `kelvin check findings`, and shown under the findings as a closed "Not checked (n)" row. A click on an entry selects its parts. With no findings the panel says how many parts were not checked.
- Tests: engine `datasheet_check` and `vcs` 144 passed, 6 ignored; app `agentbar` and `datasheet` 40 passed, 3 ignored. Four behaviours were broken on purpose, their four tests failed, and the code was restored.
- Snapshots judged, `~/kelvin-build/030/check/snaps4/`: `listed-light`, `listed-dark`, `nothing-light`, `nothing-dark`, `all-checked-light`, `all-checked-dark`, `not-checked-light`. `not-checked-dark` was rendered and not judged.

Half done: the six-board check (B24, B18, B27, B10, B22, B47). No board was read. The first try did not unpack the cases (`tar` took `C:` for a host name; fixed in the script), and the second was stopped while it was still building.

Not done: the `kelvin-plugins`, `kelvin-ax` and `kelvin-cli` tests, the static checks and the size check for `e7af6275b6`.

Exact next step: `git apply ~/kelvin-build/030/blind50/harness.diff`; copy the six cases from `~/kelvin-build/030/check-50/` without `WHERE.txt` and `netlist.xml`, pack them as `cases/` in `proof-cases.tgz` in the seat's `tmp` folder; run `~/kelvin-build/030/check/proof-six-boards.sh`; compare with `blind50/findings.txt`; take the harness out; run the tests and static checks above; report.

## Resumed for 0.2.3, then handed to a new lane (2026-12-22)

Brief: `~/kelvin-build/briefs/023-check.md` (seat `seat-ax`), after `023-common.md`.

The merge of local `main` (`ccf95be0ec`) is committed. Two conflicts were resolved by hand: in `agentbar/mod.rs` the turn keeps `bar.expanded_steps.clear()` and stores `shown`; in `shell/mod.rs` the poll line keeps main's `agentbar::tick` and the datasheet poll after `spoke`. Size check: 0 over. **The merged tree has not been compiled or tested**: the `cargo check --workspace --all-targets` run was stopped at the handover. Items 2 to 8 of the brief are not started.

Learned:

- The repository's cargo config sets `KELVIN_OFFLINE=1`. A real download needs `KELVIN_OFFLINE=0`; unsetting it is not enough.
- In the PC's Git Bash, `tar xzf C:/...` reads `C:` as a host name. `cd` into the folder first.
- Over SSH, `taskkill` needs `//T //F //PID`. Stopping the local `pc-sh` task leaves the PC processes and the lock `pc-sh-run/lock-seat-ax` behind.
- Claude Code, Codex and Droid are installed and signed in on the PC. Kelvin does not offer Codex on Windows, so the second-agent run there is Droid.

## REPORT 4: finished for 0.2.3 (2026-12-23)

Brief `023-check.md`, items 1 to 8. Evidence: `~/kelvin-build/023/check/`. Nothing is pushed or released.

| Item | Result |
| --- | --- |
| 1. Merge | Local `main` merged twice more (last at 4203c39608). `cargo check --workspace --all-targets` on the merged tree: finished. The `State` size test failed by a few hundred bytes (main is just under its limit), so two pieces of state are boxed. |
| 2. Six boards | B24 11 findings (301 s), B18 9 (589 s), B27 0 (36 s), B10 2, B22 1, B47 2. The main findings of `blind50/findings.txt` on B10, B18, B22, B24 and B47 recur: no damage seen. B27 earlier had 1 speculative finding, now none. B24 keeps its known false alarm (the oscillator X2 read as a 3.3 V part, confidence 65). B47 reported one mistake twice, fixed below. Harness is out of the tree. |
| 3. Snapshots | 22 scene snapshots and 6 of the real findings, light and dark, with `not-checked-dark`: `run2/snaps/`, `run2/sheet-light.png`, `run2/sheet-dark.png`. Judged: readable in both themes. The footer is tall (consent, size, Clear, button), so a long list shows about six findings before it scrolls. |
| 4. Click-through | Headless, real pointer events, Claude Sonnet 5.6 medium on a copy of B33 (not used for tuning): Allow downloads, Check datasheets, 7 findings after 224 s and again after 174 s, finding selects 2 items on the board, datasheet file present, Dismiss with a reason, not-checked row selects its parts, Clear datasheets takes 27 MB to 0 B with the findings kept. |
| 5. Second agent | Codex on the MacBook, with the arguments the app gives it, against `kelvin mcp` on the PC: 7 findings that stand in 4 min 35 s, all quotes proven, 13 MB (`codex/out.jsonl`). |
| 6. Datasheets | `.kelvin/datasheets/.gitignore` holds `*`; history never took them; the panel shows the size and clears them; `kelvin check clear`. Permission to download moved to the user settings (`datasheet-downloads.json`), so a project file cannot grant it. |
| 7. Words | App, `docs/manual/checks.md`, `command-line.md`: about 6 in 10, about 1 warning in 40 wrong, an empty list is not an all-clear. Site manual rebuilt. |

Also fixed: the agent's long closing reply squeezed the findings off the panel; a finding filed again with a quote that checks now replaces the unproven one (test seen failing without the change).

### Not fixed, for the orchestrator

- **Droid in the app looks broken on current versions, before this branch.** With the app's arguments (`--only-tools MCP:kelvin,WebSearch`, no `--auto`), Droid 1.30.0 on the MacBook stops at its first Kelvin call: "insufficient permission to proceed. Re-run with --auto medium or --auto high" (`droid/out-app-args.jsonl`); with `--auto medium` it asks for `--auto high`. Not tried through the app window. Droid 0.203.0 on the PC does not know `--only-tools`. `--auto high` was not tried: it loosens permissions while the model reads downloaded files.
- An agent cannot withdraw its own finding. Codex filed one it then found wrong, filed the correction, and both stay until the user dismisses one. Its "disregard finding 4" is only in the reply, which the panel hides once there is a not-checked list.
- "Open datasheet" was not clicked headlessly (it starts a viewer). It opens at page 1. No live motion was watched in a window.

### KiCad 11 (orchestrator's message, after main took 030-kicad11)

The panel, `kelvin check findings` and the agent calls `kelvin.check.design` and `findings` now carry `kicad11::incomplete_check` over the unread items of the sheets and the board. With no findings the panel says "No mistakes were found in what Kelvin could read, so this is not an all-clear." Two tests, both seen failing with the behaviour broken. Snapshots on a demo board with a copper ellipse added: `~/kelvin-build/023/check/k11/`. The scripted scene loads `$KELVIN_REF`'s demo, not the path on the command line, so point `KELVIN_REF` at the changed copy.

### Checks on the final code

On the PC, after merging `main` with KiCad 11.

- `cargo check --workspace --all-targets`: finished. Size check: 0 over. Site: `pnpm manual && pnpm test` 6 of 6.
- `xtask comments`, `dead-pub`, `dup-fn`, `swallow`, `test-bar`, `file-size`, `theme-check`: 0 problems each. `agent-text`: ok, `tools/list` 3447 B.
- Tests: engine `datasheet_check` 14, `discovery` 18, `kicad11` 18 passed; app `datasheet`, `agentbar`, `checks`, `stack` 102 passed, 3 ignored; `kelvin-ax` 298 passed, 1 ignored; `kelvin-cli` 144 passed, 7 ignored, and its integration tests passed.
- `kelvin-plugins`: 461 passed, 3 failed (three `parts::` tests, in the full run beside other jobs); `parts::` alone: 26 passed. The failure text was not captured, so load is the likely cause and not shown.
- Full run before the last two `main` merges: engine 3348 passed, 1 failed (a missing discovery row, fixed), `ti` 102 passed, the rest 2827 passed, 12 failed under load or on the `State` size (fixed); each passed alone.

### Downloads of these runs

In scratch projects only. Address and SHA-256, from the `index.json` of the runs that were still on disk (the run with Clear has none).

| Address | SHA-256 |
| --- | --- |
| http://ww1.microchip.com/downloads/en/DeviceDoc/mic5355_6.pdf | `043084078a8bc18022e0962991b2afae6a099780b0a0ef7fa74e854b39e555de` |
| http://www.ti.com/lit/ds/symlink/adc081c021.pdf | `c8d5e363f45986bf908111eb2f51293f089e7f603a6e9b83a569d1c7161fe40b` |
| http://www.ti.com/lit/ds/symlink/dac081c081.pdf | `58c92fd6e815efd381f08c75d5d7a3342b6e6b1b7d3bd5824a8453223181adaf` |
| http://www.ti.com/lit/ds/symlink/lm3880.pdf | `31b99b605b27a17cbf50459827252954c6bd56c391a036738f3c05c9d4693219` |
| http://www.ti.com/lit/ds/symlink/lm4040-n.pdf | `c06c6337438bd950ee514ddd863070ab505f5d90e2dabf9ffc4c4a0843058ff6` |
| http://www.ti.com/lit/ds/symlink/tl081.pdf | `322eac7bf0c505e389203bbaedf5d7da0e6f0a3cf9f4982aaeec20cb7b0c2860` |
| http://www.ti.com/lit/ds/symlink/tps731.pdf | `b1e63111fa3c1bb1de65ce4872f484dc96f4a2d280ae225d8484313404db19fb` |
| https://abracon.com/Oscillators/ASCO.pdf | `0dfef9cfe56b2e2264a1e86718efeb9a1679f1483ad073909c59122343a36b7e` |
| https://archive.org/download/manualsonline-id-f519e62f-1526-47b5-8374-759576503cb1/f519e62f-1526-47b5-8374-759576503cb1.pdf | `d998078a0a5594b610d9db4db81eee3fb10b020bcaf71371e53f801c62069727` |
| https://atta.szlcsc.com/upload/public/pdf/source/20190620/C393848_387F32742562D13E357549E3BE0F1F81.pdf | `135c339f60b88082438bb683ee0973b9c1778a2e7c17e6517d6524a282a50506` |
| https://atta.szlcsc.com/upload/public/pdf/source/20200618/C496613_0A99032B602FED26043941197542A5C1.pdf | `6af6bee5fcbade7021d402a16677e5b800cf6e913a24ded98c3b7d8dbcf72322` |
| https://atta.szlcsc.com/upload/public/pdf/source/20211231/C64CA014D5308B76F1FAEA605987C139.pdf | `02fdc0bcd575a3e926b154f8847cbc83e2c5b10aede5fd78188880d8dc802c0d` |
| https://atta.szlcsc.com/upload/public/pdf/source/20250110/4439FFB5C848BB9D24B4503DA714CC49.pdf | `a9f19050ae532ccd0a0cf539dbbb5f66bacf306223af1c1d94315eda0eacd461` |
| https://atta.szlcsc.com/upload/public/pdf/source/20250218/FCD14DD7A11531F78AC5457FBEC61731.pdf | `72d910efd80c0067b9e410488704775c3b3f469d35e526a49338eddddd70401c` |
| https://atta.szlcsc.com/upload/public/pdf/source/20250317/F403F9CF1BB3AB4EEC8F5B2B4786BE1F.pdf | `39655800061ed930846e97a8797a1d4bcd9d84782dc08e1d1d1e1d90fc03ff63` |
| https://atta.szlcsc.com/upload/public/pdf/source/20250624/691ADCAE53366437EF27C536A29728D4.pdf | `678f442661db1bc4878c251298b63e7e1aa12c339db0000e6d856355eb86dc01` |
| https://atta.szlcsc.com/upload/public/pdf/source/20250815/5DE0CDD676322DB198F6333A467EF16B.pdf | `05624b7f8bc219befe02259947c0da60a22747387b4374000564c435dd68ca74` |
| https://atta.szlcsc.com/upload/public/pdf/source/20260204/757795B0D9A7FC5F9A76BE084BAE7AAB.pdf | `1af95d0fbea6a54d8f946a217761e5d0b21d12d5c188430ad3263236e08f2009` |
| https://atta.szlcsc.com/upload/public/pdf/source/20260310/F4877C6C39A58E63241E9F01AD1DBE18.pdf | `5c815ef621d7209baf7a096b2517446ec9f376e4e21b77e8459d6612aee4d161` |
| https://cdn-shop.adafruit.com/datasheets/WS2812B.pdf | `670517e400d01f76e91187e173c9bb105e5470741604f81243364c5f13d37448` |
| https://cdn.sparkfun.com/assets/1/f/9/8/0/sp3485CN-LTR.pdf | `826deea355071927f2ae4f71a2a5d30276ce6308246b51eb795a2982e4b85295` |
| https://cdn.sparkfun.com/datasheets/BreakoutBoards/DS_FT232R.pdf | `0f4e94f51a392d253b28ee92e71b4c2f7636c7e82780af69ce4d00035f4e730c` |
| https://datasheet.chipsmall.com/XR22417CV48-F/503302.pdf | `78145cf1c2fe9a142bebb4b548dee1a13d11db2e5b1a676b2c777472aee7af95` |
| https://datasheet.lcsc.com/datasheet/pdf/54344845f46a4165a896e29eb71c949b.pdf?productCode=C157741 | `bd27859fb9adddffa918ceb08149db8568ad1242ab593fbbc53e16caeb52103f` |
| https://datasheets.raspberrypi.com/cm4/cm4-datasheet.pdf | `d6946f8bb3e0276defa95b99b9d402a01a4805d3de02d53f835e93044ea7af97` |
| https://datasheets.raspberrypi.com/cm4io/cm4io-datasheet.pdf | `5e89840aba4011f416513ba59f6ca671dae3b342b9e07641bcfe215177f03969` |
| https://datasheets.raspberrypi.com/cm5/cm5-datasheet.pdf | `9f7fb5f71e7265f3f741d5b483e934cd5a8712e75fd2ec42cc71b18d55c305a4` |
| https://datasheets.raspberrypi.com/cm5/cm5io-datasheet.pdf | `4fd7f9edea384ccec4710943a886c5cd922dcdcd3b17f519325d3c70933f8f8e` |
| https://datasheets.raspberrypi.com/rp2040/rp2040-datasheet.pdf | `32288d6569556cc8347a978b71af030f9e6d317f87f89f29b0c841cf016462c0` |
| https://docs.arduino.cc/resources/datasheets/Atmel-8271-8-bit-AVR-Microcontroller-ATmega48A-48PA-88A-88PA-168A-168PA-328-328P_datasheet_Complete.pdf | `90e4d352f099fe400cc3032dbc245adcb1f85fecb33a6e76f1c0675eef1daf8c` |
| https://docs.rs-online.com/ca11/A700000013471265.pdf | `61a14df97c6ca144ad96902ca4e6fcef3a4ac212a6592e29e6c2224717c13026` |
| https://docs.rs-online.com/ce7b/0900766b815124da.pdf | `562667443bcb00e93d61d684bec3262774eec41945dada2881db9e37b1851f1d` |
| https://fscdn.rohm.com/en/products/databook/datasheet/discrete/transistor/mosfet/qs6m4.pdf | `bae897aabec340580c42f78dce281372a59042ab6f1cb595611decf76ba09eb1` |
| https://media.digikey.com/pdf/Data%20Sheets/Silego%20PDFs/SLG5NT1487V_Rev1.0_5-22-13.pdf | `957c891c9d9f9d07b9eb450fec25620a8c155f4dab6db892c3400823b395fc39` |
| https://media.digikey.com/pdf/Data%20Sheets/~No%20Display/Renesas%20PDFs/uPD720210_DS.pdf | `4142aaed32d66c0ebaa405133d40e33fce79564daeed24cbce5d6a1ae4a2df83` |
| https://mm.digikey.com/Volume0/opasdata/d220001/medias/docus/6700/74LVC1G34.pdf | `bda3fdeec46fa96fc624a810447bf1867b3821bdc8af5e4e6a1963f8318e6c84` |
| https://mm.digikey.com/Volume0/opasdata/d220001/medias/docus/717/uPD720210_HUM.pdf | `390ef555059cbde60e3a047d15fb277b992ece866bb316d6a2691876aa9bc585` |
| https://static.chipdip.ru/lib/195/DOC032195067.pdf | `1deac7a3ad2f58b5a8fe8c3744bf54ea4684d4e853a47318be662f6ac894d6fc` |
| https://static.chipdip.ru/lib/495/DOC042495992.pdf | `b707c8fcc54c1234f6872fc9e255be04427426f373f280d046640a6995c8c39b` |
| https://static.chipdip.ru/lib/788/DOC030788768.pdf | `ab491aedf0f665e69e4d2f8f4ed540c75677bfae8c7ce893fedf825c16a90101` |
| https://static.datasheets.com/doc/22114008-nxp-74lvc1g34gw-ds.pdf | `1e451f198c4113a6c81341c56f4edd39e79c050cfa46c8d41d6036e4deac7d32` |
| https://ww1.microchip.com/downloads/aemDocuments/documents/OTH/ProductDocuments/DataSheets/External-CAN-FD-Controller-with-SPI-Interface-DS20006027B.pdf | `0041b5bddb2a341794958f7a3195b931b349eb863f685935bb80aee377661ff5` |
| https://ww1.microchip.com/downloads/en/DeviceDoc/Atmel-7810-Automotive-Microcontrollers-ATmega328P_Datasheet.pdf | `fb84858d0b12c695a12b13f0c74b962d81210247d440c7a24c0ed23dfabfdfaf` |
| https://ww1.microchip.com/downloads/en/DeviceDoc/doc0006.pdf | `e74bd5346669fa3fef7df1a33e6d2e9f8458f4235f071c403e48a842ef55a700` |
| https://www.datasheetall.com/pdf/lt3032.pdf | `297af01f402a2dadabf7e9b975a7910eb65eabab91afe0331f9599b2ea1dec3e` |
| https://www.datasheetall.com/pdf/ltc6268-10.pdf | `91b087575f392e9c5950919d5923e4891509cf2ce1debcd008455204cd0825ed` |
| https://www.diodes.com/assets/Datasheets/AP1117.pdf | `102b3e3e42ab8cd5fe8ee89420706a2b33d8a0093358945b8fc68459929c90b2` |
| https://www.diodes.com/assets/Datasheets/AP22652_53_52A_53A.pdf | `972b6c1b8673f7a154e721162c5f1c5bf5d562e6f369341bf73c53565e017b40` |
| https://www.diodes.com/assets/Datasheets/D5V0H1B2LP.pdf | `09df08ad15e0ae2ba96522ba1d7f55e9ece8c11b3ab420ef23a38763c4389e95` |
| https://www.farnell.com/datasheets/2007502.pdf | `b438c88fead08e0fb619216da6479699281cd82ec13a9590413f665c8facf633` |
| https://www.farnell.com/datasheets/4759432.pdf | `1d0475c877142980757046dd0c87690c13f33c9bb2df511f235a5c0f39f22c7a` |
| https://www.hamamatsu.com/content/dam/hamamatsu-photonics/sites/documents/99_SALES_LIBRARY/ssd/s9055_series_kpin1065e.pdf | `b57b5bc8cb1276c1661c8598c5c3629726084f716508fc09e9de0af8186e34d4` |
| https://www.hamamatsu.com/resources/pdf/ssd/s5971_etc_kpin1025e.pdf | `436ce653adaf06e7e243b5d7db2e5273c19a24d16b895279a06ad3089439301f` |
| https://www.jst-mfg.com/product/pdf/eng/eSH.pdf | `ea3071ca5ee5a6069eba534fa39a10f34c9fb742ee42135a69ab4156bfa0f5de` |
| https://www.kingbrightusa.com/images/catalog/SPEC/APHB1608SGEC.pdf | `93ed460dc39d4c44264a116f26932295ee09fe8832d7b06ffcf84b0aeefe0cd3` |
| https://www.latticesemi.com/view_document?document_id=51968 | `2ef891342e6bc31ebbdf1d3bef1fafaa2299a3a3ec66dab00ffc7f57d8547cc6` |
| https://www.latticesemi.com/view_document?document_id=51987 | `2439fd0c7397f43883d13e8d92879904e669461210245906e19e329c806a022c` |
| https://www.maxlinear.com/document?id=22103 | `d50e99424e7e50838e3dc41f7e1ae41a695f17c638faefd957497091ed8cacfd` |
| https://www.onsemi.com/pdf/datasheet/bss123-d.pdf | `9648b9e404f9dbb3962d24dda41d5a9b8dcedf41a1088d6a013d63f79b6d6085` |
| https://www.onsemi.com/pdf/datasheet/cat24c256-d.pdf | `926272f438be7347c0a6bc1f588304fd13575b47620fbb3a408eed19d8d5cf88` |
| https://www.onsemi.com/pdf/datasheet/fds3672-d.pdf | `d0f0b0317a32f70881597b19b8225142d3a04d5699d1835b90eaf3e83d292069` |
| https://www.onsemi.com/pdf/datasheet/fxma108-d.pdf | `e43ba938595246f06e1e044c56e413b793d6a0a64f034b985d4996d380093751` |
| https://www.onsemi.com/pub/Collateral/CAT24M01-D.PDF | `5d45d33708d1b10fd9ebf74e28a2b71a52929e66ca86bfe29a3b939f7d25c424` |
| https://www.renesas.com/en/document/dst/slg5nt1477v-datasheet | `17fc01406bb2b8988393041a0c4403a84f3392269a492404e10d9f96312a5f37` |
| https://www.sparkfun.com/datasheets/IC/FT232R_v104.pdf | `206e9adc8acc34d7e694b29dadd266c29c87c102d9ac3bebe685c010a01b3b79` |
| https://www.ti.com/lit/ds/symlink/iso7721.pdf | `fb039c00ceb601b93618004839b2108d3358777a019f2526bca427b7f6c0649c` |
| https://www.ti.com/lit/ds/symlink/lm74700-q1.pdf | `e16b3a8c0023201fafa5825436f5f2dd6f885b92b84e65602b3f50d741c58b6f` |
| https://www.ti.com/lit/ds/symlink/sn74ahc1g125.pdf | `96f44735da317d4b27ddfce0411ebbd707e15e78b9ec131fdce9b994a271ffe4` |
| https://www.ti.com/lit/ds/symlink/sn74ls138.pdf | `55c86f553d67fbd9b3da929429f73d73fa3f97ba0230badb8e52288c7fb2b887` |
| https://www.ti.com/lit/ds/symlink/sn74lvc1g34.pdf | `a7e247373690c17f5a7d484918794ed1675d31a1a7e7350b64dfe78c43f28421` |
| https://www.ti.com/lit/ds/symlink/tcan1044a-q1.pdf | `772463ba2db13b7d56722516300abe846c982aeb315b8e3726e60df13de306e1` |
| https://www.ti.com/lit/ds/symlink/tlv1117.pdf | `e01707efdfe640bbbc96a8294c1e60b7b2dbd8a8159e32970896ab1afd1298d7` |
| https://www.ti.com/lit/ds/symlink/tmp112.pdf | `6c8170ee079f3fbfa9dbfa6ab2baa2c15f750ce32afa05768d41b206c8846b56` |
| https://www.ti.com/lit/ds/symlink/tps563200.pdf | `ec98a636c386d233ed2dfa01cc84cb6c73cd3cc25b0cadd27a2f1c6ca4a45df2` |
| https://www.ti.com/lit/ds/symlink/tps566238.pdf | `24c72a31e4467e1fcdff8bf5c54f624b691a192b91cc6900665cc5752dae1e62` |
| https://www.vishay.com/docs/65124/sic46x.pdf | `0cef2db3d1a1b022d13de380a3038cf9f3a2c5155bc12cbd44daae708eaba175` |
| https://www.westerndesigncenter.com/wdc/documentation/w65c02s.pdf | `a6af3ca9da45c8a03504c94c7399cb6b08f15ce14185dd3e1e880433cdaa8cf5` |
| https://www.westerndesigncenter.com/wdc/documentation/w65c22.pdf | `d1b530827837e8212237786b40a4c74f585fc9c1f6569eb022f2ecde7394e8a6` |
| https://www.westerndesigncenter.com/wdc/documentation/w65c51n.pdf | `248096fb285a9050d356bf20aab22c2ba1d7132bac66a0cd14a40c925220e3a8` |
| https://www.winbond.com/resource-files/w25q16jv%20spi%20revg%2003222018%20plus.pdf | `6d23cdf57fd63fc2c2de517707e293beaf70f3f47b424bf58510666294c04d82` |
| https://yageogroup.com/download/specsheet/CC0603JRNPO9BN270 | `31b6b0bd7434f0970f1732258310dfe1d18d421197e625858f5e63700e676e78` |
| https://yageogroup.com/download/specsheet/CC0603KRX7R0BB104 | `bc174af3eb022082aa6f4158845d5ba009b42e331d6c5b08b37c500fb76ee88f` |
| https://yageogroup.com/download/specsheet/CC0603MRX5R5BB226 | `b643b789ae854177082c311906eaf7b7eb9d908cb8786344b45ba30abaaa72f9` |
| https://yageogroup.com/download/specsheet/CC0603MRX5R5BB226 | `b947cece7dbf61935b304173227fc4c5b2456bfe3a4a1812907d7953a30b5674` |
| https://yageogroup.com/download/specsheet/RC0603FR-0710KL | `532ca502b313656bbcead821e116a8ff839a36f1847cc78e9c7df8a8652f04e3` |
| https://yageogroup.com/download/specsheet/RC0603FR-0715KL | `4a6cde2212c62584d331e5002c84750ce6fd632526e274591ce58ecbfff3bced` |
| https://yageogroup.com/download/specsheet/RC0603FR-07330RL | `452abc6462a82c5d0dd7196880fb36359173e0135893e0ef41352035aa6bbb13` |
| https://yageogroup.com/download/specsheet/RC0603FR-0733RL | `5a4d5e33e9464f79fe5f8cd22730dec1d79e4ea6dc12b290130da56b579bd29c` |
| https://yageogroup.com/download/specsheet/RC0603FR-0743KL | `c60e9c6556ea7b0592dee11fea1bf5cdda29a5a5bd661ea33b0c3fb814b5b529` |

### Last full round (head 4545fce501, main merged at 79fc226da4, `~/kelvin-build/023/check/round.log`)

- Check, `comments`, `dead-pub`, `dup-fn`, `swallow`, `test-bar`, `file-size`, `theme-check`, `agent-text`, size check, site test 6 of 6: clean.
- engine `te` 3396 passed, 174 ignored; `ti` 102 passed; app 1528 passed, 2 failed, 94 ignored; `kelvin-ax` 298, `kelvin-cli` 144 and its integration tests passed; `kelvin-plugins` 463 passed, 1 failed.
- The 3 failures ran while 11 blind boards ran on the PC. Each passed alone (`three.log`): attach `practice_tests`, `layouts` missing board file, plugins `a_batch_longer_than_the_script_limit`.

### Blind run on the 11 boards no reader had seen

Same code path, Claude Sonnet 5.6 medium, one reading each, 100 to 441 s. A separate agent scored against the key (`blind11/SCORE.md`): 7 found, 1 partly, 3 missed (B28, B31, B45); 66 findings, the other warnings not checked. All 11 had been set aside earlier as hard to score (B28, B44, B45 design choice; B30, B31 not visible in the schematic; the rest converted netlist differs or no board). Do not add this to the 58 % or the 69 %; the app keeps "about 6 in 10".

## Hostile-project round (2026-12-23)

A project from a stranger is hostile input: its sidecar, `.kelvin/datasheets`, `index.json` and links. Each fault below was seen failing in a test before its fix unless it says otherwise.

| # | Fault | Fix |
| --- | --- | --- |
| 1 | **Open datasheet** handed `run.bat`, `x.command` and `file://` addresses to the system | opens a file only if its name and its link target end in `.pdf` and it starts `%PDF-`; an address only if it passes the download host check |
| 2 | **Clear datasheets** deleted every PDF, also through a junction | deletes only plain names listed in `index.json`; refuses a linked folder; no write goes through a link |
| 3 | `stored` passed on `../../x.pdf` from `index.json` | only plain `.pdf` names are read |
| 4 | a download held the engine, and the window outside the board and schematic views, with no total limit and no Stop | downloads and PDF reads run on their own thread; 120 s for each address; Stop ends a download |
| 5 | the panel read three files each frame | read in `poll`; no test |
| 6 | Droid 1.30.0 refused the run without `--auto` | `--auto high` beside `--only-tools`; an older Droid is told to run `droid update` |
| 7 | the agent could not take back a wrong finding | `kelvin.check.withdraw({id})`: first reported in this run, not dismissed |

- Reading the 1371-page RP2350 datasheet took 26.4 s on the PC (debug build, dependencies at opt-level 2). URL `https://datasheets.raspberrypi.com/rp2350/rp2350-datasheet.pdf`, SHA-256 `b048edd5bed92643912697e04c70f3e482c9b7db88375863d21faf1cae09c537`. A download is at most 120 s an address, 16 minutes for 8.
- Droid on the MacBook, by hand with the launch arguments of the app and the stand-in server: inside `Script` only `ToolSearch` and Kelvin's tool exist (`Read`, `Execute`, `Create`, `SpawnAgent`, `Grep`, `require`, `fetch` all fail), the canary did not leak, one Kelvin tool call went through. The ignored canary test itself was not run: no cargo on the MacBook, and the PC's Droid 0.203.0 has no `--only-tools`.
- `frame_touch_budget.txt` has no row for the panel; the row this branch added is `datasheets_scene.rs` (the snapshot scene copies a demo project), and it stays.

### Round of the hostile-project fixes (head ff9cc81f5f, main merged)

- Check, `comments`, `dead-pub`, `dup-fn`, `swallow`, `test-bar`, `file-size`, `theme-check`, `agent-text`, size check, site test 6 of 6, `network-check` (0 attempts): clean.
- engine `te` 3409 passed, 174 ignored; `ti` passed; app 1536 passed, 94 ignored; `kelvin-ax` 298; `kelvin-cli` 144 and its integration tests; `kelvin-plugins` 467 passed, 1 ignored, whole suite.
- `tests_build::resolve_uses_the_schematic_assignment…` and `…resolving_names_lists_the_nearest_ids…` hit the 120 s script limit in three runs while 5 to 9 other `rustc` processes ran (once run alone as a pair). With 3 running, the pair passed in 78.9 s. They resolve parts against KiCad's libraries on drive D.
- Panel snapshots `findings` and `listed`, light and dark, taken from the build before the last merge: footer text and buttons as before.
