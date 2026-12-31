export const title = "Claims on one project lock";

const label = (v, p) => {
  const st = v.st[p];
  const pc = v.pc[p];
  if (st === "valid") return "Owns the lock";
  if (st === "releasing") return "Giving the lock back";
  if (st === "released") return "Gave the lock back";
  if (st === "refused") return "Refused: another process holds it";
  if (st === "crashed") return "Died";
  if (pc === "start") return "Not started";
  if (pc.startsWith("probe")) return "Asking whether a live process holds it";
  if (pc.startsWith("r")) return "Taking a dead owner's lock over";
  if (pc.startsWith("t") || pc.startsWith("c")) return "Creating the lock file";
  if (pc.startsWith("ov")) return "Writing over the lock file";
  return "Finishing the claim";
};

export const state = (v) => Object.fromEntries(Object.keys(v.st).map((p) => [p, label(v, p)]));

export const group = (v) => {
  const owners = Object.keys(v.st).filter((p) => v.st[p] === "valid").length;
  return owners > 1 ? "two" : owners === 1 ? "one" : "none";
};

export const colors = { none: "yellow", one: "teal", two: "orange" };

export const step = (action, from, to) => {
  switch (action) {
    case "Start":
      return "a process starts and tries to create the lock file";
    case "Probe1":
    case "Probe2":
    case "Probe3":
      return "a process asks whether a live process holds the lock";
    case "RelDrop":
    case "RelOpen":
    case "RelLock":
    case "RelRemove":
    case "RelEnd":
      return "a process gives the lock back";
    case "Crash":
      return "a process dies";
    default:
      return "a process takes a step of its claim";
  }
};
