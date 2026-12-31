const ids = kelvin.selection();
if (ids.length === 0) throw new Error("select the traces to shape on the board");
const corners = { Rounded: "round", Square: "square", Mitered: "miter", "Adaptive miter": "adaptive", Curve: "curve" }[params.corners];
const wanted = { ids, whole: params.whole, ends: params.ends.toLowerCase(), corners };
if (corners === "miter") wanted.miter = params.miter_percent;
if (corners === "adaptive" && params.height_mm > 0) wanted.height = mm(params.height_mm);
if (corners === "curve" && params.radius_mm > 0) wanted.radius = mm(params.radius_mm);
if (params.taper) {
  Object.assign(wanted, { taper_width: mm(params.taper_width_mm), from_other_end: params.other_end });
  if (params.taper_length_mm > 0) wanted.taper_length = mm(params.taper_length_mm);
}

const { traces } = kelvin.apply("board_item.shape_traces", wanted).output[0];
const polygons = traces.filter((trace) => trace.made === "polygon").length;
const summary = polygons > 0 ? [`${polygons} ${polygons === 1 ? "trace is" : "traces are"} now a copper polygon`] : [`${traces.length} ${traces.length === 1 ? "trace has" : "traces have"} curved corners`];
const limited = traces.reduce((sum, trace) => sum + trace.limited, 0);
if (limited > 0) summary.push(`${limited} ${limited === 1 ? "corner" : "corners"} had less room than asked for`);
return { summary, traces };
