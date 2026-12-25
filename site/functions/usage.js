const KEY = "phc_BNpKqnRcAsJXBKbVVfUocCVage35dpRp2L5VF6SUBkjc";
const TARGET = "https://us.i.posthog.com/batch/";
const DAY = 24 * 60 * 60 * 1000;
const count = (value) => Number.isSafeInteger(value) && value >= 0 && value <= 1e8;
const flag = (value) => typeof value === "boolean";
const version = (value) => typeof value === "string" && /^\d{1,4}\.\d{1,4}\.\d{1,4}$/.test(value);
const one = (...known) => (value) => known.includes(value);
const everywhere = {
  version,
  os: one("macos", "windows", "linux"),
  arch: one("x86_64", "aarch64"),
};
const agent = one("claude-code", "claude-desktop", "codex", "droid", "opencode", "cursor", "windsurf", "gemini", "zed", "vscode", "other");
const events = {
  app_active: { place: one("app", "mcp"), new_copy: flag, first_this_week: flag, first_this_month: flag, updated_from: version, days_since_start: count },
  app_usage: { saves: count, checks: count, exports: count, autoroutes: count },
  agent_active: { agent },
  agent_work: { agent, calls: count, errors: count, accepted: count, rejected: count },
  setup_step: { step: one("agreed", "settings_brought", "settings_incomplete", "started_fresh", "own_board", "demo_board", "first_check", "agent_asked", "agent_edit_accepted"), minutes: count },
  faults: { crashes: count, saves: count, updates: count },
  speed: { what: one("start", "open", "check"), ms: count, parts_up_to: one(50, 200, 1000, 5000, 20000, 100000) },
  autoroute: { runs: count, routed: count, failed: count },
};
const named = { agent_active: "agent", agent_work: "agent", setup_step: "step", speed: "what" };

function clean(sent, now) {
  if (typeof sent !== "object" || sent === null || !Object.hasOwn(events, sent.event)) return null;
  if (typeof sent.day !== "string" || !/^\d{4}-\d\d-\d\d$/.test(sent.day)) return null;
  const noon = Date.parse(`${sent.day}T12:00:00Z`);
  if (!(noon > now - 60 * DAY && noon < now + 2 * DAY)) return null;
  const properties = { $process_person_profile: false, $geoip_disable: true, $lib: "kelvin" };
  const known = { ...sent, [named[sent.event]]: sent.of };
  for (const [name, valid] of Object.entries({ ...everywhere, ...events[sent.event] })) {
    if (valid(known[name])) properties[name] = known[name];
  }
  return { event: sent.event, distinct_id: crypto.randomUUID(), timestamp: new Date(Math.min(noon, now)).toISOString(), properties };
}

async function limited(request) {
  const decoder = new TextDecoder();
  let text = "";
  let size = 0;
  for await (const chunk of request.body ?? []) {
    size += chunk.byteLength;
    if (size > 65536) return null;
    text += decoder.decode(chunk, { stream: true });
  }
  return text + decoder.decode();
}

export async function onRequestPost({ request }) {
  const text = await limited(request);
  if (text === null) return new Response(null, { status: 413 });
  let sent;
  try {
    sent = JSON.parse(text);
  } catch {
    return new Response(null, { status: 400 });
  }
  if (!Array.isArray(sent?.events) || sent.events.length > 120) return new Response(null, { status: 400 });
  const now = Date.now();
  const batch = sent.events.map((event) => clean(event, now)).filter(Boolean);
  if (!batch.length) return new Response(null, { status: 204 });
  const reply = await fetch(TARGET, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ api_key: KEY, batch }) });
  return new Response(null, { status: reply.ok ? 204 : 502 });
}
