import { boards, checks, csv, headline, lead, method, multiple, note, percent, routers, total } from '../content/autorouter';
import { el, link } from './dom';

function chart() {
  const plot = el('div', 'route-plot');
  plot.setAttribute('role', 'group');
  plot.setAttribute('aria-label', `KiCad results for ${total} PCBench boards`);
  for (const { label, counts } of checks) {
    const group = el('div', 'route-example');
    group.append(el('h3', '', label));
    counts.forEach((count, i) => {
      const lane = el('div', 'lane');
      const rail = el('div', 'lane-rail');
      const bar = el('i');
      bar.style.width = percent(count);
      rail.append(bar);
      lane.append(el('span', '', routers[i]), rail, el('span', '', `${count} · ${percent(count)}`));
      group.append(lane);
    });
    plot.append(group);
  }
  return plot;
}

function allBoards() {
  const details = el('details', 'route-details');
  const status = el('p', 'fine', 'Loading results…');
  status.setAttribute('role', 'status');
  details.append(el('summary', 'toggle', `Browse all ${total} boards`), status);
  details.addEventListener('toggle', async () => {
    let rows: string[][];
    try {
      const response = await fetch(csv);
      if (!response.ok) throw new Error();
      rows = (await response.text()).trimEnd().split('\n').slice(1).map(line => line.split(','));
      if (rows.length !== boards) throw new Error();
    } catch {
      status.textContent = 'Couldn’t load the board list. Try the CSV download above.';
      return;
    }

    const search = el('input');
    search.type = 'search';
    search.placeholder = 'Find a board';
    search.setAttribute('aria-label', 'Find a PCBench board');
    const table = el('table');
    table.setAttribute('aria-label', 'KiCad results by board');
    const head = table.createTHead().insertRow();
    for (const label of ['Board', ...routers]) {
      const cell = el('th', '', label);
      cell.scope = 'col';
      head.append(cell);
    }
    const body = table.createTBody();
    const list = el('div', 'route-list');
    list.tabIndex = 0;
    list.append(table);
    const update = () => {
      const query = search.value.trim().toLowerCase();
      const matches = rows.filter(([name]) => name.toLowerCase().includes(query));
      status.textContent = matches.length ? `${matches.length.toLocaleString('en-US')} of ${total} boards · Open connections / new KiCad errors` : 'No matching boards. Try a shorter name.';
      list.hidden = !matches.length;
      list.scrollTop = 0;
      body.replaceChildren();
      for (const [name, kOpen, kNew, fOpen, fNew] of matches) {
        const label = el('th', '', name);
        label.scope = 'row';
        const row = body.insertRow();
        row.append(label);
        for (const [open, errors] of [[kOpen, kNew], [fOpen, fNew]]) {
          const pass = open === '0' && errors === '0';
          row.append(el('td', pass ? 'route-pass' : '', open ? `${open} / ${errors}` : 'No result'));
        }
      }
    };
    search.addEventListener('input', update);
    details.insertBefore(search, status);
    details.append(list);
    update();
  }, { once: true });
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
  const footer = el('div', 'bench-note');
  const text = el('p', 'fine', note + ' ');
  text.append(link('under', method, 'How we tested'));
  const download = link('under', csv, 'Download results (CSV)');
  download.download = 'benchmark.csv';
  footer.append(text, download);
  section.append(title, el('p', 'lead', lead), feature, footer, allBoards());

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
