import { el, link } from '../ui/dom';

declare const __DOC_TOPICS__: [href: string, title: string, detail: string][];

function searchDocs() {
  const dialog = document.querySelector<HTMLDialogElement>('#search-docs')!;
  const input = dialog.querySelector('input')!;
  const nav = dialog.querySelector('nav')!;
  const items: HTMLAnchorElement[] = [];
  const show = () => {
    if (!items.length) {
      for (const [href, title, detail] of __DOC_TOPICS__) {
        const item = link('', href, title + ' ');
        item.append(el('small', '', detail));
        items.push(item);
      }
      nav.prepend(...items);
    }
    dialog.showModal();
    input.select();
  };
  document.querySelectorAll<HTMLElement>('.find-doc').forEach((button) => (button.onclick = show));
  input.oninput = () => {
    const words = input.value.toLowerCase().trim().split(/\s+/);
    for (const item of items) item.hidden = !words.every((w) => item.textContent.toLowerCase().includes(w));
    dialog.scrollTop = 0;
    nav.querySelector('p')!.hidden = items.some((item) => !item.hidden);
  };
  input.onkeydown = (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      items.find((item) => !item.hidden)?.click();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      items.find((item) => !item.hidden)?.focus();
    }
  };
  dialog.onclick = (e) => {
    if (e.target === dialog || (e.target as Element).closest('a')) dialog.close();
  };
  document.addEventListener('keydown', (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      show();
    }
  });
}

function select(label: string, choices: string[]) {
  const control = el('select');
  control.setAttribute('aria-label', label);
  choices.forEach((name) => control.add(new Option(name)));
  return control;
}

function benchmarks(container: HTMLElement) {
  const [metric, board, job] = container.querySelectorAll('select');
  const summary = container.querySelector<HTMLElement>('.benchmark-count')!;
  const region = container.querySelector<HTMLElement>('.all-results')!;
  const tables = [...region.querySelectorAll('table')];
  const filter = (event?: Event) => {
    const memory = metric.selectedIndex === 1;
    const table = memory ? tables[1] : tables[0];
    for (const t of tables) t.hidden = t !== table;
    const rows = [...table.tBodies[0].rows];
    const matches = (row: HTMLTableRowElement) =>
      (metric.selectedIndex !== 0 || row.dataset.kind === 'process') &&
      (!board.selectedIndex || row.dataset.board === board.value);
    if (event?.target !== job) {
      const options = new Set(rows.filter(matches).map((r) => r.dataset.job!));
      const prev = job.value;
      job.replaceChildren(new Option('All jobs'), ...[...options].sort().map((name) => new Option(name)));
      if (options.has(prev)) job.value = prev;
    }
    let count = 0;
    for (const row of rows) {
      row.hidden = !matches(row) || (job.selectedIndex !== 0 && row.dataset.job !== job.value);
      if (!row.hidden) count++;
    }
    const label = memory ? 'Peak memory in MiB' : 'Time in seconds';
    summary.textContent = `${label} · ${count} ${count === 1 ? 'result' : 'results'}`;
    region.scrollTop = 0;
  };
  metric.onchange = board.onchange = job.onchange = filter;
  filter();
}

