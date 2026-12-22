#!/bin/sh
# Runs every case of matrix.txt once per invariant (TLC reports only the first violation of a run, so one run per invariant gives every verdict).
# CASES="a b" runs only those cases. Output: $OUT/<case>-<Invariant>.out and one line per run in $OUT/summary.txt: "<case>:<Invariant>: violated|holds (states)".
here=$(cd "$(dirname "$0")" && pwd)
out=${OUT:-$HOME/kelvin-build/022/fv-lock/tlc}
mkdir -p "$out"
[ -z "$CASES" ] && : > "$out/summary.txt"
INVS="MutualExclusion HoldsOsLock HoldIsVisible RefusedHoldsNothing SomeoneWins"
grep -v '^#' "$here/matrix.txt" | while IFS='|' read -r name overrides; do
  name=$(echo "$name" | tr -d ' ')
  [ -z "$name" ] && continue
  [ -n "$CASES" ] && ! echo " $CASES " | grep -q " $name " && continue
  for inv in $INVS; do
    # shellcheck disable=SC2086
    ONLY=$inv OUT="$out" "$here/run.sh" "$name-$inv" $overrides > /dev/null 2>&1
    if grep -q "is violated" "$out/$name-$inv.out"; then verdict=violated
    elif grep -q "Model checking completed. No error" "$out/$name-$inv.out"; then verdict=holds
    else verdict=error; fi
    echo "$name:$inv: $verdict ($(grep -E 'distinct states found' "$out/$name-$inv.out" | sed 's/.*generated, //; s/ left on queue.*//'))" >> "$out/summary.txt"
  done
done
cat "$out/summary.txt"
