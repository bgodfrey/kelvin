# 0.6.0: several boards in one product

Started 30 December 2026 on the owner's order, with Astra 6.3 low as the lanes. Integration branch `060-assembly`, from main at 0.3.2 (76b34d2bcc). Nothing is pushed or released.

Read `docs/briefs/060/contract.md` first. One brief and one progress file (`docs/progress/060-<lane>.md`) for each lane.

| Lane | Builds on | State |
| --- | --- | --- |
| wiring | box kelvin-w60 | done, merged; board moves are reported once |
| fit | the PC | done, merged |
| app | the PC | running |
| agents | box kelvin-a60 | done, merged |
| snap | box kelvin-s60 | done, merged with locking hooks |
| guide | box kelvin-g60 | done, merged after one review round |

Boxes: 8 cores each, made 30 December about 15:10, deleted by themselves after 24 hours. Copy results first.

Merge order: wiring, fit, snap, agents, guide, app. Then the acceptance test of the contract on the merged branch, a review by someone who did not write the code, the full suites, `mac-check`, and pictures for the owner.

State on 30 December, 16:50:

- main holds pull request 286 (Arnav's speed work and the fixes for main) and is merged into this branch.
- The acceptance test of the contract passes on the command line with the real part models (7 wiring faults, board overlap, 2 screws, low lid, repair). `kelvin assembly check` exits with 3 when something is unchecked; not built yet at this commit.
- app: sent back for a second round (look of the app, board graphics, hardware moves with its board, grouped findings, a connector turned away from its opening).

Open: the app's second round, an independent review of the whole branch, the full suites, the three systems through a pull request (the Mac mini has no disk space for mac-check), pictures for the owner.
