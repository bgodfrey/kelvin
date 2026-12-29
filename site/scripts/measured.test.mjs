import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { derive, gate } from './measured.mjs';

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), 'utf8');
const json = (path) => JSON.parse(read(path));
const published = { copy: json('src/content/copy.json'), every: json('src/content/every.json'), llms: read('seo/llms-full.txt') };
const ops = json('src/content/every-ops.json');
const MIB = 1048576;
const JETSON = 'jetson-agx-thor-baseboard';

const side = (median_s, mib) => ({ counts: { violations: 0 }, runs_s: [median_s, median_s, median_s], median_s, peak_bytes: mib * MIB, status: 'ok' });

function run() {
  const rows = published.every.map((r) => ({
    job: r.kind === 'process' ? r.job : `phase ${r.job}`,
    board: r.board,
    kind: r.kind,
    ratio: 0.1,
    memory_ratio: r.kind === 'process' ? 0.25 : null,
    kicad: side(20, 400),
    kelvin: side(2, 100),
    missing: null,
  }));
  for (const row of rows) if (row.kind === 'derived') row.kicad.runs_s = [row.kicad.median_s];
  const row = (job, board) => rows.find((r) => r.job === job && r.board === board);
  Object.assign(row('pcb export gerbers', JETSON), { ratio: 2 / 30, kicad: side(30, 400) });
  Object.assign(row('pcb export step', 'video'), { ratio: null, memory_ratio: null, kicad: { median_s: null, runs_s: [], peak_bytes: null, status: 'timeout' } });
  return {
    date: '2027-01-05T10:00:00',
    head: 'abc1234',
    cpu: 'Intel(R) Core(TM) i7-1',
    quiet_check: true,
    runs: 3,
    timeout_s: 300,
    compilers_at_start: '0 rustc.exe, 1 cargo.exe (1 of them runs this bench), 0 kelvin*.exe',
    rows,
  };
}

const source = { date: '2027-01-05', commit: 'abc1234', command: 'measured by hand' };
const inputs = () => ({
  scoreboard: { date: '2027-01-05T10:00:00', head: 'abc1234' },
  idle_memory: { kicad_mb: 600, kelvin_mb: 200, runs: 5, source },
  agent_tokens: { tasks: 7, kelvin: 10000, kicad: 26000, source: { date: source.date, kicad_date: source.date, report: 'docs/agent-test.md' } },
  frame_cpu: { ms: 1.9, p95_ms: 12.4, source },
  rust_lines: { count: 912345, source },
});

