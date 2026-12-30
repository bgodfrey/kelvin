# Matched surface bends, 27 December

Commit 8754cd556a adds shifted in direct.rs. It keeps the two endpoints at each end on a common cross section through the pad midpoint. The usable interval follows the largest oval inside each pad, with a further lateral inset of one sixteenth of the track width. The interval sets the smallest common pitch at or above the preferred pitch. The bends move together through nine positions, centre first. The existing parallel route is unchanged.

On kelvin-c-1, ~/finish/shifted/test.rs compiled the function with rustc and stand-in End and V2 types. From ~/finish/thor-access run taskset -c 15 python3 -B ../shifted/check.py. The 12 surface cases from trial.py passed with axes swapped, both reflections, both travel directions and both polarity orders. All 3,456 candidates across 384 inputs had contacts inside the pad ovals, equal leg lengths, only axis or 45 degree segments, at least 0.370 mm centre spacing by vertex-to-segment distance and 100% paired length. Each leg matched the trial length computed from the midpoint displacement. Width was 0.190 mm.

The integration owner still needs to check which slides clear other copper, especially C132 near DP0.TX3, and run the full router. This check excludes obstacles and KiCad DRC.
