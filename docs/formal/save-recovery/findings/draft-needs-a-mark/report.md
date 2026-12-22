# RecoveryProtocol

TLC reached more states than the chart budget of 500, so the chart draws only the bug paths: 6 states and 9 arrows.

## DraftNeedsNoMark breaks
The shortest path has 23 steps:
0. Kelvin is not running
1. you start Kelvin: Kelvin starts and looks for a crash
2. Kelvin looks for a crash and finds an offer or none: Kelvin starts and looks for a crash
3. the project opens: Project open
4. you edit a document: Project open
5. the autosave timer fires: Autosave is writing
6. the first autosave takes the lock to mark the files as opened: Autosave is writing
7. Kelvin crashes: Kelvin is not running
8. you start Kelvin: Kelvin starts and looks for a crash
9. Kelvin looks for a crash and finds an offer or none: Kelvin starts and looks for a crash
10. the project opens: Project open
11. you edit a document: Project open
12. you close with unsaved work kept: Autosave is writing
13. the first autosave takes the lock to mark the files as opened: Autosave is writing
14. five minutes pass: Autosave is writing
15. the autosave takes the lock: Autosave is writing
16. the autosave commits the draft: Autosave is writing
17. the autosave drops the lock: Autosave is writing
18. the autosave notes which files moved under it: Autosave is writing
19. the autosave reads the files on disk: Autosave is writing
20. the autosave writes its record of the files on disk: Autosave is writing
21. the autosave ends: Autosave is writing
22. the autosave ends: Kelvin is closing
23. you quit: Kelvin is not running, unsaved work in the history

## Rules not checked
NoDeadlock
After the first break, each TLC run stops at 100,000 distinct states. A run reached that bound before it checked this rule in every state.
