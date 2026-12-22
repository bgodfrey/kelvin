const stale = (v) => v.shown.label !== 0 && v.shown.label !== v.ver;

export const title = "Checks panel after an edit";

export const state = (v) => {
  if (v.explicit !== 0) return "You run the check";
  if (v.job.of !== 0) return v.job.stopped ? "After-edit check stopped" : "After-edit check running";
  if (v.shown.label === 0) return "No findings yet";
  return stale(v) ? "Findings are for an older board" : "Findings are current";
};

export const group = (v) => {
  if (v.explicit !== 0 || v.job.of !== 0) return "working";
  return stale(v) ? "old" : "current";
};

export const colors = { working: "blue", old: "yellow", current: "teal" };

export const step = (action, from, to) => {
  switch (action) {
    case "Edit":
      return "you edit the board";
    case "GestureStart":
      return "you start a drag";
    case "GestureEnd":
      return "you drop the drag (an edit)";
    case "TogglePanel":
      return to.open ? "you open the Checks panel" : "you close the Checks panel";
    case "StartAfterEdit":
      return "the check starts on the new board";
    case "FinishAfterEdit":
      return from.job.stopped ? "the stopped check hands its base back" : "the check finishes";
    case "StartExplicit":
      return "you press Run";
    case "FinishExplicit":
      return "the Run finishes";
    case "MergeFills":
      return "the Run's fills join the board";
    default:
      return action;
  }
};
