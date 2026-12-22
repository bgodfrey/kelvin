#!/bin/sh
# One command to rerun the verification of save, autosave and the recovery offer (verify-save-recovery skill).
#   verify.sh model       every line of matrix.txt through run-all.sh: clean runs hold, findings and breaks give a counterexample   (Java, about 4 min)
#   verify.sh deep        matrix-deep.txt: larger bounds (MaxCrash 2, MaxTok 3)                                                    (Java, about 25 min)
#   verify.sh tests       the vcs tests, the app autosave tests and the replay tests on the PC; bug B must still fail                  (about 8 min)
#   verify.sh unix        the Unix-only lock tests on this Mac through lane-cargo                                                      (about 2 min once built)
#   verify.sh mutations   each one-line break of the real code against expected-mutations.txt                                       (about 40 min)
# TLC results are read with the statechart skill, by name: this script never calls it.
# The build machine is whatever runs `cargo te`: BUILD_RUN is the command prefix that runs a shell string there (default: the PC through pc-sh, lane $LANE).
here=$(cd "$(dirname "$0")" && pwd)
out=${OUT:-$HOME/kelvin-build/022/fv-save/verify}
mkdir -p "$out"
build_run=${BUILD_RUN:-"env PC_SEAT=${PC_SEAT:-seat-app2} $HOME/kelvin-build/pc-sh ${LANE:-022-fv-save}"}
status=0

case "$1" in
  model)
    OUT="$out/tlc" "$here/run-all.sh" || status=1
    ;;
  deep)
    MATRIX="$here/matrix-deep.txt" OUT="$out/tlc-deep" HEAP=6g WORKERS=3 "$here/run-all.sh" || status=1
    ;;
  tests)
    $build_run "cargo te vcs::; echo ENGINE=\$?; cargo test -p kelvin-app autosave::; echo APP=\$?; cargo test -p kelvin-app library_save_kill -- --ignored; echo BUGB=\$?" > "$out/tests.log" 2>&1
    grep -E "^(ENGINE|APP|BUGB)=|^test result" "$out/tests.log"
    grep -q "^ENGINE=0" "$out/tests.log" || status=1
    grep -q "^APP=0" "$out/tests.log" || status=1
    if grep -q "test result: FAILED. 0 passed; 1 failed" "$out/tests.log"; then echo "ok    bug B still fails (known bug)"; else echo "bug B no longer fails (or did not run): remove its #[ignore], delete 'Known bugs' B from the skill"; status=1; fi
    ;;
  unix)
    "$HOME/kelvin-build/lane-cargo" "${MAC_LANE:-022-fv-save}" test -p kelvin-engine --lib vcs::tests_history::a_history_lock > "$out/unix.log" 2>&1
    grep -E "^test |^test result" "$out/unix.log"
    grep -q "test result: ok. 2 passed" "$out/unix.log" || status=1
    ;;
  mutations)
    OUT="$out" "$here/mutation-sweep.sh" "${MUTATION_TREE:?a scratch worktree of this branch, never the one you commit from}" "${MUTATION_LANE:?the build machine lane name of that worktree}"
    cat "$out/mutation-summary.txt"
    while read -r name want; do
      [ -z "$name" ] && continue
      line=$(grep "^$name:" "$out/mutation-summary.txt")
      case "$line" in
        *"build failed"*|*"pc-sh did not run"*) got=invalid ;;
        *"failed tests: none"*) got=uncaught ;;
        "") got=missing ;;
        *) got=caught ;;
      esac
      if [ "$got" = "$want" ]; then echo "ok    $name $got"; else echo "FAIL  $name wanted $want got $got"; status=1; fi
    done < "$here/expected-mutations.txt"
    ;;
  *)
    sed -n 2,7p "$0"
    exit 2
    ;;
esac
exit $status
