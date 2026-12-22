#!/bin/sh
# One command to rerun the verification of the updater and launcher (verify-update-launch skill).
#   verify.sh quick   the small model rows against expected-model.txt: the clean run, every break, both bugs before and after their fix (Java, about 6 min)
#   verify.sh model   every row of matrix.txt against expected-model.txt (Java, about 40 min with JOBS=3)
#   verify.sh code    the real-code replays on the build machine: the crash sweeps and the engine's updater tests, and the launcher tests that run on Windows (about 5 min)
#   verify.sh launcher the launcher's 28 tests (scripted versions, unix only) built with rustc on this machine, never with cargo on the Mac (about 1 min)
#   verify.sh all     quick, launcher, then code
# TLC results are read with the statechart skill, by name: this script never calls it.
# The build machine is whatever runs `cargo te`: BUILD_RUN is the command prefix that runs a shell string there (default: the PC through pc-sh, lane $LANE, seat $PC_SEAT).
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
out=${OUT:-$HOME/kelvin-build/022/fv-update/verify}
mkdir -p "$out"
build_run=${BUILD_RUN:-"env PC_SEAT=${PC_SEAT:-seat-eng} $HOME/kelvin-build/pc-sh ${LANE:-022-fv-update}"}
status=0

judge() {
  summary=$1; expected=$2
  while read -r name want; do
    case "$name" in ''|'#'*) continue ;; esac
    line=$(grep "^$name:" "$summary" | head -1)
    case "$line" in
      *violated*) got=violated ;;
      *holds*) got=holds ;;
      *) got=missing ;;
    esac
    if [ "$got" = "$want" ]; then echo "ok    $name $got"; else echo "FAIL  $name wanted $want got $got"; status=1; fi
  done < "$expected"
}

quick_rows=${QUICK_ROWS:-"clean okbad badreach orphan orphanfix backwards nosync nomark noclaim noprevious nocheck macnorecheck macnoseal"}

case "$1" in
  quick)
    ONLY="$quick_rows" OUT="$out" "$here/run-all.sh" > /dev/null
    grep -E "^($(echo $quick_rows | tr ' ' '|'))(-[A-Za-z]+)?:" "$out/summary.txt" > "$out/quick-summary.txt"
    grep -E "^($(echo $quick_rows | tr ' ' '|'))(-[A-Za-z]+)? " "$here/expected-model.txt" > "$out/quick-expected.txt"
    judge "$out/quick-summary.txt" "$out/quick-expected.txt"
    ;;
  model)
    OUT="$out" "$here/run-all.sh" > /dev/null
    judge "$out/summary.txt" "$here/expected-model.txt"
    ;;
  code)
    $build_run "cargo te update::side::crash_tests" > "$out/crash.log" 2>&1
    $build_run "cargo te update::side::tests" > "$out/side.log" 2>&1
    $build_run "cargo test -p kelvin-launcher" > "$out/launcher-pc.log" 2>&1
    grep -E "^test result" "$out/crash.log" "$out/side.log" "$out/launcher-pc.log" | head -8
    grep -q "test result: ok. 6 passed; 0 failed; 0 ignored" "$out/crash.log" || status=1
    grep -q "test result: ok.* 0 failed" "$out/side.log" || status=1
    grep -q "test result: ok. 7 passed; 0 failed" "$out/launcher-pc.log" || status=1
    ;;
  launcher)
    rustc --edition 2024 --test "$root/crates/launcher/src/lib.rs" -o "$out/launcher-tests" > "$out/launcher-build.log" 2>&1 || status=1
    (cd "$out" && ./launcher-tests > "$out/launcher-mac.log" 2>&1 < /dev/null)
    grep -E "^test result" "$out/launcher-mac.log"
    grep -q "test result: ok. 28 passed; 0 failed" "$out/launcher-mac.log" || status=1
    ;;
  all)
    "$0" quick || status=1
    "$0" launcher || status=1
    "$0" code || status=1
    ;;
  *)
    echo "usage: verify.sh quick|model|code|all" >&2; exit 2 ;;
esac
exit $status
