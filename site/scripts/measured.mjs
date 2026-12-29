import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const PUBLISHED_RUN = '2026-11-30T15:09:51';
const PUBLISHED_SITE = '2026-12-08';
const JETSON = 'jetson-agx-thor-baseboard';
const SPEED_JOBS = {
  'Design rule check': 'pcb drc',
  'Load the board': 'phase board-load',
  'Gerber export': 'pcb export gerbers',
  'Design rule check with zone refill': 'pcb drc --refill-zones',
  'Electrical rule check': 'sch erc',
  'Zone fill': 'phase zone-fill',
};
const MEMORY_JOBS = {
  'Electrical rule check': 'sch erc',
  'Netlist export': 'sch export netlist',
  'Design rule check': 'pcb drc',
};
const BOARD_PHRASES = {
  [JETSON]: 'the Jetson AGX Thor baseboard',
  'vme-wren': 'the VME Wren board',
  video: 'the video board',
  'kit-dev-coldfire-xilinx_5213': 'the ColdFire and Xilinx kit',
  pic_programmer: 'the PIC programmer',
  complex_hierarchy: 'the complex hierarchy schematic',
};
const WORDS = ['zero', 'one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight', 'nine', 'ten'];
const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

const fail = (message) => {
  throw new Error(message);
};
const word = (n) => WORDS[n] ?? String(n);
const figure = (v) => (v >= 10 ? v.toFixed(1) : v.toFixed(2));
const mb = (bytes) => Math.round(bytes / 1048576);
const longDate = (iso) => {
  const [year, month, day] = iso.slice(0, 10).split('-').map(Number);
  return `${day} ${MONTHS[month - 1]} ${year}`;
};
const grouped = (n) => n.toLocaleString('en-US');
const median = (values) => {
  const s = [...values].sort((a, b) => a - b);
  const m = s.length >> 1;
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
};
const shortName = (job) => job.replace(/^phase /, '');
const key = (job, board) => `${shortName(job)} | ${board}`;

function swap(text, pattern, replacement) {
  if (!pattern.test(text)) fail(`the text no longer holds ${pattern}: "${text.slice(0, 80)}"`);
  return text.replace(pattern, () => replacement);
}

function verifySamples({ rows, runs, first_per_measured_pair: order }) {
  const same = (a, b) => Number.isFinite(a) && Number.isFinite(b) && a > 0 && Math.abs(a - b) <= Math.abs(b) * 1e-12;
  if (!Number.isInteger(runs) || runs < 1) fail('missing timed runs');
  if (order && (order.length !== runs || order.some((side, i) => side !== (i % 2 ? 'kelvin' : 'kicad')))) fail('unexpected timing order');
  const seen = new Set();
  for (const row of rows) {
    const name = key(row.job, row.board);
    if (seen.has(name)) fail(`duplicate timing for ${name}`);
    seen.add(name);
    for (const side of ['kelvin', 'kicad']) {
      const { runs_s: samples, median_s: reported, status } = row[side];
      if (status !== 'ok') {
        if (reported !== null) fail(`${name} has a median for a failed run`);
        continue;
      }
      const expected = side === 'kicad' && row.kind === 'derived' ? 1 : runs;
      if (!Array.isArray(samples) || samples.length !== expected || !samples.every((s) => Number.isFinite(s) && s > 0)) fail(`${name} has invalid ${side} samples`);
      if (!same(reported, median(samples))) fail(`${name} has an incorrect ${side} median`);
    }
    const good = row.kelvin.status === 'ok' && row.kicad.status === 'ok';
    if (good ? !same(row.ratio, row.kelvin.median_s / row.kicad.median_s) : row.ratio !== null) fail(`${name} has an incorrect time ratio`);
    if (good && row.kind === 'process') {
      const valid = [row.kelvin, row.kicad].every(({ peak_bytes }) => Number.isSafeInteger(peak_bytes) && peak_bytes > 0);
      if (!valid || !same(row.memory_ratio, row.kelvin.peak_bytes / row.kicad.peak_bytes)) fail(`${name} has an incorrect peak memory ratio`);
    }
  }
}

