import { boards, examples, headline, lead, metrics, multiple, routers, scores } from '../content/autorouter';
import { el, link } from './dom';

const count = (n: number) => n.toLocaleString('en-US');

function chart() {
  const plot = el('div', 'route-plot');
  plot.setAttribute('role', 'group');
  plot.setAttribute('aria-label', 'Share of connections routed on each board');
  for (const { name, layers, connections, runs } of examples) {
    const group = el('div', 'route-example');
    const title = el('h3', '', layers + ' layers');
    title.append(el('small', '', name.replace(' Feather', '') + ' · ' + count(connections) + ' connections'));
    group.append(title);
    runs.forEach(({ percent }, i) => {
      const lane = el('div', 'lane');
      const rail = el('div', 'lane-rail');
      const bar = el('i');
      bar.style.width = percent + '%';
      rail.append(bar);
      lane.append(el('span', '', routers[i]), rail, el('span', '', percent + '%'));
      group.append(lane);
    });
    plot.append(group);
  }
  return plot;
}

function table(label: string, headings: string[]) {
  const t = el('table');
  t.setAttribute('aria-label', label);
  const head = t.createTHead().insertRow();
  for (const text of headings) {
    const cell = el('th', '', text);
    cell.scope = 'col';
    head.append(cell);
  }
  t.createTBody();
  return t;
}

function comparison() {
  const t = table('Autorouter results across all 21 boards', metrics);
  t.className = 'route-scores';
  for (const { name, note, finished, average, errors } of scores) {
    const label = el('th', '', name);
    label.scope = 'row';
    label.append(el('small', '', ' (' + note + ')'));
    t.tBodies[0].insertRow().append(
      label,
      el('td', '', finished + '/' + boards.length),
      el('td', '', average + '%'),
      el('td', '', String(errors)),
    );
  }
  return t;
}

function allBoards() {
  const details = el('details', 'route-details');
  const summary = el('summary', 'toggle', 'See all ' + boards.length + ' boards');
  const method = el(
    'p',
    'fine',
    'We tested Kelvin on a build shortly before 0.2.4 against Freerouting 2.6.0, then ran 12 of the boards again on the release. All 12 gave the same copper. We removed tracks and vias from each layout and gave both routers four cores and 20 minutes per board. We kept Freerouting’s best run for each board. The Freerouting project ',
  );
  method.append(
    link('under', 'https://central.sonatype.com/artifact/app.freerouting/freerouting', 'dates back to 2004'),
    '.',
  );
  const t = table('Connections routed and left open', ['Board', 'Connections', ...routers]);
  for (const { name, layers, connections, runs } of boards) {
    const label = el('th', '', name);
    label.scope = 'row';
    label.append(el('small', '', layers + ' layers'), el('small', 'route-total', count(connections) + ' to join'));
    const row = t.tBodies[0].insertRow();
    row.append(label, el('td', '', count(connections)));
    for (const { percent, open, errors } of runs) {
      const cell = el('td', '', percent + '%');
      cell.append(el('small', '', count(open) + ' open'), el('small', '', errors + (errors === 1 ? ' new error' : ' new errors')));
      row.append(cell);
    }
  }
  details.append(
    summary,
    method,
    el(
      'p',
      'fine',
      'A board counted as finished when all connections were complete and KiCad reported no new design rule errors. Each board counts equally. We use full precision for the average and round individual results down to one decimal place.',
    ),
    t,
    el('p', 'fine', 'Warnings still need review. On KiCad #22475, Kelvin replaced coil windings with short tracks. The connections passed KiCad’s checks, but the board lost its coils.'),
  );
  return details;
}

export function buildAutorouter() {
  const section = el('section', 'chapter');
  section.id = 'autorouter';
  const title = el('h2');
  title.append(el('span', 'copper', multiple), headline);
  const feature = el('div', 'route-feature');
  const model = el('div', 'route-model');
  model.setAttribute('role', 'img');
  model.setAttribute('aria-label', 'Exploded illustration of copper traces and vias inside a multilayer board.');
  feature.append(model, chart());
  section.append(title, el('p', 'lead', lead), feature, comparison(), allBoards());

  const load = new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting) return;
    load.disconnect();
    import('../copper/stack')
      .then(({ mountStack }) => mountStack(model))
      .catch(() => feature.classList.add('no-model'));
  }, { rootMargin: '650px 0px' });
  load.observe(model);
  return section;
}