test('contract: every measured figure on the site comes from the new run, and a second pass changes nothing', () => {
  const scoreboard = run();
  const out = derive({ scoreboard, inputs: inputs(), published, ops });
  const n = scoreboard.rows.length - 1;
  const { speed, memory, agents, views, alts, every, faq } = out.copy;

  assert.equal(speed.h2, `Faster on all ${n} measured jobs.`);
  assert.match(speed.footnote, /on an Intel Core i7-1 with Windows, median of 3 timed runs per job after a warm-up, on 5 January 2027\. No compiler was running/);
  assert.deepEqual(speed.rows.map((r) => [r.kicad, r.kelvin, r.times]), [[20, 2, 10], [20, 2, 10], [30, 2, 15], [20, 2, 10], [20, 2, 10], [20, 2, 10]]);
  assert.equal(memory.h2, '67% less memory.');
  assert.match(memory.sub, /median of 5 runs\./);
  assert.deepEqual([memory.pair.kicad_mb, memory.pair.kelvin_mb], [600, 200]);
  assert.deepEqual(memory.rows.map((r) => [r.kicad_mb, r.kelvin_mb]), [[400, 100], [400, 100], [400, 100]]);
  assert.deepEqual(agents.stats[0], { value: '61.5', unit: '%', label: 'fewer tokens than KiCad' });
  assert.equal(agents.stats[1].value, '15');
  assert.match(agents.benchmark, /all seven tasks/);
  assert.doesNotMatch(JSON.stringify([agents, alts]), /--full-tools|default tools|tools by default/);
  assert.deepEqual(agents.lines.map((l) => l.s), [30, 2]);
  assert.match(views.stat, /1\.9\s+ms median, 12\.4\s+ms at the 95th percentile/);
  assert.match(alts['hero.sub'][0], new RegExp(`all ${n} measured jobs, 10\\.0× faster on median`));
  assert.match(alts['memory.h2'][0], /^75% less/);
  assert.match(alts['memory.h2'][1], /^100\s+MiB where KiCad peaks at 400\s+MiB/);
  assert.match(alts['open.h2'][0], /About 912,000 lines/);
  assert.match(faq.items[0].a, /about 912,000 lines/);
  assert.deepEqual(every.failed.map((t) => t.replaceAll(' ', ' ')), ['STEP export of the video board hit the 300 s timeout in KiCad. Kelvin finished in 2.00 s.']);
  assert.match(out.llms, /\| Gerber export \| 30\.0 s \| 2\.00 s \|/);
  assert.match(out.llms, /\| Zone fill \(in-process timer\) \| 20\.0 s \| 2\.00 s \|/);
  assert.match(out.llms, /10,000 tokens with Kelvin and 26,000 with KiCad/);
  assert.doesNotMatch(out.llms, /lists \d+ tools/);
  assert.equal(out.every.length, scoreboard.rows.length);
  const gerber = out.every.find((r) => r.job === 'pcb export gerbers' && r.board === JETSON);
  assert.equal(1 / gerber.ratio, 15);

  assert.deepEqual(derive({ scoreboard, inputs: inputs(), published: out, ops }), out);
});

test('contract: the site includes every task in the linked token comparison', () => {
  const tokens = json('measured.json').agent_tokens;
  const report = read(`../${tokens.source.report}`);
  const tasks = [...report.matchAll(/^\| (\d+(?:, \d+)*) · [^|]+\| ([\d,]+) \| ([\d,]+) \|/gm)];
  const sum = (column) => tasks.reduce((total, row) => total + Number(row[column].replaceAll(',', '')), 0);
  assert.equal(new Set(tasks.flatMap((row) => row[1].split(', '))).size, tokens.tasks);
  assert.equal(sum(2), tokens.kelvin);
  assert.equal(sum(3), tokens.kicad);
  assert.equal(published.copy.agents.report, tokens.source.report);
});

test('contract: a run that disproves a speed, memory or token claim publishes nothing', () => {
  const slower = run();
  slower.rows[0].ratio = 1.2;
  assert.throws(() => derive({ scoreboard: slower, inputs: inputs(), published, ops }), /not faster on/);

  const heavier = run();
  heavier.rows.find((r) => r.job === 'pcb drc' && r.board === JETSON).kelvin.peak_bytes = 500 * MIB;
  assert.throws(() => derive({ scoreboard: heavier, inputs: inputs(), published, ops }), /less memory on pcb drc/);

  for (const mib of [500, 400, 399]) {
    const medianRun = run();
    for (const row of medianRun.rows) {
      if (row.kind !== 'process' || row.ratio === null || row.board === JETSON) continue;
      row.kelvin.peak_bytes = mib * MIB;
      row.memory_ratio = row.kelvin.peak_bytes / row.kicad.peak_bytes;
    }
    assert.throws(() => derive({ scoreboard: medianRun, inputs: inputs(), published, ops }), /median peak memory saving/);
  }

  const tied = inputs();
  tied.agent_tokens.kelvin = tied.agent_tokens.kicad;
  assert.throws(() => derive({ scoreboard: run(), inputs: tied, published, ops }), /fewer tokens/);
});

