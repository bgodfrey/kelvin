# Agent text changes

One line per pin of `xtask/checks/agent-text-hash.txt`: the new hash, then the reason for the text change. `cargo xtask agent-text` fails while the pinned hash has no line here.

- 87237c958cb6a06e251a5bc80572f11d22a14e05f9ec6d0cfb687367fea24dc3: initial pin (A9c), on the text as served at v02 051e6bb96 (after A2a, S-1 batch 1 and A-2 batch 3); no text changed by this pin.
- c6875dd0daf2f7be5f1ccbe7764d47d9570b6a938c72924e3b6ff0c819f942bc: A-2 batch 4: render takes marks, save, show and save_size (A3d); the do instructions of the ten-tool list cut to fit its cap; do, open and render descriptions shortened to stay under the pinned ceilings; the file-export, `plan` and plugin sentences reworded, same meaning.
- 1b6940d71c57552e94e31f56b5f9fb10c695237155e86c98a0bb263c6fa57f91: A8b: the do schema gains a bare `key` string (24 B, no description); instructions unchanged.
- 0637e6c437f44585477c8d28e60f82f6696254abdd13e9fc251e9d3a33a03d18: A3c step 5: the search limit default in the schema text is 5, not 8 (same byte count); the find schema is not in the default tools/list, so its new kinds and filters do not move the pinned sizes.
- 9542688aa8cc9fab1a7aaf428c44da54502b02ba4338ca612cf1395ba545ca7a: A-2 batch 6 (A3c with A8b): the search limit default in the tool list reads 5, not 8, on top of the A8b `key` field; sizes unchanged (4464 / 3850 B).
- a62b82264a911d1645a1c657a943676372be6ea825a1792e1cfa842aedb935a1: A-3 batch 1 (A6e, A7b), on top of A8b: do takes `checkpoint` and undo "all" or "to:NAME"; render takes `changes`; render, save and do text shortened to pay for them.
- a2a58f320c9a3324a7bb5399c8896094b251911cf60b1ecfd67e4275d93fe87a: A-3 batch 1 on top of A-2 batch 6: the text of both together (the line above and the A3c lines); 4470 / 3851 B, no new wording.
- a2a58f320c9a3324a7bb5399c8896094b251911cf60b1ecfd67e4275d93fe87a: A4a: tools/list gains title and diff-only annotations for the four default tools (4464 to 4470 B, ceiling 4514 kept); open, do, render and search descriptions and schema texts shortened to fit.
- c68add05d5daadff758fc7eaefc952771faaa7b622553a9bea1188668639bb0a: A-2 batch 8 (A4a): tool titles and annotations added, descriptions shortened to stay under the ceilings; `open` no longer says its call is only for the digest (4458 / 3850 B).
- e8bd65da5e5547f7ca175ee94f71b9b6aee8e1655dcec8dda040de8205a45aec: A-2 batch 8 on top of A-3 batch 1: the A4a titles, annotations and shorter wording on A-3's text; `do` no longer repeats what `create` does (the argument says it), and the fab sentence is shorter (4431 / 3851 B).
- d530846f277755c7118304938b6e14009895a014d80b09e883446945b7b7519c: A4b: do takes `limit`, `wait`, `job`, `stop`, `discard` and `recover` (names and types only); the 3D render, board-layer and plugin sentences of do shortened to pay for them (4388 / 3851 B).
- f24521a01b12df0cc5eb8cbe5e9c87f788f2c0b23d27498bae104132953816b0: A8c: find, check and search take `from` and say `next_from`; do takes `from` with `job: "r1"` to page a kept script result (names and types only in the schemas; 4440 / 3876 B).
- 631df14d1cb8cb86059c98c421ade5b419456524a04aec66b1f71a498a8d3374: A5: always-on text replaced (instructions 3876 to 2478 B; open/do/render/search descriptions rewritten, reference detail behind search); caps lowered to tools/list 4500 B and sum 7000 B (4481 / 2478 B).
- 73beb38418bac75726cceee826f8424e6b378fac13e965923a244e6b6aaa5b74: A5 review: the instructions name `undo` "all" and "to:NAME" and `checkpoint` again, paid for by shorter words elsewhere in them; `render` and `search` descriptions cut to keep the legacy ten-tool surface within 6900 B (4370 / 2499 B).
- cbda7ff9cd0e0d4788e084b1e67bcfd0b61255b4d7c53dc1dc0fb73021ffcdda: A9a: render takes `finding` (a review finding id); the check description drops its scoped-cap numbers and find drops its filter-refusal sentence to pay for it (4398 / 2499 B).
- 8eeb1d0827741e6087e984a9f9eeb9d581697e685d4e1820e04b8a556735b189: A6c on top of A9a: render takes view 3d, footprint and symbol, with side, layers and of (names and types only); the legacy ten's tool text and the render description shortened to pay for them; `marks` and `save` are said by their own fields.
- 95f55b2f16aef4be614920ae1beaa81ae72bcc2698828490100df65024e6f29e A7d adds optional `do.why` for the activity line and shortens the `open` and `do` descriptions to keep tools/list at 4432 B and instructions at 2499 B.
- d2d3c40ccd59991fa0e2e8d6f943e6c7ce0e67f2a60f2e3fadb76ad034908021: Explain how to find complete examples and choose a project path, clarify units, and state that narrowing verification never bypasses save checks.
- 9757c3b09baa3a15b0f10cb968b1fd2e7af692555469a93cc78e2c4bbfbd33be Names the save confirmation, millimetre fields, job limits and the skill for new designs. The instructions use 25 fewer bytes.
- 3fcd5aca4725cccbf388a89c42c401d7270237691d065ae810fbcd5f10399438 gives agents exact search results, scoped identities, safe draft loading, rule approval, continuation and checked package delivery. The tool list uses 4,299 bytes and instructions use 2,473.
- dc9ba86fdc0ba8c71ba9d5ed9ce4f96512bdfdca6edbceee8e9a142b58a80c3c covers atomic setup with explicit list replacement, exact approvals, raw netlist simulation and route continuation. The four tools use 4,320 bytes and the instructions use 1,985.

