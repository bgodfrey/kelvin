#!/bin/bash
# Usage: run-all.sh   runs every case of matrix.txt, four at a time; fails when one does not say what its line expects
here=$(cd "$(dirname "$0")" && pwd)
export OUT=${OUT:-$HOME/tmp/crew-tlc} WORKERS=${WORKERS:-4} HEAP=${HEAP:-6g}
check() {
  IFS='|' read -r name set want <<< "$1"
  name=$(echo $name); want=$(echo $want)
  "$here/run.sh" "$name" $set > /dev/null
  case $want in holds) text="No error has been found";; *) text="Invariant $want is violated";; esac
  if grep -q "$text" "$OUT/$name.out"; then echo "ok   $name: $want"; else echo "FAIL $name: wanted $want: $(grep -m2 -E 'Error|violated|left on queue' "$OUT/$name.out" | tr '\n' ' ')"; return 1; fi
}
export -f check; export here
grep -v '^#' "$here/matrix.txt" | tr '\n' '\0' | xargs -0 -P 4 -I{} bash -c 'check "$1"' _ {}
