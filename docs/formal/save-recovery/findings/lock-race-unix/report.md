# HistoryLock

TLC reached more states than the chart budget of 500, so the chart draws only the bug paths: 13 states and 12 arrows.

## Exclusion breaks
The shortest path has 12 steps:
0. nobody at the lock (lock file there)
1. the app reads the age of the lock file: the app has read the age of the lock file (lock file there)
2. the app opens the lock file that is there: the app has opened the lock file that is there (lock file there)
3. the app locks the file it opened: the app holds the lock of the file it opened (lock file there)
4. a second Kelvin reads the age of the lock file: the app holds the lock of the file it opened; a second Kelvin has read the age of the lock file (lock file there)
5. the app removes the lock file at the path and lets go of its lock: the app is about to create the lock file; a second Kelvin has read the age of the lock file (no lock file)
6. the app creates a new lock file: the app has created the lock file, not locked it yet; a second Kelvin has read the age of the lock file (lock file there)
7. a second Kelvin opens the lock file that is there: the app has created the lock file, not locked it yet; a second Kelvin has opened the lock file that is there (lock file there)
8. a second Kelvin locks the file it opened: the app has created the lock file, not locked it yet; a second Kelvin holds the lock of the file it opened (lock file there)
9. the app locks its new file: the app is inside; a second Kelvin holds the lock of the file it opened (lock file there)
10. a second Kelvin removes the lock file at the path and lets go of its lock: the app is inside; a second Kelvin is about to create the lock file (no lock file)
11. a second Kelvin creates a new lock file: the app is inside; a second Kelvin has created the lock file, not locked it yet (lock file there)
12. a second Kelvin locks its new file: the app and a second Kelvin are both inside
