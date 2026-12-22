#!/bin/sh
# For each break of mutate.py: apply it to lockfile.rs, run the lock tests on the build machine, restore the file. Needs a clean lockfile.rs (the break is undone with git checkout).
# Usage: mutation-sweep.sh [break ...]   Output: $OUT/mutation-summary.txt, one line per break: "<name>: caught (<failed tests>)" or "<name>: uncaught".
here=$(cd "$(dirname "$0")" && pwd)
out=${OUT:-$HOME/kelvin-build/022/fv-lock/verify}
build_run=${BUILD_RUN:-"env PC_SEAT=${PC_SEAT:-seat-ax} $HOME/kelvin-build/pc-sh ${LANE:-022-fv-lock}"}
mkdir -p "$out"
breaks=${*:-$(grep -E '^[a-z-]+ ' "$here/expected-mutations.txt" | cut -d' ' -f1)}
: > "$out/mutation-summary.txt"
trap 'python3 "$here/mutate.py" restore' EXIT
for b in $breaks; do
  python3 "$here/mutate.py" apply "$b" || exit 2
  $build_run "cargo te lock_race -- --test-threads=1 2>&1 | grep -E '^test .*FAILED|test result|^error'" > "$out/mut-$b.log" 2>&1
  python3 "$here/mutate.py" restore
  failed=$(grep -E '^test .*FAILED' "$out/mut-$b.log" | sed 's/^test project::lock_race_tests:://; s/ \.\.\. FAILED//' | tr '\n' ' ')
  if grep -qE '^error: (could not compile|extern location)' "$out/mut-$b.log"; then echo "$b: error (see $out/mut-$b.log)" >> "$out/mutation-summary.txt"
  elif [ -n "$failed" ]; then echo "$b: caught ($failed)" >> "$out/mutation-summary.txt"
  else echo "$b: uncaught" >> "$out/mutation-summary.txt"; fi
done
cat "$out/mutation-summary.txt"