function shortcuts(container: HTMLElement) {
  const tables = Array.from(document.querySelectorAll<HTMLTableElement>('.doc table')).filter(
    (t) => t.tHead?.textContent.includes('macOS') && t.tHead.rows[0].cells.length === 3,
  );
  const editors = tables.map((t) => t.parentElement!.previousElementSibling!.textContent.replace(/^#/, ''));
  const editor = select('Editor', ['All editors', ...editors]);
  editor.selectedIndex = editors.indexOf('Board editor') + 1;
  const os = select('Operating system', ['Windows and Linux', 'macOS']);
  os.selectedIndex = Number(/Mac/.test(navigator.platform));
  const filter = el('input');
  filter.type = 'search';
  filter.placeholder = 'Find an action or a key';
  filter.setAttribute('aria-label', filter.placeholder);
  filter.value = 'route';
  const keyboard = el('div', 'keymap');
  for (const row of ['1234567890-=', 'QWERTYUIOP', 'ASDFGHJKL', 'ZXCVBNM']) {
    const strip = el('div');
    for (const key of row) strip.append(el('kbd', '', key));
    keyboard.append(strip);
  }
  const results = el('div', 'bindings');
  const render = () => {
    results.replaceChildren();
    const pressed = new Set<string>();
    tables.forEach((table, i) => {
      if (editor.selectedIndex && i + 1 !== editor.selectedIndex) return;
      for (const row of table.tBodies[0].rows) {
        const name = row.cells[0].textContent;
        const key = row.cells[os.selectedIndex + 1].textContent;
        if (!(name + ' ' + key).toLowerCase().includes(filter.value.trim().toLowerCase())) continue;
        const result = el('div', 'binding', name);
        if (!editor.selectedIndex) result.append(el('small', '', editors[i]));
        result.append(el('kbd', '', key));
        results.append(result);
        pressed.add(key.slice(-1).toUpperCase());
      }
    });
    if (!results.children.length) results.textContent = 'No matching shortcuts.';
    keyboard.querySelectorAll('kbd').forEach((k) => k.classList.toggle('pressed', pressed.has(k.textContent)));
  };
  os.onchange = editor.onchange = filter.oninput = render;
  const tools = el('div', 'figure-tools');
  tools.append(editor, os);
  container.append(tools, keyboard, filter, results);
  render();
}

function command(container: HTMLElement) {
  const job = select('Command', ['Design rule check', 'Electrical rule check', 'Gerber export']);
  const strict = el('input');
  strict.type = 'checkbox';
  const label = el('label');
  label.append(strict, ' Fail on violations');
  const code = el('div', 'arguments');
  const copyBtn = el('button', '', 'Copy');
  const update = () => {
    const i = job.selectedIndex;
    label.hidden = i === 2;
    const args = [
      'kelvin',
      ['pcb drc', 'sch erc', 'pcb export gerbers'][i] + (i !== 2 && strict.checked ? ' --exit-code-violations' : ''),
      '-o ' + ['drc.rpt', 'erc.rpt', 'gerbers/'][i],
      i === 1 ? 'schematic.kicad_sch' : 'board.kicad_pcb',
    ];
    code.replaceChildren(
      ...args.map((v, j) => {
        const part = el('code', '', v);
        part.append(
          el(
            'small',
            '',
            ['Program', 'Command', i === 2 ? 'Output folder' : 'Report', i === 1 ? 'Schematic' : 'Board'][j],
          ),
        );
        return part;
      }),
    );
    copyBtn.textContent = 'Copy';
    copyBtn.onclick = async () => {
      try {
        await navigator.clipboard.writeText(args.join(' '));
        copyBtn.textContent = 'Copied';
      } catch {
        copyBtn.textContent = 'Select text to copy';
      }
    };
  };
  job.onchange = strict.onchange = update;
  const tools = el('div', 'figure-tools');
  tools.append(job, copyBtn);
  container.append(tools, code, label, link('ci-link', '/ci/', 'Use in GitHub Actions'));
  update();
}

function migration(container: HTMLElement) {
  const tables = ['what-is-where', 'terms'].map((id) =>
    document.querySelector<HTMLTableElement>(`#${id} + .table-wrap table`)!,
  );
  const source = select('Previous editor', ['KiCad', 'Altium']);
  const list = el('div', 'bindings');
  source.onchange = () => {
    const rows = Array.from(tables[source.selectedIndex].tBodies[0].rows);
    list.scrollTop = 0;
    list.replaceChildren(
      ...rows.map((row) => {
        const line = el('div', 'binding');
        line.append(el('span', '', row.cells[0].textContent), el('span', '', row.cells[1].textContent));
        return line;
      }),
    );
  };
  source.dispatchEvent(new Event('change'));
  container.append(source, list);
}

function filterEditors() {
  const input = document.querySelector<HTMLInputElement>('#format-filter')!;
  const output = document.querySelector('.format-search output')!;
  const empty = document.getElementById('format-empty')!;
  const normalize = (text: string) => text.toLowerCase().replace(/[-\s_]/g, '');
  const entries = Array.from(document.querySelectorAll<HTMLLIElement>('#editors li'), (row) => ({
    row,
    name: normalize(row.querySelector('strong')!.textContent + (row.querySelector('a')!.dataset.alias ?? '')),
    extensions: row.querySelector('code')!.textContent.toLowerCase().split(' '),
  }));
  const known = new Set(entries.flatMap((entry) => entry.extensions));
  const update = () => {
    const value = input.value.trim().toLowerCase();
    const suffix = value.match(/\.[a-z0-9_]+$/)?.[0] ?? '';
    const query = normalize(value.replace(/^\./, ''));
    let count = 0;
    for (const { row, name, extensions } of entries) {
      const matches = known.has(suffix)
        ? extensions.includes(suffix)
        : name.includes(query) || extensions.some((ext) => normalize(ext.slice(1)).startsWith(query));
      row.hidden = !matches;
      if (matches) count++;
    }
    output.textContent = `${count} ${count === 1 ? 'guide' : 'guides'}`;
    empty.hidden = count !== 0;
  };
  input.oninput = update;
  update();
}

export function enhance(path: string) {
  searchDocs();
  if (path === '/compare/') return filterEditors();
  const page = path.split('/').filter(Boolean).pop() ?? '';
  if (page === 'speed') return benchmarks(document.getElementById('benchmarks')!);
  const panel = document.querySelector<HTMLElement>('[data-widget]');
  if (!panel) return;
  if (page === 'keyboard-shortcuts') shortcuts(panel);
  else if (page === 'command-line') command(panel);
  else migration(panel);
}
