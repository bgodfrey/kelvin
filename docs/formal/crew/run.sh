#!/bin/sh
# Usage: run.sh <name> [key=value ...]   (overrides constants of Crew.cfg; output goes to $OUT/<name>.out)
# TLC: tla2tools 1.7.4, sha256 936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88, Java 17 or later
here=$(cd "$(dirname "$0")" && pwd)
jar=${TLA2TOOLS:-$HOME/kelvin-build/tools/tla2tools.jar}
out=${OUT:-$HOME/tmp/crew-tlc}
name=$1; shift
mkdir -p "$out/$name.meta"
cfg="$out/$name.cfg"
cp "$here/Crew.cfg" "$cfg"
for kv in "$@"; do
  sed -i.bak "s|^    ${kv%%=*} = .*|    ${kv%%=*} = ${kv#*=}|" "$cfg"
done
rm -f "$cfg.bak"
cd "$here" && java -XX:+UseParallelGC -Xmx${HEAP:-8g} -cp "$jar" tlc2.TLC -workers ${WORKERS:-4} -metadir "$out/$name.meta" -config "$cfg" Crew.tla > "$out/$name.out" 2>&1
status=$?
rm -rf "$out/$name.meta"
echo "$name: $(grep -E 'No error has been found|Invariant .* is violated|Error:|states generated.*left' "$out/$name.out" | head -4 | tr '\n' ' ')"
exit $status
