#!/bin/bash
# usage: desktop_check.sh <tag to check> <tag to update from>   (CHECK=opens|update|bots|new; used by release-check.yml)
set -euo pipefail
case $(uname -s) in Darwin) system=macos package=Kelvin-macos-arm64.dmg ;; Linux) system=linux package=Kelvin-linux-x86_64.tar.xz ;; *) system=windows package=Kelvin-windows-x64.zip ;; esac
fetch() {
  mkdir -p "$2"; local id
  id=$(gh api "repos/$GITHUB_REPOSITORY/releases?per_page=30" -q ".[]|select(.tag_name==\"$1\")|.id")
  gh api "repos/$GITHUB_REPOSITORY/releases/$id" > "$2/release.json"
  gh api "repos/$GITHUB_REPOSITORY/releases/$id/assets" -q '.[]|[.id,.name]|@tsv' | tr -d '\r' | while read -r asset name; do
    case $name in $package|SHA256SUMS|SHA256SUMS.sig) gh api -H "Accept: application/octet-stream" "repos/$GITHUB_REPOSITORY/releases/assets/$asset" > "$2/$name" ;; esac
  done
}
fetch "$1" feed-new & current=$!
if [ "$CHECK" = update ]; then
  fetch "$2" feed-old & previous=$!
fi
pip install -q pyautogui pillow
wait "$current"
if [ "$CHECK" = update ]; then wait "$previous"; fi
python -c "import hashlib;print('package under test', hashlib.file_digest(open('feed-new/$package','rb'),'sha256').hexdigest(), '$package')"
. tools/release/desktop_points.sh
if [ $system = windows ]; then
  # A runner has no graphics card, and the software renderer of its Windows crashes: use Microsoft's current one.
  curl -sSfLo warp.zip https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.warp/1.0.23/microsoft.direct3d.warp.1.0.23.nupkg
  7z e -bso0 -bsp0 -y -owarp warp.zip build/native/bin/x64/d3d10warp.dll
  d=d3d10warp.dll; takeown //f "C:\\Windows\\System32\\$d" > /dev/null; icacls "C:\\Windows\\System32\\$d" //grant "Administrators:F" > /dev/null
  mv /c/Windows/System32/$d /c/Windows/System32/$d.off; cp warp/$d /c/Windows/System32/$d
fi
if [ $system = linux ]; then
  echo "Installing the virtual desktop"
  sudo timeout 120 apt-get -o Acquire::Retries=1 -o Acquire::http::Timeout=15 update -q
  sudo timeout 180 apt-get install -q -y xvfb openbox scrot python3-tk mesa-vulkan-drivers libxkbcommon-x11-0
  Xvfb :99 -screen 0 1440x900x24 > /dev/null 2>&1 & export DISPLAY=:99; sleep 2; openbox > /dev/null 2>&1 & sleep 1; touch ~/.Xauthority
fi
if [ "$CHECK" = bots ]; then
  url=https://github.com/anomalyco/opencode/releases/download/v${OPENCODE:-2.2.5}; mkdir -p oc
  case $system in
    windows) curl -sSfLo oc.zip $url/opencode-windows-x64.zip; 7z x -bso0 -bsp0 -y -ooc oc.zip ;;
    macos) curl -sSfLo oc.zip $url/opencode-darwin-arm64.zip; unzip -q oc.zip -d oc ;;
    linux) curl -sSfL $url/opencode-linux-x64.tar.gz | tar xz -C oc ;;
  esac
  export PATH="$PWD/oc:$PATH"
  if [ "$system" = linux ]; then timeout -k 5 30 opencode --version; else opencode --version; fi
fi
echo "Starting $system $CHECK with the packaged app"
python -X utf8 tools/release/desktop_check.py "$CHECK" feed-new feed-old
