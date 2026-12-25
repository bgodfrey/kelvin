import copy from '../content/copy.json';
import data from '../content/palette.json';
import { el, rich, svg } from './dom';
import { match } from './match';

const ROWS = 7;

const APPLE = /mac|iphone|ipad|ipod/i.test(navigator.userAgent);
const CAPS: Record<string, string> = {
  mod: APPLE ? '⌘' : 'Ctrl',
  alt: APPLE ? '⌥' : 'Alt',
  shift: APPLE ? '⇧' : 'Shift',
  comma: ',',
  period: '.',
  backslash: '\\',
};
const cap = (part: string) => CAPS[part] ?? part[0].toUpperCase() + part.slice(1);

const SEARCH =
  '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><circle cx="7" cy="7" r="4.5"/><path d="M10.5 10.5L14 14"/></svg>';

interface Item {
  name: string;
  group: string;
  caps: string[];
  meta: string;
  word?: string;
}

const ITEMS: Item[] = [
  ...data.commands.map((c) => ({
    name: c.name.replace('...', '…'),
    group: c.group,
    caps: c.keys ? c.keys.split('+').map(cap) : [],
    meta: '',
    word: 'word' in c ? c.word : undefined,
  })),
  ...data.parts.map((p) => ({ name: `${p.reference} ${p.value}`, group: 'Parts', caps: [], meta: p.footprint })),
];

function search(query: string): number[] {
  const found: [number, number][] = [];
  ITEMS.forEach((item, i) => {
    const word = item.word ? match(query, item.word) : null;
    const scores = [match(query, item.name), word === null ? null : word + 20].filter((s) => s !== null);
    if (scores.length) found.push([Math.max(...scores), i]);
  });
  const strong = found.filter(([score]) => score >= 1500);
  return (strong.length ? strong : found)
    .sort((a, b) => b[0] - a[0] || a[1] - b[1])
    .slice(0, ROWS)
    .map(([, i]) => i);
}

function emptyRow(query: string): HTMLElement {
  const p = el('p', 'pal-empty', `Nothing matches “${query}”. `);
  return rich(p, 'Try drc or r1.');
}

export function buildPalette(): HTMLElement {
  const sec = el('section', 'chapter');
  sec.id = 'palette';
  const c = copy.palette;
  const heading = el('h2', '', c.h2);
  const sub = el(
    'p',
    'lead',
    matchMedia('(pointer:coarse)').matches
      ? 'Tap the search bar to try it.'
      : `Press ${APPLE ? '⌘ K' : 'Ctrl K'} to try it here.`,
  );
  const box = el('div', 'pal');
  const card = el('div', 'pal-card');
  const field = el('label', 'pal-field');
  const icon = el('span', 'pal-icon');
  icon.innerHTML = SEARCH;
  const input = el('input', 'pal-input');
  input.type = 'text';
  input.placeholder = c.placeholder;
  input.autocomplete = 'off';
  input.spellcheck = false;
  input.setAttribute('role', 'combobox');
  input.setAttribute('aria-label', c.placeholder);
  input.setAttribute('aria-controls', 'pal-list');
  input.setAttribute('aria-expanded', 'true');
  const entry = el('span', 'pal-entry');
  input.value = 'route';
  entry.append(input);
  field.append(icon, entry, el('kbd', 'pal-cap', APPLE ? '⌘ K' : 'Ctrl K'));

  const list = el('div', 'pal-list');
  list.id = 'pal-list';
  list.setAttribute('role', 'listbox');
  list.setAttribute('aria-label', c.h2);
  card.append(field, list);
  box.append(card);

  let shown: number[] = [];
  let options: HTMLElement[] = [];
  let selected = 0;

  const select = (i: number) => {
    selected = i;
    options.forEach((o, j) => o.setAttribute('aria-selected', String(j === i)));
    if (options[i]) input.setAttribute('aria-activedescendant', options[i].id);
    else input.removeAttribute('aria-activedescendant');
  };

  const run = (i: number) => {
    const index = shown[i];
    if (index === undefined) return;
    select(i);
    input.value = ITEMS[index].name;
    render();
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    options[0]?.animate(
      [{ backgroundColor: 'rgba(176, 84, 32, 0.24)' }, { backgroundColor: 'rgba(26, 24, 21, 0.06)' }],
      {
        duration: 320,
        easing: 'cubic-bezier(0.23, 1, 0.32, 1)',
      },
    );
  };

  const render = () => {
    shown = search(input.value);
    options = shown.map((index, i) => {
      const item = ITEMS[index];
      const row = el('div', 'pal-row');
      row.id = `pal-${index}`;
      row.setAttribute('role', 'option');
      row.style.setProperty('--row', String(i));
      const end = el('span', 'pal-end', item.meta);
      for (const key of item.caps) end.append(el('kbd', 'pal-cap', key));
      const offset = Math.max(-17, Math.min(17, (i - (shown.length - 1) / 2) * 16));
      const trace = svg(
        `<svg class="lead-wire" viewBox="0 0 300 56" preserveAspectRatio="none" aria-hidden="true"><path fill="none" vector-effect="non-scaling-stroke" d="M0 ${28 + offset}H214L${214 + Math.abs(offset)} 28H300"/></svg>`,
      );
      const lead = el('span', 'terminal-wire');
      lead.style.setProperty('--off', (offset / 56) * 100 + '%');
      lead.append(trace);
      row.append(lead, el('span', 'pal-name', item.name), end, lead.cloneNode(true));
      row.title = item.group + ' · ' + item.name;
      row.addEventListener('pointermove', () => select(i));
      row.addEventListener('mousedown', (e) => e.preventDefault());
      row.addEventListener('click', () => run(i));
      return row;
    });
    list.replaceChildren(...(options.length ? options : [emptyRow(input.value)]));
    select(0);
  };

  const interrupt = () => box.classList.add('is-editing');
  box.addEventListener('pointerdown', interrupt, { once: true });
  input.addEventListener('focus', interrupt, { once: true });
  input.addEventListener('input', () => render());
  input.addEventListener('keydown', (e) => {
    const move = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    if (move && options.length) {
      e.preventDefault();
      select((selected + move + options.length) % options.length);
    } else if (e.key === 'Enter') {
      run(selected);
    } else if (e.key === 'Escape') {
      if (!input.value) return input.blur();
      input.value = '';
      render();
    }
  });
  render();
  window.addEventListener('keydown', (e) => {
    if (!(e.metaKey || e.ctrlKey) || e.key.toLowerCase() !== 'k') return;
    const r = box.getBoundingClientRect();
    if (r.bottom < 0 || r.top > innerHeight) return;
    e.preventDefault();
    input.focus({ preventScroll: true });
  });

  input.addEventListener('focus', () => input.select());
  sec.append(heading, sub, box);
  return sec;
}
