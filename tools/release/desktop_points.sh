# Where desktop_check.py clicks on each runner's screen. Read a screenshot of the run and correct a point when a screen changed.
case $system-$CHECK in
  *-bots) export STEPS="wait 15; type hello; key enter; wait 40" ;;
  macos-update) grep -q '"tag_name": *"v0.3.0"' feed-old/release.json && export NO_AGENT=1 || true ;;  # its updater stops when an agent is connected (#229)
  macos-new) export STEPS="click 76,95; wait 2; click 246,622; wait 3; click 71,240; click 170,320; type first try; click 137,474; wait 6; click 71,135; wait 2; click 145,292; wait 6" PROJECT=crates/app/assets/tour/lamp ;;
  linux-new) export STEPS="click 97,122; wait 2; click 304,777; wait 3; click 92,267; click 191,347; type first try; click 195,501; wait 6; click 92,162; wait 2; click 166,319; wait 6" PROJECT=crates/app/assets/tour/lamp ;;
  windows-new) export STEPS="click 25,93; wait 2; click 199,643; wait 3; click 20,238; click 119,318; type first try; click 90,472; wait 6; click 20,133; wait 2; click 94,290; wait 6" PROJECT=crates/app/assets/tour/lamp ;;
esac