- 0ce6e9c0bb1f5b81cf4f4ba9c8ce83eb90d0bb7d42907cb78bf792cf0eb8b2b5 records the linked part command, front-to-back stackup sizes and route summary in the installed guidance. The tool list stays at 4,320 bytes and startup instructions fall to 1,902 bytes.
- 687d2d0d00bdd55ae7ac9401cbf43343235df17c4681bdaf91ca6a18408870fe: Expose a standalone setup patch in do and point agents to package creation and impedance targets. The two byte ceilings stay unchanged.
- 61d75cae760fea171adef51fae71fca02df885fc443643435f1694b564be7746 adds flat delivery and BOM columns to the tool schema and points agents to pad fanout and checked copper alternatives.

- b66a2af45350340d669a05f15570bc33986f3fe35bf57eb7ddc24750dc1c3ef4 splits the installed guide into a short entry and task examples. It covers design review, compact fabrication checks, selecting evidence from a saved reply, document lookup and board sides. The text scanner checks both guide files.

- 6c38af1e837460f89fb23e5f457a6e678aed0f46aa7ac38930c094ae7c1016a1 shortens the four tool descriptions and startup instructions. It points to read-only fabrication checks, brief circuit measurements and fresh zone fills. The combined budget drops from 7,000 to 4,700 bytes.

- 264622b2c84f0b871be2c6e6c7bddf64a1c2912f945fe279d0f9d69b6da041a7 adds ordered lists of JSON pointers to saved results and shortens the startup instructions.

- 71f35c56d64d1ae9a13e0366afb219914ab463b7dc705c73d3fce35b2a8976e2 shows how to select a field from every array row in a saved result. The new example shortens the tool list by two bytes.

- fec02258ee9ee6ade841c49a3dab6636dc3b6aef94a60d27403e9ad3cf7ef547 lets scripts reuse a prior result and shows how to trace net endpoints. The tool list and instructions together take 4,412 bytes.

- 32245ecada388107b9a6b2dca98282bc6d560dd6f8eca209229e987919ce456a documents field selection on the first script call as well as on saved results. The tool list and instructions together take 4,420 bytes.

- d28d2811e7ae3f8dd56bf769069b0b1f9f8338bdb69a7d98783ab564db9792b5 separates reload, job cancellation and copper removal, names the limits on waits and documents refusal before overwriting a picture. The default tool list uses 3,770 bytes and the instructions use 707 bytes.

- a3650513ea478138b37af61af2d3de6d0f38be71e8d9f9183d970cab6b8b7453 adds an optional picture to edit replies, shows a compact fabrication check and accepts positive wait values capped at 300 seconds. The default tool list uses 3,793 bytes and the instructions use 762 bytes.

- 0360ad026c813128d51d245fedac7232b43ba7c5f0d22edee6e5f1005ad603ff directs agents to standalone setup, pours, label alternatives, paired library previews and checked plugin saves. The default tool list uses 3,785 bytes and the instructions use 869 bytes.

