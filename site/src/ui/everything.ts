import copy from '../content/copy.json';
import { comparisonPath } from '../content/compare';
import { el, link } from './dom';
import { wordmark } from './nav';

export function buildEverything(): HTMLElement {
  const sec = el('section', 'chapter');
  sec.id = 'everything';
  const c = copy.everything;
  const lead = el('p', 'lead', c.sub);
  lead.append(' ', link('under', '/compare/', 'Compare editors'));
  const chart = el('div', 'file-exchange');
  const art = el('div', 'file-art');
  art.setAttribute('aria-hidden', 'true');
  const canvas = el('canvas', 'slab');
  canvas.dataset.slab = 'everything';
  art.append(wordmark(), canvas);

  const sources = el('ul');
  sources.setAttribute('aria-label', 'Import formats');
  for (const [tool, extensions] of Object.entries(c.importers)) {
    const row = el('li');
    row.append(link('editor-link', comparisonPath(tool), tool), el('code', '', extensions));
    sources.append(row);
  }
  chart.append(art, sources);

  const native = el('div', 'native-files');
  const files = el('ul');
  for (const extension of c.extensions) {
    const item = el('li');
    item.append(el('code', '', extension));
    files.append(item);
  }
  const results = link('under', '/kicad/', 'Test results');
  results.setAttribute('aria-label', 'Test results for KiCad 10 compatibility');
  native.append(el('h3', '', c.native), files, results);
  sec.append(el('h2', '', c.h2), lead, chart, native);
  return sec;
}
