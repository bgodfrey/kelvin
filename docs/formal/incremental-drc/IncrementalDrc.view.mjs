const edited = (v) => JSON.stringify(v.live) !== JSON.stringify(v.shownOf);

export const title = "Checks panel: findings after edits, update against full run";

export const state = (v) => {
  if (!v.agree) return "Shown findings differ from a full run";
  if (v.took === "none") return edited(v) ? "Board edited, nothing checked yet" : "Nothing checked yet";
  if (edited(v)) return "Board edited since the last check";
  return v.took === "updated" ? "Findings come from an update" : "Findings come from a full run";
};

export const group = (v) => {
  if (!v.agree) return "wrong";
  return edited(v) || v.took === "none" ? "waiting" : "checked";
};

export const colors = { wrong: "orange", waiting: "yellow", checked: "teal" };

export const step = (action, from, to) => {
  switch (action) {
    case "AddItem":
      return "you add a track or pad";
    case "DeleteItem":
      return "you delete a track or pad";
    case "MoveItem":
      return "you move a track or pad";
    case "SetNet":
      return "you change the net of a track or pad";
    case "SetZoneSpan":
      return "you change the outline of a zone";
    case "SetZoneNet":
      return "you change the net of a zone";
    case "SetRules":
      return "you change the design rules";
    case "ExplicitFill":
      return "you refill the zones";
    case "Check":
      return to.took === "updated" ? "the panel updates its findings after your edit" : "the panel checks the whole board";
    default:
      return action;
  }
};
