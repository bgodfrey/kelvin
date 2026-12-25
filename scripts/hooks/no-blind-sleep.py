import json
import re
import sys

try:
    call = json.load(sys.stdin)
    args = call["tool_input"]
    sleep = re.match(r"\s*(?:cd [^;&\n]+(?:;|&&)\s*)?sleep((?:\s+\d*\.?\d+[smhd]?(?![\w.]))+)", args["command"])
    seconds = sum(float(n) * {"": 1, "s": 1, "m": 60, "h": 3600, "d": 86400}[unit] for n, unit in re.findall(r"(\d*\.?\d+)([smhd]?)", sleep[1])) if sleep else 0
    checked = call["tool_name"] == "Bash" and not args.get("run_in_background")
except Exception:
    sys.exit(0)

if checked and seconds >= 60:
    print(
        "Refused: a foreground command may not start with a sleep of 60 s or more. "
        "Run the job in the background (run_in_background: true) and end your turn: you are told when it ends. "
        "For a job that this session did not start, run "
        "`until <test that it ended>; do sleep 15; done; <read the result>` "
        "with run_in_background: true and end your turn.",
        file=sys.stderr,
    )
    sys.exit(2)
