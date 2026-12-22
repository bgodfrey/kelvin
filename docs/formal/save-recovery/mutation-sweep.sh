#!/bin/sh
# Usage: mutation-sweep.sh <scratch worktree> <lane name of that worktree> [mutation ...]
# For each mutation (default: all, after a control without one): apply it in the scratch worktree, run the tests that guard it, revert.
# A mutation is caught when a test fails. Mutations named lock-* are Unix-only code: they run on this Mac through lane-cargo (MAC_LANE names its build dir),
# the others on the PC through pc-sh (PC_SEAT). Output: $OUT/mutation-<name>.log and $OUT/mutation-summary.txt.
tree=$1; lane=$2; shift 2
here=$(cd "$(dirname "$0")" && pwd)
out=${OUT:-$HOME/kelvin-build/022/fv-save/verify}
mkdir -p "$out"
names=${*:-$(python3 "$here/mutate.py" list)}
: > "$out/mutation-summary.txt"
run() {
  name=$1
  case $name in
    lock-*) (cd "$tree" && "$HOME/kelvin-build/lane-cargo" "${MAC_LANE:-022-fv-save}" test -p kelvin-engine --lib vcs::tests_history::a_history_lock) > "$out/mutation-$name.log" 2>&1 ;;
    *) (cd "$tree" && PC_SEAT=${PC_SEAT:-seat-app2} "$HOME/kelvin-build/pc-sh" "$lane" "cargo clean -p kelvin-launcher; cargo te vcs::; cargo test -p kelvin-app autosave::") > "$out/mutation-$name.log" 2>&1 ;;
  esac
  failed=$(grep -E "^test .* FAILED$" "$out/mutation-$name.log" | sed -E 's/^test (.*) \.\.\. FAILED$/\1/' | sort -u | tr '\n' ' ')
  note=""
  [ "$(grep -c '^pc-sh:' "$out/mutation-$name.log")" != 0 ] && note=", pc-sh did not run it (see the log)"
  if [ "$(grep -c 'could not compile\|^error\[E' "$out/mutation-$name.log")" != 0 ]; then
    echo "$name: build failed (see the log)" >> "$out/mutation-summary.txt"
    return
  fi
  echo "$name: failed tests: ${failed:-none}$note" >> "$out/mutation-summary.txt"
}
python3 "$here/mutate.py" revert "$tree"
run control
for name in $names; do
  python3 "$here/mutate.py" apply "$name" "$tree" || { echo "$name: anchor does not match" >> "$out/mutation-summary.txt"; continue; }
  run "$name"
  python3 "$here/mutate.py" revert "$tree"
done
