if ((params.diameter_mm > 0) !== (params.drill_mm > 0)) throw new Error("give both a via diameter and a drill, or leave both at 0");
const wanted = { net: params.net, spacing: mm(params.spacing_mm) };
if (params.offset_mm > 0) wanted.offset = mm(params.offset_mm);
if (params.diameter_mm > 0) Object.assign(wanted, { diameter: mm(params.diameter_mm), drill: mm(params.drill_mm) });

if (params.along === "Selected trace") {
  const selected = kelvin.selection();
  if (selected.length !== 1) throw new Error("Select one trace on the board");
  wanted.trace = selected[0];
  wanted.along = "trace";
}
const zones = params.along === "Zones" ? kelvin.board.pours(params.net) : [null];
const runs = zones.map((zone) => kelvin.apply("board.stitch_vias", zone ? { ...wanted, along: "zone", zone: zone.id } : wanted).output[0]);
const total = (key) => runs.reduce((sum, run) => sum + run[key], 0);
const blocked = runs.flatMap((run) => run.blocked || []);
const reasons = Array.from(new Set(blocked.map((gap) => gap.reason)), (reason) => `Blocked by ${reason}`);
if (total("placed") === 0) {
  const gave = runs.some((run) => run.gave_up) ? "; the DRC still found new violations after the last round" : "";
  throw new Error(`no place took a via of net ${params.net}: ${total("places_tried")} tried, ${total("skipped_without_room")} without room, ${total("removed_by_drc")} taken out by DRC${gave}`);
}
return {
  summary: [`${total("placed")} vias placed on ${params.net}`, `${total("places_tried")} places tried, ${total("skipped_without_room")} without room, ${total("removed_by_drc")} taken out by DRC`, ...reasons],
  blocked,
  placed: total("placed"),
  tried: total("places_tried"),
  without_room: total("skipped_without_room"),
  removed_by_drc: total("removed_by_drc"),
  via_mm: [toMm(runs[0].diameter), toMm(runs[0].drill)],
  drc_before: runs[0].violations_before,
  drc_after: runs[runs.length - 1].violations_after,
};
