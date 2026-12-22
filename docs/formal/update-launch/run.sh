#!/bin/sh
# Usage: run.sh <spec> <name> [key=value ...]
# <spec> is UpdaterLaunch or MacSwap. key=value overrides a constant of <spec>.cfg; the output goes to $OUT/<name>.out.
# INVS="A,B" checks only those invariants (default: the ones in <spec>.cfg). SIMULATE=<n> runs random behaviours.
# TLC: ~/kelvin-build/tools/tla2tools.jar (tla2tools 1.7.4, Java 17)
here=$(cd "$(dirname "$0")" && pwd)
jar=${TLA2TOOLS:-$HOME/kelvin-build/tools/tla2tools.jar}
out=${OUT:-$HOME/kelvin-build/022/fv-update/tlc}
spec=$1; name=$2; shift 2
work="$out/$name.work"
rm -rf "$work"; mkdir -p "$work"
cfg="$work/$spec.cfg"
cp "$here/$spec.cfg" "$cfg"
cp "$here/$spec.tla" "$work/"
for kv in "$@"; do
  key=${kv%%=*}; val=${kv#*=}
  sed -i.bak "s|^    $key = .*|    $key = $val|" "$cfg"
done
rm -f "$cfg.bak"
if [ -n "$INVS" ]; then
  grep -v '^INVARIANT' "$cfg" > "$cfg.tmp"
  for inv in $(echo "$INVS" | tr ',' ' '); do echo "INVARIANT $inv" >> "$cfg.tmp"; done
  mv "$cfg.tmp" "$cfg"
fi
mode=""
[ -n "$SIMULATE" ] && mode="-simulate num=$SIMULATE -depth ${DEPTH:-60}"
(cd "$work" && java -XX:+UseParallelGC -Xmx${HEAP:-6g} -cp "$jar" tlc2.TLC -workers ${WORKERS:-6} $mode -metadir "$work/meta" -config "$spec.cfg" "$spec.tla" > "$out/$name.out" 2>&1)
status=$?
rm -rf "$work"
grep -E "Model checking completed|Invariant .* is violated|Error:|states generated" "$out/$name.out" | head -3
exit $status
