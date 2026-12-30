const wanted = { net: params.net, spacing: mm(params.spacing_mm) };
if (params.offset_mm > 0) wanted.offset = mm(params.offset_mm);
if (params.diameter_mm > 0 && params.drill_mm > 0) Object.assign(wanted, { diameter: mm(params.diameter_mm), drill: mm(params.drill_mm) });

if (params.along === "Selected trace") {
  const selected = kelvin.selection();
  if (selected.length !== 1) throw new Error("Select one trace on the board");
  wanted.trace = selected[0];
}
const zones = params.along === "Zones" ? kelvin.board.pours(params.net) : [null];
const plans = zones.map((zone) => kelvin.board.stitchPlan(zone ? { ...wanted, zone: zone.id } : wanted));
const shapes = [];
let fits = 0;
let blocked = 0;
const taken = [];
const apart = (diameter, clearance) => (x, y) => taken.every(([tx, ty]) => Math.hypot(x - tx, y - ty) >= diameter + clearance);
for (const plan of plans) {
  const via = Math.round(plan.diameter / 2);
  const free = apart(plan.diameter, plan.clearance);
  for (const [x, y, room] of plan.places) {
    if (room && free(x, y)) {
      taken.push([x, y]);
      fits += 1;
      shapes.push({ kind: "circle", at: [x, y], radius: via + plan.clearance, tone: "halo" });
      shapes.push({ kind: "circle", at: [x, y], radius: via, tone: "add", fill: true });
    } else if (!room) {
      blocked += 1;
      shapes.push({ kind: "circle", at: [x, y], radius: via, tone: "blocked" });
    }
  }
}
const first = plans[0];
return {
  shapes,
  facts: [
    `${fits} ${fits === 1 ? "place has" : "places have"} room, ${blocked} ${blocked === 1 ? "does" : "do"} not`,
    `Via ${toMm(first.diameter)} / ${toMm(first.drill)} mm, ring of ${toMm(first.clearance)} mm clearance`,
    ...Array.from(new Set(first.blocked.map((gap) => gap.reason)), (reason) => `Blocked by ${reason}`),
    "Kelvin checks every via against the board rules when you run the tool.",
  ],
  problems: fits === 0 ? [{ level: "warn", text: "No room for a via at this spacing and offset" }] : [],
};