- ab2786bb3236f93487b5d1c8e2c06edbee42ccf935bb7fd93971683e21522cbe shows the initial standalone access level and explains how explicit time limits affect the wait. The tool list uses 3,788 bytes and the instructions use 893 bytes.
- aeb0645a696bf9d6c5de55f3884ef5e652811c23c85bc7f77fa33194fcecb07f introduces the combined build and save with export in 890 bytes of instructions. The four tools still use 3,788 bytes.

- da8dcffeef874ffb6aa54c4503695b5b9c13069bab7884db939bcf128e9a864e: Include a focused image with reads and edits. Keep board and schematic targets distinct.

- af2ce6b57ddc95ee5d4e212b0f4bb7a975fd5c6bcca86284c45fcaf318b84086: Add schematic wire discovery, the checked build example and the pin-one mark option.

- a027d40f594b531c4b8276c84470d2f7c2460c000229b2d4d85f40f2c586ec04 serves task guides through search and shows how to open a folder or create a project in one call.

- ff2d37a4c60fa09f196c4a275748e4cf1d29a9e78e811f3d773565b5a4ba0471 gives a new design the placement and routing arguments together, shows manual pad coordinates for a linked part, and points fabrication checks to the project folder. The four tools and instructions total 4,679 bytes.

- 0112f82c7fe767afd1a7ef4e9f05974c3dcf449b7aa4deaa6ff93891d900ee87 shows how to include pad nets in a review, request structured SPICE readings and distinguish an explicit wait from the default.

- e8cc53464f71b904b43e6e5e6cb1b4c893200d423db51cc85551d85c76a62263 adds render look "text", a text-only view of the parts, their pads by side and the free space, and shortens three schema descriptions so that tools/list stays at 3797 bytes.
- 4351c892ef5ffff8242d1ce8a49c4fa35da0b217ac821802ff43a258266ead8e opens the instructions with who places, routes, checks and delivers, tells an agent never to script pcbnew or type tracks, and names board.autoplace_offboard and board.autoroute inside the 247 characters that Codex shows before it loads a tool; the layout paragraph and the `do` description show a whole layout as one dsl call; `do` takes board lines in a dsl argument, is marked non-destructive and closed-world, and `render` says that look:"text" answers in text. Instructions use 1,206 bytes and the four tools 3,424.

- b1fec77e7e6183c63a2e4b12b3c76bd972e68291c087a3d36dd9699cf983e3a1 is the merge of the two pins above: the attach-text surface with the shorter `open` focus wording of attach-live; tools/list 3,422 bytes.

- a9d08bba78f0020f96d41f92bb656cb2140bb93bfc78d4f35f292651bcc25d55 lets `render` take look:"grid" beside look:"text": the description says look:"grid" is a free space map as text and the schema enum gains "grid"; tools/list 3,440 bytes, instructions unchanged at 1,206.

- 7747652872e17d8141c546d64fc3379ea1c0a9e2a19d3a1eed58751ed93ffdee is the merge of the render look:"grid" pin above with `kelvin.patch`: the instructions show `kelvin.patch` with an example in place of the single-move example, so that many edits take one call and no search, and `do` names `if_revision` among its arguments. The wait wording, "default: limit, clamped 45–300", is five bytes shorter so that tools/list stays at 3,448 bytes; the instructions use 1,236.

- 4d7f98b2db93684a15c676cc46aadf092123917df0b83cbe793eea97faf315dc is the merge of the `kelvin.patch` pin above with the dsl layout line: the instructions show an existing board laid out in one dsl call (decouple, thermal=auto, converge) and `open {format:"dsl"}`, `open` gains the `format` argument, and four `do` phrases are tightened (parity, deliver, verify, the Gerber check) to fit; tools/list 3,447 bytes, instructions 1,238, always-on 4,685.

- 685ffa839279294a5239771abc4e97abdb94a7abcb06b49745cd2db6abae17fb puts the script API with its columns into the `code` argument of `do`, so that an agent writes one whole script without searching first; the instructions ask for the job in one call and list the folder at the start. The tool list grows from 3,447 to 11,575 bytes and the instructions to 1,254. On fifteen task sets at their first look the builds with this text used 30 % fewer tokens than 0.2.3 in all (`docs/progress/024-orchestrator.md`), so the ceilings move to 11,600 and 12,900 bytes.