export function gate({ scoreboard, markdown, inputs, published }) {
  const holes = [];
  const walk = (value, path) => {
    if (value === null || value === '') holes.push(path);
    else if (typeof value === 'object') for (const [k, v] of Object.entries(value)) walk(v, path ? `${path}.${k}` : k);
  };
  walk(inputs, '');
  if (holes.length) fail(`measured.json is not filled in: ${holes.join(', ')}`);

  if (!(scoreboard.date > PUBLISHED_RUN)) fail(`scoreboard.json is the published run of ${PUBLISHED_RUN} or older; run the benchmark again`);
  if (inputs.scoreboard.date !== scoreboard.date || inputs.scoreboard.head !== scoreboard.head) {
    fail(`measured.json signs off another run; scoreboard.json is date ${scoreboard.date}, head ${scoreboard.head}`);
  }
  if (!markdown.includes(`- Date: ${scoreboard.date} `)) fail('scoreboard.md and scoreboard.json come from different runs');
  if (markdown.includes('come from the run of')) fail('the run reused process rows of an earlier run (--reuse)');
  if (markdown.includes('- Cut: ')) fail('the run is a cut (--job or --board)');

  if (scoreboard.quiet_check !== true) fail('rerun the timing suite with --quiet-check');
  verifySamples(scoreboard);
  for (const r of scoreboard.rows) {
    if (r.ratio == null) continue;
    const kc = r.kicad.counts ?? {};
    const kv = r.kelvin.counts ?? {};
    const fields = new Set(Object.keys(kc));
    if (r.kind === 'process') {
      Object.keys(kv).forEach((name) => fields.add(name));
      if (r.job.startsWith('pcb drc') || r.job === 'sch erc') fields.add('violations');
    }
    fields.delete('bytes');
    for (const name of fields) {
      if (!Number.isInteger(kc[name]) || kc[name] !== kv[name]) {
        fail(`${key(r.job, r.board)} has different ${name} counts. KiCad ${kc[name]}, Kelvin ${kv[name]}.`);
      }
    }
  }
  const present = new Set(scoreboard.rows.map((r) => key(r.job, r.board)));
  const absent = published.every.filter((r) => !present.has(key(r.job, r.board)));
  if (absent.length) fail(`the run lacks published rows: ${absent.map((r) => key(r.job, r.board)).join('; ')}`);

  for (const name of ['idle_memory', 'agent_tokens', 'frame_cpu', 'rust_lines']) {
    const { date, ...rest } = inputs[name].source;
    if (!(/^\d{4}-\d{2}-\d{2}/.test(date) && date.slice(0, 10) > PUBLISHED_SITE)) {
      fail(`${name}.source.date must be an ISO date after ${PUBLISHED_SITE}: a value from before it is the old measurement (${rest.commit ?? rest.report})`);
    }
  }
  const numbers = [
    inputs.idle_memory.kicad_mb,
    inputs.idle_memory.kelvin_mb,
    inputs.idle_memory.runs,
    inputs.agent_tokens.tasks,
    inputs.agent_tokens.kelvin,
    inputs.agent_tokens.kicad,
    inputs.frame_cpu.ms,
    inputs.frame_cpu.p95_ms,
    inputs.rust_lines.count,
  ];
  if (!numbers.every((n) => typeof n === 'number' && Number.isFinite(n) && n > 0)) fail('every measured value in measured.json must be a positive number');
}

