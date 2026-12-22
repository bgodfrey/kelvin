#!/bin/sh
# Usage: run.sh <name> [key=value ...]   (overrides constants of IncrementalDrc.cfg; output goes to $OUT/<name>.out)
# TLC: ~/kelvin-build/tools/tla2tools.jar (tla2tools 1.7.4, sha256 936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88)
here=$(cd "$(dirname "$0")" && pwd)
jar=${TLA2TOOLS:-$HOME/kelvin-build/tools/tla2tools.jar}
out=${OUT:-$HOME/kelvin-build/022/drc-formal/tlc}
name=$1; shift
mkdir -p "$out/$name.meta"
cfg="$out/$name.cfg"
cp "$here/IncrementalDrc.cfg" "$cfg"
for kv in "$@"; do
  key=${kv%%=*}; val=${kv#*=}
  sed -i.bak "s|^    $key = .*|    $key = $val|" "$cfg"
done
rm -f "$cfg.bak"
mode=""
[ -n "$SIMULATE" ] && mode="-simulate num=$SIMULATE -depth ${DEPTH:-60}"
cd "$here" && java -XX:+UseParallelGC -Xmx${HEAP:-4g} -cp "$jar" tlc2.TLC -workers ${WORKERS:-6} $mode -metadir "$out/$name.meta" -config "$cfg" IncrementalDrc.tla > "$out/$name.out" 2>&1
status=$?
rm -rf "$out/$name.meta"
grep -E "Model checking completed|Invariant .* is violated|Error:|Finished|^[0-9,]+ states generated" "$out/$name.out" | head -5
exit $status
