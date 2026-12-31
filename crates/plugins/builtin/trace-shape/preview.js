const ids = kelvin.selection();
if (ids.length === 0) return { shapes: [], facts: ["Select the traces to shape on the board"], problems: [] };
const corners = { Rounded: "round", Square: "square", Mitered: "miter", "Adaptive miter": "adaptive", Curve: "curve" }[params.corners];
if (params.ends === "Round" && corners === "round" && !params.taper) return { shapes: [], facts: ["Choose an end, a corner or a taper"], problems: [] };
const wanted = { ids, whole: params.whole, ends: params.ends.toLowerCase(), corners };
if (corners === "miter") wanted.miter = params.miter_percent;
if (corners === "adaptive" && params.height_mm > 0) wanted.height = mm(params.height_mm);
if (corners === "curve" && params.radius_mm > 0) wanted.radius = mm(params.radius_mm);
if (params.taper) {
  Object.assign(wanted, { taper_width: mm(params.taper_width_mm), from_other_end: params.other_end });
  if (params.taper_length_mm > 0) wanted.taper_length = mm(params.taper_length_mm);
}

const traces = kelvin.board.tracePlan(wanted);
const shapes = traces.flatMap((trace) => [
  ...trace.outlines.map((points) => ({ kind: "path", points, tone: "add", closed: true, fill: true })),
  ...(trace.path.length > 0 ? [{ kind: "path", points: trace.path, tone: "add", width: trace.width }] : []),
]);
const lengths = traces.map((trace) => toMm(trace.length).toFixed(2)).slice(0, 4).join(", ");
const facts = [`${traces.length === 1 ? "Trace" : `${traces.length} traces`} ${toMm(traces[0].width)} mm wide, ${lengths} mm long`];
const cuts = [...new Set(traces.flatMap((trace) => trace.cut_percent.map((cut) => `${Math.round(cut)} %`)))];
if (cuts.length > 0) facts.push(`Corners cut by ${cuts.slice(0, 6).join(", ")}`);
facts.push(traces.some((trace) => trace.outlines.length > 0) ? "Becomes a copper polygon on the same net" : "Stays a track, with arcs");
const limited = traces.reduce((sum, trace) => sum + trace.limited, 0);
return { shapes, facts, problems: limited > 0 ? [{ level: "warn", text: `${limited} ${limited === 1 ? "corner has" : "corners have"} less room than asked for` }] : [] };
