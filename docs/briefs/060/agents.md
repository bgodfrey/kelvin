# Lane agents (box `kelvin-a60`)

Agent mode must support a product of several boards as a normal thing, not as an extra. Read `docs/progress/041-agent-mode.md`, `crates/ax/src/crew/`, `crates/ax/src/bots.rs`, `crates/plugins/src/enclosure/script.rs` (the pattern for an API with slow work and files) and `crates/plugins/kelvin.d.ts`. Load the skill `writing-for-agents` for every text that an agent reads: every token there is paid on every run.

**Script API** `kelvin.assembly`: read (short, only what is asked: boards, connectors with pins and nets, links, things), change (one call with a patch: add, move, link, unlink, thing, opening; returns the findings that the change caused or cleared), check (wiring, fit and changes, filterable), trace (one net or pin end to end), and parts list. Few functions, compact rows, full type text with one example each. All changes go through the same engine functions as the app. A change is a proposal like any other edit where the person reviews.

**Commands** `kelvin assembly check|trace|bom|picture FILE`, with `--json` and a non-zero exit code when there is an error, for CI. `view assembly` gives the agent a picture; let it hide the lid and mark findings. MCP sessions work with an open assembly as with an open project.

**Agent mode.** Today a job gets a private copy of one project and gives back a change to that project (`crew/copy.rs`, `delivery.rs`, `make.rs`, `task_merge`).
- A chat can be about an assembly. Its job gets a private copy of the assembly and of every linked board project with relative paths that still work, and delivers all of it as one result: per board the usual three-way merge, for the assembly file its own. Either everything lands or nothing. If the person changed a board meanwhile, the existing clash choices apply for that board.
- Chief can give one board to one Layout or Schematic helper and another board to another at the same time, and check the whole before handing over. When someone asks for a product with two boards from nothing, Chief can make both projects and the assembly.
- Add an interface note to the plan: the connector and pin map between two boards is decided once, as data, before two helpers design against it, and the check compares the boards with it.
- **The Reviewer gate.** Before the Reviewer accepts, Kelvin itself rechecks the assembly on the final boards. With an error, or a board changed since the last check, acceptance is refused with the findings. Unchecked items are handed to the person by name. Accepting writes `accepted`. This is code, not a sentence in a prompt.
- Case gets the assembly: a case around all boards (the snap lane extends `kelvin.case` for it).
- A reply can show the assembly: a `kelvin-view` line `assembly`, drawn with the app lane's view. The finished sheet lists the boards, the checks and what was not checked.
- Access levels hold for every linked project. A linked path may not lead a job to files that the person did not give it: resolve links, refuse surprises, and say which.

**Prove it** with the crew test harness and replayed provider messages as earlier work did. One real run with a signed-in model is worth more than ten replays, but it needs the owner's yes: do not start one, write the exact command for it. Show: two helpers on two boards at once, one delivery; a clash on one board; a refused acceptance and an accepted one after repair; a link that tries to leave the allowed folders.
Until the wiring lane lands, build on the empty functions and `tools/assembly/example` when it appears.
