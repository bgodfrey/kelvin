#!/bin/sh
# One command to rerun the verification of the project lock claim (verify-project-lock skill).
#   verify.sh model       ProjectLock.tla: every case of matrix.txt against expected-model.txt     (Java, about 3 min)
#   verify.sh tests       the lock tests on the build machine: the two-process tests, the lock tests of project::, the claim test   (about 3 min warm)
#   verify.sh mutations   each one-line break of lockfile.rs against expected-mutations.txt       (about 3 min per break; needs lockfile.rs committed)
# TLC results are read with the statechart skill, by name: this script never calls it.
# The build machine is whatever runs `cargo te`: BUILD_RUN is the command prefix that runs a shell string there (default: the PC through pc-sh, lane $LANE).
here=$(cd "$(dirname "$0")" && pwd)
out=${OUT:-$HOME/kelvin-build/022/fv-lock/verify}
mkdir -p "$out"
build_run=${BUILD_RUN:-"env PC_SEAT=${PC_SEAT:-seat-ax} $HOME/kelvin-build/pc-sh ${LANE:-022-fv-lock}"}
status=0

judge() {
  summary=$1; expected=$2
  while read -r name want; do
    [ -z "$name" ] && continue
    line=$(grep "^$name:" "$summary" | head -1)
    case "$line" in
      *violated*) got=violated ;;
      *caught*) got=caught ;;
      *uncaught*) got=uncaught ;;
      *holds*) got=holds ;;
      *) got=missing ;;
    esac
    if [ "$got" = "$want" ]; then echo "ok    $name $got"; else echo "FAIL  $name wanted $want got $got"; status=1; fi
  done < "$expected"
}

case "$1" in
  model)
    OUT="$out/tlc" "$here/run-all.sh" > /dev/null
    judge "$out/tlc/summary.txt" "$here/expected-model.txt"
    ;;
  tests)
    $build_run "cargo te project:: -- --test-threads=4 2>&1 | grep -E '^test .*(lock_race|FAILED)|test result|^error'; cargo test -p kelvin-ax claim 2>&1 | grep -E '^test claim|FAILED|test result: .* [1-9][0-9]* passed|^error'" > "$out/tests.log" 2>&1
    cat "$out/tests.log"
    grep -q "^test project::lock_race_tests::processes_that_claim_one_project_lock_at_the_same_instant_never_both_own_it ... ok" "$out/tests.log" || status=1
    grep -q "^test project::lock_race_tests::two_claimants_that_both_passed_the_probe_do_not_both_take_a_dead_owners_lock ... ok" "$out/tests.log" || status=1
    grep -q "^test claim::tests::kelvin_ax_claim_refuses" "$out/tests.log" || status=1
    grep -qE "FAILED|^error" "$out/tests.log" && status=1
    ;;
  mutations)
    OUT="$out" "$here/mutation-sweep.sh"
    judge "$out/mutation-summary.txt" "$here/expected-mutations.txt"
    ;;
  all)
    for part in model tests mutations; do "$0" "$part" || status=1; done
    ;;
  *)
    sed -n 2,6p "$0"
    exit 2
    ;;
esac
exit $status
