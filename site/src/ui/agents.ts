import copy from '../content/copy.json';
import { el, link, REPO, svg } from './dom';

const tasks: [string, number, number][] = [
  ['Create a library part', 40695, 48855],
  ['Design two boards', 220291, 1708641],
  ['Check fabrication files', 33162, 16931],
  ['Run a simulation', 31241, 28354],
  ['Route a board', 32337, 214841],
  ['Configure a board', 67864, 70070],
  ['Review a design', 78726, 246954],
];

export function buildAgents(): HTMLElement {
  const c = copy.agents;
  const sec = el('section', 'chapter rail');
  sec.id = 'agents';
  const heading = el('h2');
  heading.append(el('span', 'copper', c.stats[0].value + '%'), ' fewer tokens.');
  const totals = [tasks.reduce((sum, t) => sum + t[1], 0), tasks.reduce((sum, t) => sum + t[2], 0)];
  const chart = el('div', 'tokens');
  const unit = 10000;
  const rows = 5;
  const width = Math.ceil(Math.max(...totals) / unit / rows) * 14;
  ['Kelvin', 'KiCad'].forEach((brand, i) => {
    const track = el('div', 'token-row');
    const count = Math.round(totals[i] / unit);
    const full = Math.floor(count / rows) * 14;
    const cut = (count % rows) * 14;
    const matrix = svg(`<svg viewBox="0 0 ${width} 70" aria-hidden="true">
      <defs>
        <pattern id="pad-${i}" width="14" height="14" patternUnits="userSpaceOnUse">
          <circle cx="7" cy="7" r="4.8" fill="currentColor"/>
          <circle cx="7" cy="7" r="1.55" fill="var(--ceramic)"/>
        </pattern>
      </defs>
      <path fill="url(#pad-${i})" d="M0 0H${full + 14}V${cut}H${full}V70H0Z"/>
    </svg>`);
    const label = el('p', '', brand);
    label.append(el('strong', '', totals[i].toLocaleString('en-US')));
    track.append(label, matrix);
    chart.append(track);
  });
  chart.append(el('p', 'fine', 'Each pad represents about 10,000 tokens.'));
  const pair = el('div', 'pair');
  [c.times, c.cost].forEach((values, i) => {
    const block = el('div');
    block.append(el('h3', '', c.comparison[i]), el('p', 'lead', values.join(' vs ')));
    pair.append(block);
  });
  const details = el('details', 'results');
  const summary = el('summary', 'toggle', 'View all 8 tasks');
  const table = el('table');
  const head = table.createTHead().insertRow();
  head.append(...['Task', 'Kelvin', 'KiCad', 'Saved'].map((s) => el('th', '', s)));
  head.cells[3].setAttribute('aria-sort', 'descending');
  const body = table.createTBody();
  const saved = ([, kelvin, kicad]: (typeof tasks)[number]) => kicad - kelvin;
  const counts = (kelvin: number, kicad: number) =>
    [kelvin, kicad, kicad - kelvin].map((value) => el('td', '', value.toLocaleString('en-US')));
  for (const [name, k, base] of [...tasks].sort((a, b) => saved(b) - saved(a))) {
    body.insertRow().append(el('th', '', name), ...counts(k, base));
  }
  table
    .createTFoot()
    .insertRow()
    .append(el('th', '', 'Total tokens'), ...counts(totals[0], totals[1]));
  details.append(
    summary,
    table,
    el(
      'p',
      'fine',
      'One run per tool per task on project files. Kelvin 0.2.5 ran on 25 December 2026, KiCad 10.0.7 on 17 December. The two board designs accounted for 81% of the token savings. KiCad used fewer tokens for the fabrication check and the simulation.',
    ),
    link('under', REPO + '/blob/main/' + c.report, 'Read the benchmark'),
  );
  const measures = el('div', 'agent-measures');
  measures.append(chart, pair);
  const footer = el('div', 'agent-footer');
  footer.append(details, link('btn btn--primary', '/mcp/', 'Connect an agent'));
  sec.append(
    heading,
    el('p', 'lead', 'Kelvin is the most agentic PCB design suite. Claude Sonnet 5.5 completed the same eight PCB tasks with Kelvin and KiCad, and Kelvin needed about a fifth of the tokens.'),
    measures,
    footer,
  );
  return sec;
}
