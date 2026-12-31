# Where desktop_check.py clicks on each runner's screen. Read a screenshot of the run and correct a point when a screen changed.
case $system-$CHECK in
  *-bots) export STEPS="wait 15; type hello; key enter; wait 40" ;;
  macos-update) grep -q '"tag_name": *"v0.3.0"' feed-old/release.json && export NO_AGENT=1 || true ;;  # its updater stops when an agent is connected (#229)
  macos-new) export STEPS="wait 6; click 537,431; wait 1; key command+k; wait 1; type trace shape; wait 1; key enter; wait 2; click 861,280; wait 2; key enter; wait 2; key command+enter; wait 2; key option+b; wait 3; click 700,300; wait 1; type CHECKED-034; key enter; wait 1; key command+s; wait 4" ;;
  windows-new) export STEPS="wait 6; click 518,441; wait 1; key ctrl+k; wait 1; type trace shape; wait 1; key enter; wait 2; click 858,261; wait 2; key enter; wait 2; key ctrl+enter; wait 2; key alt+b; wait 3; click 700,300; wait 1; type CHECKED-034; key enter; wait 1; key ctrl+s; wait 4" ;;
  *-new) export STEPS="wait 6; click 914,123; wait 1; click 600,502; wait 1; key ctrl+k; wait 1; type trace shape; wait 1; key enter; wait 2; click 1186,290; wait 2; key enter; wait 2; key ctrl+enter; wait 2; key alt+b; wait 3; click 700,300; wait 1; type CHECKED-034; key enter; wait 1; key ctrl+s; wait 4" ;;
esac