- 76324435a7e66f371a1f7d58e1e64138f885233812db3311c54502c38b919767 has the same words as the pin above. The check now leaves out the line that lists the files of the start folder with their sizes, because any change to a file in the repository root moved the hash.

- 8c998208c2c665a7c9e235c2ef9a46dc9a2a4e3853997cf609e0496fbaaf566c says in the IMPORT line that `kelvin.import` takes a folder of projects and returns `reply.check`, the comparison with the old Gerber and drill files. The tool list grows from 11,575 to 11,586 bytes.

- b86be79f1d1c9277c4bbce4cf49ab6c5a432f5f7503bfd87fb1620ecddf2e992 shows `labels` as a map from a pin or a part to its text and adds `title` in the example of `kelvin.build`, because labels on every connector pin were the most common thing missing from a new board. The tool list grows from 11,586 to 11,595 bytes.

- 931eab7086f4196eb14ef829fdc5f64a293637fad6887051e825ab307db4e324 names `kelvin parts search` and `kelvin parts import` for a part that is sold, before `kelvin.lib.create`, and no longer tells an agent to raise its own access level. Six phrases of the script API are shorter, which pays for the board label hint added on main after the pin above. The tool list goes from 11,586 to 11,573 bytes and the instructions from 946 to 1,060.

- 510904e357bd47aa27decc0201ff815454ea79e1375ccee3ad73daf323dc7f68 joins the two entries above: the `labels` map and `title` in the example of `kelvin.build`, and the parts search and import wording. The tool list has 11,582 bytes and the instructions 1,060.

- 644e613ae86275a16b813e3b97b2374aaaa45b1c398f99de3f727ee974785604 adds `case` to the views of the picture tool, so an agent can look at the case that it built. The tool list goes from 11,582 to 11,589 bytes and the instructions stay at 1,060.

2026-12-30 b0084d509747721128edba9779a34f6d109db48349f79006722df7926030ee5a adds assembly, hide and mark to render and shortens the do description.

2026-12-31 a66ed3b21162deafbbb1dc5d239b48aeba5d3bc9288be282d0f6bfc2f221db11 adds a ROUTE line: all open nets in one autoroute call, converge to finish, no hand-written router or solver. An agent on 0.3.4 routed in stages and wrote its own router and voltage-drop solver, because the text never named converge. Three rare options (DXF marks, cutout trace, rules refill) leave the text; search still gives them. The tool list goes from 11,593 to 11,600 bytes.

2026-12-31 b1ea1cac8c4a1b99c76a510f0242a3b17d3fff35df7018b97e3f804d5317a0d3 marks `do` with `anthropic/alwaysLoad`, so Claude Code shows it from the start and not only after a search. Three short asides leave the text to pay for it. The tool list goes from 11,600 to 11,590 bytes.

2026-12-31 4c459f29937a2fa2f82635784591a96fe111b62a56aa8eb50da6ecf69dbeb245 documents the move:true option for existing mounting holes and shortens the DXF description.

2026-12-31 0e44359da9aee35a2175fd0e5bc4b9b9cf8aa69200967d481cb606c256484a21 names kelvin.check.datasheets and the project permission in chat. The repeated sheet example is shorter to keep the tool list within budget.

2026-12-31 65d33a85818f9b32ec95e148a9e1796c3fbccc3f7f4cae609e74b7b5caf27429 combines the mounting-hole move option and the project permission for datasheet searches within the existing tool budget.

2026-12-31 c058f8fe32dd2c3ebf7a8639f1f2aec0806ec901a5efea80375d3be036f3e755 keeps the mounting-hole move option and datasheet permissions alongside the routing guide. It points agents to pair tuning and the geometry checks that remain after routing.

2026-12-31 b8bdca1058f5202d41387642611c17455bb2be62eb58023207444c24f49e6b58 tells agents to keep pair routing on and use the assigned width for both legs during retries.

2026-12-31 7e7a61075531e98f7c3f070ee275ea4135dfc668bf30f6b6eb50209257913c23 shows agents how to retry both legs of a differential pair when one takes a detour. Ordinary tuning still adds folds.

2027-01-01 4c06d61a6306b2c9f297ec3fc767e68b09f4ad65a816e8d4331e6d65dc50cbaa directs agents to board.autoroute for pathfinding and kelvin.xray for voltage drop before they write their own solvers.

2027-01-01 722408bff83fb6aef1d5a7a47274666fb706089275ca26b7659ae5f281916ff2 keeps pathfinding and voltage drop discoverable alongside routing and repair instructions.
