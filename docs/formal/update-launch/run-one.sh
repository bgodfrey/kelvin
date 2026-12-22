#!/bin/sh
# Usage: run-one.sh <job file>   a job file holds one line: tag|spec|invariants|constants
# Runs one TLC check and writes "tag: violated|holds|missing (distinct states)" to $OUT/summary.d/<tag>.
here=$(cd "$(dirname "$0")" && pwd)
out=${OUT:-$HOME/kelvin-build/022/fv-update/tlc}
IFS='|' read -r tag spec group consts < "$1"
mkdir -p "$out/summary.d"
# shellcheck disable=SC2086
OUT="$out" INVS="$group" WORKERS=${WORKERS:-4} "$here/run.sh" "$spec" "$tag" $consts > /dev/null 2>&1
line=$(grep -E "Invariant .* is violated|Model checking completed|Error:" "$out/$tag.out" | head -1)
distinct=$(grep -E "distinct states found" "$out/$tag.out" | tail -1 | sed -E 's/.* ([0-9,]+) distinct states found.*/\1/')
case "$line" in
  *violated*) got=violated ;;
  *"No error"*|*completed*) got=holds ;;
  *) got=missing ;;
esac
echo "$tag: $got ($distinct distinct)" > "$out/summary.d/$tag"
