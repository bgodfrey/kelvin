#!/bin/sh
# One command to rerun the verification of the incremental design-rules check (verify-incremental-drc skill).
#   verify.sh protocol    AfterEdit.tla: the clean model holds, each break gives a counterexample          (Java, 1 min)
#   verify.sh model       IncrementalDrc.tla: every run of run-all.sh against expected-model.txt          (Java, about 1 hour)
#   verify.sh scenarios   the scenario tests, the incremental tests and the merge tests on the build machine     (about 5 min)
#   verify.sh narrowing   only the scenarios that guard the narrowings of flashing, the item-local providers, the near providers, misc, diff pairs and courtyards (about 4 min)
#   verify.sh sweep       the corpus differential on four boards, five settings                          (about 10 min)
#   verify.sh mutations   each one-line break of the real code against expected-mutations.txt             (about 40 min)
# TLC results are read with the statechart skill, by name: this script never calls it.
# The build machine is whatever runs `cargo te`: BUILD_RUN is the command prefix that runs a shell string there (default: the PC through pc-sh, lane $LANE).
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
out=${OUT:-$HOME/kelvin-build/022/drc-formal/verify}
mkdir -p "$out"
build_run=${BUILD_RUN:-"env PC_SEAT=${PC_SEAT:-seat-eng2} $HOME/kelvin-build/pc-sh ${LANE:-022-drc-formal}"}
status=0

judge() {
  summary=$1; expected=$2
  while read -r name want; do
    [ -z "$name" ] && continue
    line=$(grep "^$name:" "$summary" | head -1)
    case "$line" in
      *violated*) got=violated ;;
      *"No error"*) got=holds ;;
      *) got=missing ;;
    esac
    if [ "$got" = "$want" ]; then echo "ok    $name $got"; else echo "FAIL  $name wanted $want got $got"; status=1; fi
  done < "$expected"
}

case "$1" in
  protocol)
    OUT="$out" "$here/run-protocol.sh" > /dev/null
    judge "$out/protocol-summary.txt" "$here/expected-protocol.txt"
    ;;
  model)
    OUT="$out" "$here/run-all.sh" > /dev/null
    judge "$out/summary.txt" "$here/expected-model.txt"
    ;;
  scenarios)
    $build_run "cargo te incremental_formal_tests -- --include-ignored --test-threads=1; cargo te incremental_tests -- --test-threads=4; cargo te merge::tests -- --test-threads=4" > "$out/scenarios.log" 2>&1
    grep -E "^test result|^failures:" -A3 "$out/scenarios.log" | head -20
    grep -q "test result: ok. 45 passed" "$out/scenarios.log" || status=1
    [ "$(grep -c '^test result: ok' "$out/scenarios.log")" = 3 ] || status=1
    ;;
  narrowing)
    $build_run "cargo te incremental_formal_tests::flashing_ -- --ignored --test-threads=1; cargo te incremental_formal_tests::item_local_ -- --ignored --test-threads=1; cargo te incremental_formal_tests::near_ -- --ignored --test-threads=1; cargo te incremental_formal_tests::batch3 -- --ignored --test-threads=1" > "$out/narrowing.log" 2>&1
    grep -E "^test result|^failures:" -A3 "$out/narrowing.log" | head -20
    [ "$(grep -c '^test result: ok. 6 passed' "$out/narrowing.log")" = 1 ] || status=1
    [ "$(grep -c '^test result: ok. 7 passed' "$out/narrowing.log")" = 2 ] || status=1
    [ "$(grep -c '^test result: ok. 11 passed' "$out/narrowing.log")" = 1 ] || status=1
    ;;
  sweep)
    for setting in 0 1 2 3 4; do
      $build_run "KELVIN_SWEEP_SETTING=$setting KELVIN_SWEEP_ONLY=${BOARDS:-zone_filler,notched_zones,pic_programmer,multinetclasses_drc} KELVIN_SWEEP_SECONDS=${SECONDS_PER:-120} cargo te every_corpus_board_gives_the_same_findings_after_single_edits_and_boundary_probes -- --ignored --nocapture" > "$out/sweep-$setting.log" 2>&1
      grep -E "^board |^MISMATCH|test result" "$out/sweep-$setting.log"
      grep -q "^MISMATCH" "$out/sweep-$setting.log" && status=1
    done
    ;;
  mutations)
    OUT="$out" "$here/mutation-sweep.sh" "${MUTATION_TREE:?a scratch worktree of this branch, never the one you commit from}" "${MUTATION_LANE:?the build machine lane name of that worktree}"
    cat "$out/mutation-summary.txt"
    while read -r name want; do
      [ -z "$name" ] && continue
      line=$(grep "^$name:" "$out/mutation-summary.txt")
      case "$line" in
        *"0 MISMATCH lines, failed tests: none"*) got=uncaught ;;
        "") got=missing ;;
        *) got=caught ;;
      esac
      if [ "$got" = "$want" ]; then echo "ok    $name $got"; else echo "FAIL  $name wanted $want got $got"; status=1; fi
    done < "$here/expected-mutations.txt"
    ;;
  all)
    for part in protocol model scenarios sweep mutations; do "$0" "$part" || status=1; done
    ;;
  *)
    sed -n 2,9p "$0"
    exit 2
    ;;
esac
exit $status
