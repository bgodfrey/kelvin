#!/bin/bash
# usage, from the Mac: ~/kelvin-build/pc-sh <lane> 'bash tools/release/windows.sh'
set -euo pipefail
export CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export KELVIN_REF=D:/kelvin/ref KELVIN_OFFLINE=1
export RUSTFLAGS="--remap-path-prefix=$USERPROFILE=~"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
out=${KELVIN_RELEASE_OUT:-C:/kelvin-build/release-$version}
scratch=$TMP/release
exe=Kelvin-windows-x64.exe
zip=Kelvin-windows-x64.zip
sevenzip="/c/Program Files/7-Zip/7z.exe"
t() { local name=$1 s; shift; s=$(date +%s); "$@" || return; echo "== $name: $(($(date +%s) - s)) s"; }

repo=$PWD
git log --oneline -1
t build cargo build --release --locked --bin kelvin-app --bin kelvin --bin kelvin-launcher --bin kelvin-cli-launcher --bin xtask
rm -rf "$out/Kelvin" "$out/$exe" "$out/$zip" "$out"/win-*.png "$scratch"
mkdir -p "$out" "$scratch"
t package cargo run -q --release --locked --bin xtask -- package "$out/Kelvin" --stock-from C:/kelvin-build/kicad-stock/share/kicad
cd "$out"
echo "Windows package is unsigned"
# People run the exe: its own extractor (7z.sfx) has no Deflate. The updater unpacks the zip with Windows' own tar.exe, which reads only Deflate on Windows Server 2022.
(
  t archive "$sevenzip" a -bso0 -bsp0 -t7z -mx=5 -mmt=8 -sfx7z.sfx "$exe" Kelvin
  # 7zCon.sfx has the codecs of 7z.sfx and opens no window. 7z.exe has more, so it accepts an exe that cannot unpack itself.
  sfx=$(dirname "$sevenzip")
  { cat "$sfx/7zCon.sfx"; tail -c "+$(($(stat -c %s "$sfx/7z.sfx") + 1))" "$exe"; } > "$scratch/unpack.exe"
  t unpack-check bash -c '"$1" -y "-o$2" > "$2.log" || { tail -5 "$2.log"; exit 1; }' _ "$scratch/unpack.exe" "$scratch/checked"
) &
exe_check=$!
(
  t archive-zip "$sevenzip" a -bso0 -bsp0 -tzip -mm=Deflate -mx=5 -mmt=8 "$zip" Kelvin
  mkdir "$scratch/shots"
  t unpack-shots /c/Windows/System32/tar.exe -xf "$zip" -C "$scratch/shots"
) &
zip_check=$!
status=0
wait "$exe_check" || status=$?
wait "$zip_check" || status=$?
if ((status)); then exit "$status"; fi
t same-files git -c core.autocrlf=false diff --no-index --name-status "$scratch/checked" "$scratch/shots"
t package-check bash -c 'cd "$1" && cargo run -q --release --locked --bin xtask -- package-check "$2"' _ "$repo" "$scratch/checked/Kelvin"
unit=$(echo "$scratch"/shots/Kelvin/app-*)

ack_run() { env APPDATA="$own" LOCALAPPDATA="$own" USERPROFILE="$own" HOME="$own" KELVIN_CACHE_DIR="$own/cache" KELVIN_UPDATE_LAUNCH="$version" "$unit/bin/kelvin-app.exe" > "$scratch/ack.log" 2>&1 & }
ack_stop() {
  powershell -NoProfile -Command "Get-CimInstance Win32_Process | Where-Object { \$_.ExecutablePath -eq '$(cygpath -w "$unit/bin/kelvin-app.exe")' } | ForEach-Object { Stop-Process -Id \$_.ProcessId -Force }"
  sleep 2
}
ack() {
  local marks="$scratch/shots/Kelvin/state/marks" seen=0
  own="$scratch/own"
  mkdir -p "$own"
  ack_run; sleep 30; ack_stop
  rm -rf "$marks"
  ack_run
  for _ in $(seq 1 90); do [ -f "$marks/$version.ok" ] && { seen=1; break; }; sleep 1; done
  ack_stop
  [ "$seen" = 1 ] && [ -f "$marks/$version.window" ] || { tail -20 "$scratch/ack.log"; return 1; }
}
t ack-production ack

cp -r "$KELVIN_REF/kicad/demos/pic_programmer" "$scratch/pic_programmer"
snap() { local name=$1; shift; timeout 180 "$unit/bin/kelvin-app.exe" "$@" --size 1440x900 --scale 1 --snap "$out/win-$name.png" > "$scratch/$name.log" 2>&1 || { tail -20 "$scratch/$name.log"; return 1; }; }
t snap-wizard snap wizard --scene first-run-1 --at 1
t snap-intro snap intro --scene first-run-intro --at 6
t snap-board snap board --at 3 "$scratch/pic_programmer/pic_programmer.kicad_pro"

find "$scratch/checked/Kelvin" -type f -printf '%s\n' | awk '{ total += $1 } END { if (!total) exit 1; printf "Windows unpacked bytes = %.0f\n", total }'
"$scratch/shots/Kelvin/kelvin-cli.exe" version
stat -c '%n archive bytes = %s' "$exe" "$zip"
sha256sum "$exe" "$zip"
rm -rf "$scratch"
