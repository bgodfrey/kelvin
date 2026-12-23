#!/bin/sh
# Usage: mutation-sweep.sh <scratch worktree> <lane name of that worktree> [mutation ...]
# For each mutation (default: all, after a control without one): apply it in the scratch worktree, run the corpus sweep on the PC,
# revert. A mutation is caught when the sweep prints MISMATCH or a test fails. Output: $OUT/mutation-<name>.log and $OUT/mutation-summary.txt.
# SWEEP=0 runs the scenario tests, the incremental_tests and the merge tests only (about 2 minutes for each mutation); the default adds the corpus sweep on four boards (about 3 minutes).
tree=$1; lane=$2; shift 2
here=$(cd "$(dirname "$0")" && pwd)
out=${OUT:-$HOME/kelvin-build/022/drc-formal}
boards=${BOARDS:-zone_filler,notched_zones,pic_programmer,multinetclasses_drc}
names=${*:-$(python3 "$here/mutate.py" list)}
: > "$out/mutation-summary.txt"
run() {
  name=$1
  sweep="KELVIN_SWEEP_ONLY=$boards KELVIN_SWEEP_CAP=${CAP:-6} KELVIN_SWEEP_ANCHORS=2 KELVIN_SWEEP_SECONDS=${SECONDS_PER:-40} cargo te every_corpus_board_gives_the_same_findings_after_single_edits_and_boundary_probes -- --ignored --nocapture"
  [ "${SWEEP:-1}" = 0 ] && sweep="true"
  for try in 1 2 3 4 5 6 7 8 9 10; do
    (cd "$tree" && PC_SEAT=${PC_SEAT:-seat-eng2} "$HOME/kelvin-build/pc-sh" "$lane" "cargo te incremental_formal_tests -- --include-ignored --nocapture --test-threads=1; cargo te incremental_tests -- --test-threads=4; cargo te merge::tests -- --test-threads=4; $sweep") > "$out/mutation-$name.log" 2>&1
    status=$?
    case $status in 76|75|255) sleep 30 ;; *) break ;; esac
  done
  mismatches=$(grep -c '^MISMATCH' "$out/mutation-$name.log")
  failed=$(awk '/^failures:$/{getline next_line; if (next_line ~ /^    /) print next_line} /^    pcb::drc::/{print}' "$out/mutation-$name.log" | sort -u | sed 's/^ *pcb::drc:://' | tr '\n' ' ')
  note=""
  [ "$(grep -c '^pc-sh:' "$out/mutation-$name.log")" != 0 ] && note=", pc-sh did not run it (see the log)"
  echo "$name: $mismatches MISMATCH lines, failed tests: ${failed:-none}$note" >> "$out/mutation-summary.txt"
}
python3 "$here/mutate.py" revert "$tree"
run control
for name in $names; do
  python3 "$here/mutate.py" apply "$name" "$tree" || { echo "$name: anchor does not match" >> "$out/mutation-summary.txt"; continue; }
  run "$name"
  python3 "$here/mutate.py" revert "$tree"
done