test('contract: only a new, whole, signed-off run with fresh manual values passes the gate', () => {
  const good = () => ({ scoreboard: run(), markdown: '- Date: 2027-01-05T10:00:00 (UTC)\n', inputs: inputs(), published });
  const refused = (change, why) => {
    const args = good();
    change(args);
    assert.throws(() => gate(args), why);
  };
  gate(good());
  refused((a) => (a.scoreboard.quiet_check = false), /quiet-check/);
  refused((a) => a.scoreboard.rows.push(a.scoreboard.rows[0]), /duplicate/);
  refused((a) => a.scoreboard.rows[0].kelvin.runs_s.pop(), /samples/);
  refused((a) => (a.scoreboard.rows[0].kelvin.median_s /= 2), /median/);
  refused((a) => (a.scoreboard.rows[0].ratio = null), /ratio/);
  refused((a) => (a.scoreboard.rows[0].ratio /= 2), /ratio/);
  refused((a) => (a.scoreboard.rows.find((r) => r.memory_ratio).memory_ratio /= 2), /peak memory/);
  refused((a) => (a.scoreboard.rows.find((r) => r.memory_ratio).kicad.peak_bytes = null), /peak memory/);
  refused((a) => (a.scoreboard.rows[0].kelvin.runs_s[0] = -1), /samples/);
  refused((a) => (a.scoreboard.first_per_measured_pair = ['kicad', 'kicad', 'kicad']), /order/);
  refused((a) => {
    a.scoreboard.rows[0].kicad.counts = { violations: 41 };
    a.scoreboard.rows[0].kelvin.counts = { violations: 0 };
  }, /different violations/);
  refused((a) => (a.scoreboard.date = a.inputs.scoreboard.date = '2026-11-30T15:09:51'), /published run/);
  refused((a) => (a.inputs.scoreboard.head = 'fff0000'), /another run/);
  refused((a) => (a.inputs.agent_tokens.kicad = null), /not filled in: agent_tokens\.kicad/);
  refused((a) => (a.inputs.rust_lines.source = { ...source, date: '2026-12-08' }), /old measurement/);
  refused((a) => (a.markdown += '- The `process` rows come from the run of yesterday\n'), /--reuse/);
  refused((a) => (a.markdown += '- Cut: job `drc`, board `all`\n'), /cut/);
  refused((a) => a.scoreboard.rows.pop(), /lacks published rows/);
});

test('guide pages repeat the measured figures that copy.json and llms-full.txt publish', () => {
  const llms = published.llms;
  const copy = published.copy;
  const [, jobs] = llms.match(/Of \d+ rows, (\d+) had comparable times/);
  const [, processes, speedup] = llms.match(/median speedup across (\d+) whole processes was ([\d.]+)×/);
  const drc = copy.speed.rows.find((r) => r.job === 'Design rule check');
  const tokens = copy.agents.stats.find((s) => s.label.includes('tokens')).value;
  const expected = {
    'speed/index.html': [`all ${jobs} comparable jobs`, `${processes} whole commands`, `median speedup was <strong>${speedup}×</strong>`, `${drc.kicad.toFixed(1)} s`, `${drc.kelvin} s`, `${copy.memory.pair.kicad_mb} MiB`, `${copy.memory.pair.kelvin_mb} MiB`],
    'kicad/index.html': [`all ${jobs} timing comparisons`, `${processes} full commands`, `median speedup was ${speedup}×`, `${drc.kicad.toFixed(1)} seconds`, `${drc.kelvin} seconds`, `${copy.memory.pair.kelvin_mb} MiB and KiCad used ${copy.memory.pair.kicad_mb} MiB`],
    'mcp/index.html': [`${tokens}% fewer`, Number(json('measured.json').agent_tokens.kelvin).toLocaleString('en-US'), Number(json('measured.json').agent_tokens.kicad).toLocaleString('en-US')],
  };
  for (const [page, figures] of Object.entries(expected)) {
    const html = read(page);
    for (const figure of figures) assert.ok(html.includes(figure), `${page} lacks "${figure}"; update it from the latest measured run`);
  }
});
