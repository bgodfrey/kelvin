# RecoveryProtocol

TLC reached more states than the chart budget of 500, so the chart draws only the bug paths: 7 states and 12 arrows.

## PartialSaveKeepsDrafts breaks
The shortest path has 32 steps:
0. Kelvin is not running
1. you start Kelvin: Kelvin starts and looks for a crash
2. Kelvin looks for a crash and finds an offer or none: Kelvin starts and looks for a crash
3. the project opens: Project open
4. you edit a document: Project open
5. you edit a document: Project open
6. the autosave timer fires: Autosave is writing
7. the first autosave takes the lock to mark the files as opened: Autosave is writing
8. the first autosave commits the files as opened: Autosave is writing
9. the first autosave marks them saved: Autosave is writing
10. the first autosave drops the lock: Autosave is writing
11. the autosave takes the lock: Autosave is writing
12. the autosave commits the draft: Autosave is writing
13. the autosave drops the lock: Autosave is writing
14. the autosave notes which files moved under it: Autosave is writing
15. the autosave reads the files on disk: Autosave is writing
16. the autosave writes its record of the files on disk: Autosave is writing
17. the autosave ends: Autosave is writing
18. the autosave ends: Project open
19. you press Save: Save is writing the files
20. the save starts its journal: Save is writing the files
21. the save takes the next file: Save is writing the files
22. the save writes the file's line in its journal: Save is writing the files
23. the save writes the file: Save is writing the files
24. the save takes the next file: Save is writing the files
25. the save writes the file's line in its journal: Save is writing the files
26. the write fails: Save is writing the files
27. Kelvin says the save failed: History is recording the save
28. the history job of the save starts: History is recording the save
29. the save reads its files for the history: History is recording the save
30. the save takes the lock for its commit: History is recording the save
31. the save commits its files: History is recording the save
32. Kelvin crashes: Kelvin is not running, unsaved work in the history

## Rules not checked
NoDeadlock
After the first break, each TLC run stops at 100,000 distinct states. A run reached that bound before it checked this rule in every state.
