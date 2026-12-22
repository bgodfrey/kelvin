# RecoveryProtocol

TLC reached more states than the chart budget of 500, so the chart draws only the bug paths: 5 states and 9 arrows.

## NoFalseSaved breaks
The shortest path has 35 steps:
0. Kelvin is not running
1. you start Kelvin: Kelvin starts and looks for a crash
2. Kelvin looks for a crash and finds an offer or none: Kelvin starts and looks for a crash
3. the project opens: Project open
4. you edit a document: Project open
5. you press Save: Save is writing the files
6. the save starts its journal: Save is writing the files
7. the save takes the next file: Save is writing the files
8. the save writes the file's line in its journal: Save is writing the files
9. the save writes the file: Save is writing the files
10. the save takes the next file: Save is writing the files
11. Kelvin says Saved: History is recording the save
12. the history job of the save starts: History is recording the save
13. the save takes the lock to mark the files as opened: History is recording the save
14. the save commits the files as opened: History is recording the save
15. Kelvin crashes: Kelvin is not running
16. you start Kelvin: Kelvin starts and looks for a crash
17. Kelvin looks for a crash and finds an offer or none: Kelvin starts and looks for a crash
18. the project opens: Project open
19. you edit a document: Project open
20. you press Save: Save is writing the files
21. the save starts its journal: Save is writing the files
22. the save takes the next file: Save is writing the files
23. the save writes the file's line in its journal: Save is writing the files
24. the save writes the file: Save is writing the files
25. the save takes the next file: Save is writing the files
26. Kelvin says Saved: History is recording the save
27. the history job of the save starts: History is recording the save
28. the save takes the lock to mark the files as opened: History is recording the save
29. five minutes pass: History is recording the save
30. the save reads its files for the history: History is recording the save
31. the save takes the lock for its commit: History is recording the save
32. the save commits its files: History is recording the save
33. the save drops the lock: History is recording the save
34. the save takes the lock to tag: History is recording the save
35. the save marks the history as saved: History is recording the save

## Rules not checked
NoDeadlock
After the first break, each TLC run stops at 100,000 distinct states. A run reached that bound before it checked this rule in every state.
