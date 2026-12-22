const word = {
  idle: "idle",
  aged: "has read the age of the lock file",
  probed: "has opened the lock file that is there",
  pcheck: "has locked the file it opened, to check it",
  locked: "holds the lock of the file it opened",
  hold: "is about to create the lock file",
  flocking: "has created the lock file, not locked it yet",
  hcheck: "has locked its new file",
  inside: "is inside",
  leaving: "is leaving",
  dead: "has died",
};

const names = ["the app", "a second Kelvin", "the Kelvin command"];
const procs = (v) => Object.keys(v.pc).map(Number);
const inside = (v) => procs(v).filter((p) => v.pc[p] === "inside");

export const title = "History lock: two processes find the same dead holder's lock";

export const state = (v) => {
  const file = v.file.exists ? "lock file there" : "no lock file";
  const who = inside(v).map((p) => names[p - 1]);
  const active = procs(v).filter((p) => v.pc[p] !== "idle" && v.pc[p] !== "dead" && v.pc[p] !== "inside");
  if (who.length > 1) return `${who.join(" and ")} are both inside`;
  const parts = [];
  if (who.length === 1) parts.push(`${who[0]} is inside`);
  for (const p of active) parts.push(`${names[p - 1]} ${word[v.pc[p]]}`);
  return `${parts.join("; ") || "nobody at the lock"} (${file})`;
};

export const group = (v) => (inside(v).length > 1 ? "broken" : "working");

export const colors = { broken: "yellow", working: "teal" };

const mover = (from, to) => Object.keys(from.pc).map(Number).find((p) => from.pc[p] !== to.pc[p]);

export const step = (action, from, to) => {
  if (action === "Tick") return null;
  const p = mover(from, to);
  const who = p ? names[p - 1] : "time";
  switch (action) {
    case "ReadAge": return `${who} reads the age of the lock file`;
    case "BOpen": return `${who} opens the lock file that is there`;
    case "BLock": return `${who} locks the file it opened`;
    case "BRemove": return `${who} removes the lock file at the path and lets go of its lock`;
    case "Create": return `${who} creates a new lock file`;
    case "HLock": return `${who} locks its new file`;
    case "Leave": return `${who} finishes and removes the lock file`;
    case "Crash": return `${who} dies`;
    default: return `${who}: ${action}`;
  }
};