export function derive({ scoreboard, inputs, published, ops }) {
  const rows = scoreboard.rows;
  const copy = structuredClone(published.copy);
  let llms = published.llms;

  const broken = rows.filter((r) => r.kelvin.status !== 'ok' || r.kelvin.median_s == null);
  if (broken.length) fail(`Kelvin did not finish: ${broken.map((r) => key(r.job, r.board)).join('; ')}`);
  const compared = rows.filter((r) => r.ratio !== null);
  const slower = compared.filter((r) => !(r.ratio < 1));
  if (slower.length) fail(`Kelvin is not faster on: ${slower.map((r) => `${key(r.job, r.board)} (${r.ratio.toFixed(3)})`).join('; ')}. The page says it is faster on all jobs; change the claim first.`);

  const at = (job) => {
    const row = rows.find((r) => r.job === job && r.board === JETSON);
    if (!row || row.ratio === null) fail(`no comparable ${job} row for ${JETSON}`);
    return row;
  };
  const speedup = (r) => r.kicad.median_s / r.kelvin.median_s;
  const processes = compared.filter((r) => r.kind === 'process');
  const typical = median(processes.map(speedup)).toFixed(1);
  const memoryRatios = processes.filter((r) => r.memory_ratio !== null).map((r) => r.memory_ratio);
  if (!memoryRatios.length) fail('the run has no peak memory');
  const saved = Math.round((1 - median(memoryRatios)) * 100);
  if (!(saved > 0)) fail('The median peak memory saving must be positive after rounding. Change the claim first.');

  const date = longDate(scoreboard.date);
  const cpu = scoreboard.cpu.replace(/\((R|TM)\)/g, '').replace(/\b\d+th Gen /, '');
  const runs = scoreboard.runs === 1 ? 'one timed run' : `median of ${scoreboard.runs} timed runs`;
  const load = scoreboard.compilers_at_start.match(/^(\d+) rustc\.exe, (\d+) cargo\.exe \((\d+) of them runs this bench\), (\d+) kelvin\*\.exe$/) ?? fail(`unknown compilers_at_start: ${scoreboard.compilers_at_start}`);
  const [rustc, cargo, own, kelvins] = load.slice(1).map(Number);
  const quiet = rustc + cargo - own > 0 ? 'Compilers were active at the start.' : kelvins > 0 ? 'Other Kelvin processes were running at the start.' : 'No compiler was running at the start.';
  const provenanceText = (text) => {
    let out = swap(text, /on an? [^,]*?(?= with Windows)/, `on an ${cpu}`);
    out = swap(out, /(one timed run|median of \d+ timed runs)(?= (per|for each) job)/, runs);
    out = swap(out, /on \d{1,2} [A-Z][a-z]+ \d{4}/, `on ${date}`);
    return swap(out, /(Compilers were active|Other Kelvin processes were running|No compiler was running) at the start\./, quiet);
  };

  copy.speed.h2 = swap(copy.speed.h2, /\d+(?=\s+measured)/, String(compared.length));
  copy.speed.footnote = provenanceText(copy.speed.footnote);
  for (const row of copy.speed.rows) {
    const r = at(SPEED_JOBS[row.job] ?? fail(`no scoreboard job for speed row ${row.job}`));
    row.kicad = Number(figure(r.kicad.median_s));
    row.kelvin = Number(figure(r.kelvin.median_s));
    row.times = Math.round(speedup(r));
  }

  const memory = (job) => {
    const r = at(job);
    if (!r.kicad.peak_bytes || !r.kelvin.peak_bytes) fail(`no peak memory for ${job}`);
    if (!(r.kelvin.peak_bytes < r.kicad.peak_bytes)) fail(`Kelvin does not use less memory on ${job}; change the claim first`);
    return { kicad_mb: mb(r.kicad.peak_bytes), kelvin_mb: mb(r.kelvin.peak_bytes) };
  };
  const idle = inputs.idle_memory;
  if (!(idle.kelvin_mb < idle.kicad_mb)) fail('Kelvin does not use less idle memory; change the claim first');
  copy.memory.h2 = `${Math.round((1 - idle.kelvin_mb / idle.kicad_mb) * 100)}% less memory.`;
  copy.memory.sub = swap(copy.memory.sub, /median of \d+ runs?/, `median of ${idle.runs} ${idle.runs === 1 ? 'run' : 'runs'}`);
  Object.assign(copy.memory.pair, { kicad_mb: Math.round(idle.kicad_mb), kelvin_mb: Math.round(idle.kelvin_mb) });
  for (const row of copy.memory.rows) Object.assign(row, memory(MEMORY_JOBS[row.job] ?? fail(`no scoreboard job for memory row ${row.job}`)));

  const tokens = inputs.agent_tokens;
  const fewer = ((1 - tokens.kelvin / tokens.kicad) * 100).toFixed(1);
  if (!(Number(fewer) > 0)) fail('Kelvin did not use fewer tokens; change the claim first');
  copy.agents.stats[0].value = fewer;
  copy.agents.benchmark = `Claude Sonnet 5.5 completed all ${word(tokens.tasks)} tasks with both tools.`;
  copy.agents.report = tokens.source.report;
  const gerbers = at('pcb export gerbers');
  copy.agents.stats[1].value = String(Math.round(speedup(gerbers)));
  for (const line of copy.agents.lines) line.s = Number(figure((line.side === 'kicad' ? gerbers.kicad : gerbers.kelvin).median_s));
  const frame = inputs.frame_cpu;
  copy.views.stat = `Pan and zoom on a Mac mini M4 took ${frame.ms} ms median, ${frame.p95_ms} ms at the 95th percentile per frame on the CPU.`;

  const lines = grouped(Math.round(inputs.rust_lines.count / 1000) * 1000);
  const alts = copy.alts;
  alts['hero.sub'][0] = swap(swap(alts['hero.sub'][0], /\d+(?=\s+measured)/, String(compared.length)), /[\d.]+×/, `${typical}×`);
  alts['speed.h2'][0] = swap(alts['speed.h2'][0], /\d+(?=\s+jobs)/, String(compared.length));
  alts['speed.h2'][1] = swap(alts['speed.h2'][1], /[\d.]+×/, `${typical}×`);
  alts['memory.h2'][0] = swap(alts['memory.h2'][0], /\d+%/, `${saved}%`);
  const open = memory('sch upgrade (load only)');
  alts['memory.h2'][1] = `${open.kelvin_mb} MiB where KiCad peaks at ${open.kicad_mb} MiB.`;
  alts['open.h2'][0] = swap(alts['open.h2'][0], /[\d,]+(?=\s+lines)/, lines);
  copy.faq.items[0].a = swap(copy.faq.items[0].a, /[\d,]+(?=\s+lines)/, lines);

  const opName = (job) => copy.every.ops[ops.find(([, jobs]) => jobs.includes(job))?.[0]] ?? fail(`every-ops.json has no operation for ${job}`);
  copy.every.failed = rows
    .filter((r) => r.ratio === null)
    .map((r) => {
      const board = BOARD_PHRASES[r.board] ?? r.board;
      const done = `Kelvin finished in ${figure(r.kelvin.median_s)}\u00a0s.`;
      const name = opName(shortName(r.job));
      if (r.kicad.status === 'timeout') return `${name} of ${board} hit the ${scoreboard.timeout_s}\u00a0s timeout in KiCad. ${done}`;
      if (r.missing) return `${name} of ${board} has no KiCad time, because the difference of process times was not above zero. ${done}`;
      return `${name} of ${board} exited with an error in KiCad. ${done}`;
    });

  const every = rows.map((r) => {
    opName(shortName(r.job));
    return {
      job: shortName(r.job),
      kind: r.kind,
      board: r.board,
      kicad: r.kicad.median_s ?? null,
      kelvin: r.kelvin.median_s,
      ratio: r.ratio,
      ...(r.kind === 'process' && r.memory_ratio != null && r.ratio != null
        ? { peak: { kelvin: r.kelvin.peak_bytes, kicad: r.kicad.peak_bytes } }
        : {}),
      status: r.kicad.status ?? 'n/a',
    };
  });

  llms = provenanceText(llms);
  llms = swap(llms, /Of \d+ rows, \d+ had/, `Of ${rows.length} rows, ${compared.length} had`);
  llms = swap(llms, /across \d+ whole processes was [\d.]+×/, `across ${processes.length} whole processes was ${typical}×`);
  llms = swap(llms, /^Claude Sonnet 5\.5 completed .*$/m,
    `${copy.agents.benchmark} It used ${grouped(tokens.kelvin)} tokens with Kelvin and ${grouped(tokens.kicad)} with KiCad, including cache reads. ` +
    `That’s ${fewer}% fewer tokens overall. Kelvin ran on ${longDate(tokens.source.date)}, KiCad on ${longDate(tokens.source.kicad_date)}. [Results by task](https://github.com/hridaya423/kelvin/blob/main/${copy.agents.report})`);
  for (const [label, job] of Object.entries(SPEED_JOBS)) {
    const r = at(job);
    const cell = label.replace(/[()]/g, '\\$&');
    llms = swap(llms, new RegExp(`(?<=\\| ${cell}( \\(in-process timer\\))? \\|)[^\\n]*`), ` ${figure(r.kicad.median_s)} s | ${figure(r.kelvin.median_s)} s |`);
  }

  return { copy, every, llms };
}

