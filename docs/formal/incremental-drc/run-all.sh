#!/bin/bash
# Every deliberate break of IncrementalDrc.tla must give a counterexample (or be listed in expected-model.txt as one that the model cannot see); the clean runs must not fail.
# The runs are the lines of matrix.txt, JOBS of them at a time (default 3, each TLC uses WORKERS workers, default 3). One line per run in $OUT/summary.txt.
here=$(cd "$(dirname "$0")" && pwd)
out=${OUT:-$HOME/kelvin-build/022/drc-formal/tlc}
mkdir -p "$out/summary.d"
rm -f "$out"/summary.d/*
export here out
export EDITS=${EDITS:-3} WORKERS=${WORKERS:-3}
one() {
  set -- $1
  name=$1; shift
  r=$("$here/run.sh" "$name" "MaxEdits=$EDITS" "$@" | grep -E "Invariant .* is violated|Action property .* is violated|Model checking completed|^[0-9,]+ states generated" | tr '\n' ' ')
  echo "$name: $r" > "$out/summary.d/$name"
}
while read -r line; do
  [ -z "$line" ] && continue
  one "$line" &
  while [ "$(jobs -r | wc -l)" -ge "${JOBS:-3}" ]; do sleep 2; done
done < "$here/matrix.txt"
wait
cat "$out"/summary.d/* | sort > "$out/summary.txt"
cat "$out/summary.txt"
