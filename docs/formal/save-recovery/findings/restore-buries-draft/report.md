# RecoveryProtocol

TLC reached more states than the chart budget of 500, so the chart draws only the bug paths: 7 states and 12 arrows.

## RestoreKeepsOffer breaks
The shortest path has 20 steps:
0. Kelvin is not running
1. you start Kelvin: Kelvin starts and looks for a crash
2. Kelvin looks for a crash and finds an offer or none: Kelvin starts and looks for a crash
3. the project opens: Project open
4. you edit a document: Project open
5. the autosave timer fires: Autosave is writing
6. the first autosave takes the lock to mark the files as opened: Autosave is writing
7. the first autosave commits the files as opened: Autosave is writing
8. the first autosave marks them saved: Autosave is writing
9. the first autosave drops the lock: Autosave is writing
10. the autosave takes the lock: Autosave is writing
11. the autosave commits the draft: Autosave is writing
12. Kelvin crashes: Kelvin is not running, unsaved work in the history
13. you start Kelvin: Kelvin starts and looks for a crash
14. Kelvin looks for a crash and finds an offer or none: Recovery offer on screen
15. you press Restore: Restoring the draft
16. the restore takes the history lock: Restoring the draft
17. the restore checks the offer again under the lock: Restoring the draft
18. another program writes a project file: Restoring the draft
19. the restore commits a Pre-restore backup: Restoring the draft
20. the restore checks the files on disk: Kelvin is not running, unsaved work in the history

## Rules not checked
NoDeadlock
After the first break, each TLC run stops at 100,000 distinct states. A run reached that bound before it checked this rule in every state.
