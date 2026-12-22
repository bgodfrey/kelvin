#!/bin/sh
# Runs every line of matrix.txt, JOBS at a time (default 3, each TLC with 4 workers), and writes $OUT/summary.txt: "name: violated|holds|missing (distinct states)".
# A row named clean*, orphan* or *-all checks all its invariants in one run; any other row runs once per invariant, each with its own counterexample.
# ONLY="<row> <row>" runs only those rows. TLC runs on the Mac; read each counterexample with the statechart skill, by name.
here=$(cd "$(dirname "$0")" && pwd)
out=${OUT:-$HOME/kelvin-build/022/fv-update/tlc}
mkdir -p "$out"
jobs="$out/jobs"; rm -rf "$jobs" "$out/summary.d"; mkdir -p "$jobs"
grep -v '^#' "$here/matrix.txt" | grep -v '^[[:space:]]*$' | while IFS='|' read -r name spec consts invs note; do
  name=$(echo $name); spec=$(echo $spec); invs=$(echo $invs | tr -d ' ')
  if [ -n "$ONLY" ]; then case " $ONLY " in *" $name "*) ;; *) continue ;; esac; fi
  case "$name" in clean*|orphan*|*-all) groups="$invs" ;; *) groups=$(echo "$invs" | tr ',' ' ') ;; esac
  for group in $groups; do
    tag="$name"; [ "$group" != "$invs" ] && tag="$name-$group"
    echo "$tag|$spec|$group|$(echo $consts)" > "$jobs/$tag"
  done
done
ls "$jobs" | while read -r job; do echo "$jobs/$job"; done | xargs -P "${JOBS:-3}" -n 1 "$here/run-one.sh"
: > "$out/summary.txt"
for job in $(ls "$jobs"); do cat "$out/summary.d/$job" >> "$out/summary.txt"; done
cat "$out/summary.txt"