export function everyText(every) {
  const row = (r) => `{\n${Object.entries(r).map(([k, v]) => `${JSON.stringify(k)}: ${JSON.stringify(v)}`).join(',\n')}\n}`;
  return `[\n${every.map(row).join(',\n')}\n]`;
}

function layoutFaults(every, layout, ops) {
  const faults = [];
  const seen = layout.ops.flatMap((o) => o.runs);
  if (new Set(seen).size !== every.length || seen.length !== every.length) faults.push('rows');
  for (const o of layout.ops) {
    const jobs = ops.find(([id]) => id === o.id)?.[1] ?? [];
    const runs = o.runs.map((i) => every[i]);
    const gains = runs.filter((r) => r?.ratio).map((r) => 1 / r.ratio);
    if (runs.some((r) => !r || !jobs.includes(r.job)) || !gains.length) faults.push(o.id);
    else if ([[o.min, Math.min(...gains)], [o.median, median(gains)], [o.max, Math.max(...gains)]].some(([a, b]) => Math.abs(a - b) > 0.011)) faults.push(o.id);
  }
  return faults;
}

function main([mode = 'write']) {
  if (mode !== 'write' && mode !== '--check') fail('usage: measured.mjs [--check]');

  const site = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
  const read = (path) => readFileSync(site(path), 'utf8');
  const json = (path) => JSON.parse(read(path));
  const scoreboardText = read('../docs/speed/scoreboard.json');
  const scoreboard = JSON.parse(scoreboardText);
  const inputs = json('measured.json');
  const published = { copy: json('src/content/copy.json'), every: json('src/content/every.json'), llms: read('seo/llms-full.txt') };
  const ops = json('src/content/every-ops.json');

  gate({ scoreboard, markdown: read('../docs/speed/scoreboard.md'), inputs, published });
  const out = derive({ scoreboard, inputs, published, ops });
  const files = {
    'src/content/copy.json': `${JSON.stringify(out.copy, null, 2)}\n`,
    'src/content/every.json': everyText(out.every),
    'seo/llms-full.txt': out.llms,
    'measured.provenance.json': `${JSON.stringify(
      {
        scoreboard: {
          file: 'docs/speed/scoreboard.json',
          sha256: createHash('sha256').update(scoreboardText).digest('hex'),
          date: scoreboard.date,
          head: scoreboard.head,
          cpu: scoreboard.cpu,
          runs: scoreboard.runs,
          compilers_at_start: scoreboard.compilers_at_start,
          command: scoreboard.command,
        },
        manual: inputs,
      },
      null,
      2,
    )}\n`,
  };

  if (mode === 'write') {
    for (const [path, text] of Object.entries(files)) writeFileSync(site(path), text);
    console.log(`wrote ${Object.keys(files).join(', ')}`);
    console.log('next: python3 bake/scenes.py speed memory && node scripts/measured.mjs --check');
    return;
  }
  const stale = Object.entries(files).filter(([path, text]) => {
    try {
      return read(path) !== text;
    } catch (error) {
      if (error.code === 'ENOENT') return true;
      throw error;
    }
  });
  const faults = layoutFaults(out.every, json('src/content/every-layout.json'), ops);
  if (stale.length) fail(`not up to date: ${stale.map(([path]) => path).join(', ')}`);
  if (faults.length) fail(`every-layout.json does not match every.json (${faults.join(', ')}); run python3 bake/scenes.py speed memory`);
  console.log('the site matches the scoreboard and measured.json');
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(`measured: ${error.message}`);
    process.exitCode = 1;
  }
}
