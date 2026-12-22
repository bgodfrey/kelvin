#!/bin/sh
# Usage: run-all.sh [name-filter]   runs every line of matrix.txt, compares it with the expected outcome
# TLC: ~/kelvin-build/tools/tla2tools.jar (Java 17). Output: $OUT/<name>.out; summary $OUT/summary.txt
here=$(cd "$(dirname "$0")" && pwd)
jar=${TLA2TOOLS:-$HOME/kelvin-build/tools/tla2tools.jar}
out=${OUT:-$HOME/kelvin-build/022/fv-save/tlc}
mkdir -p "$out"
: > "$out/summary.txt"
grep -v "^#" "${MATRIX:-$here/matrix.txt}" | grep "${1:-.}" | while IFS='|' read -r name model inv consts expected; do
  name=$(echo $name); model=$(echo $model); inv=$(echo $inv); expected=$(echo $expected)
  cfg="$out/$name.cfg"
  grep -v '^INVARIANT' "$here/$model.cfg" > "$cfg"
  echo "INVARIANT $inv" >> "$cfg"
  for kv in $consts; do
    k=${kv%%=*}; v=${kv#*=}
    case $v in TRUE|FALSE|[0-9]*|\{*) ;; *) v="\"$v\"" ;; esac
    perl -pi -e "s|^    $k = .*|    $k = $v|" "$cfg"
  done
  (cd "$here" && java -XX:+UseParallelGC -Xmx${HEAP:-3g} -cp "$jar" tlc2.TLC -deadlock -workers ${WORKERS:-2} -metadir "$out/$name.meta" -config "$cfg" "$model.tla" > "$out/$name.out" 2>&1)
  rm -rf "$out/$name.meta"
  if grep -q "is violated" "$out/$name.out"; then got=violated; elif grep -q "No error has been found" "$out/$name.out"; then got=ok; else got=error; fi
  states=$(grep -E "distinct states found" "$out/$name.out" | tail -1 | sed -E 's/.* ([0-9,]+) distinct.*/\1/')
  if [ "$got" = "$expected" ]; then verdict=ok; else verdict=FAIL; fi
  echo "$verdict $name: expected $expected, TLC says $got ($states distinct states)" | tee -a "$out/summary.txt"
done
! grep -q '^FAIL' "$out/summary.txt"
