# For #311

On Windows, built and saved a 30 × 20 mm board with J1, R1, D1, the label IN and the title REV A. Before the change, JLCPCB reported four texts below its minimum and a 0.1 mm minimum stroke. Afterward both checks passed at 1 mm and 0.15 mm. With larger board defaults the minima were 1.3 mm and 0.19 mm. All three runs placed both labels, kept all references visible and reported zero silk violations, zero DRC errors and three library warnings.

On main and the branch, patching IN and R1 by ID in preview returned 0.18 mm on reread. Default find rows now print thickness. All 30 selected plugin tests and all seven requested source checks passed. The full corpus and macOS remain untested.

With only board.read and board.write, adding REV A on a standalone board failed on the setup query before the follow-up. The same permissions test now reads back 1 mm and 0.15 mm without creating a project. Windows passed 1 focused test and all 11 source checks.
