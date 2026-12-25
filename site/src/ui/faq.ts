import copy from '../content/copy.json';
import { el, link, rich, DEVIATIONS } from './dom';

function question(id: number) {
  const item = copy.faq.items[id];
  const entry = el('details', 'question');
  const answer = el('div');
  answer.append(rich(el('p'), item.a));
  if (id === 1) answer.append(link('under', DEVIATIONS, 'Documented differences'));
  if (id === 0) answer.append(link('under', '/kicad/#rust', 'How the Rust port works'));
  else if (id === 1 || id === 4) answer.append(link('under', '/kicad/', 'Compatibility guide'));
  else if (id === 2) answer.append(link('under', '/speed/', 'Speed benchmarks'));
  else if (id === 6) answer.append(link('under', '/pricing/', 'Pricing and licence'));
  else if ([5, 8, 9, 11].includes(id)) answer.append(link('under', '/mcp/', 'Connect an agent'));
  else answer.append(link('under', '/manual/', 'Kelvin manual'));
  entry.append(el('summary', '', item.q), answer);
  return entry;
}

export function buildFaq(): HTMLElement {
  const sec = el('section', 'chapter');
  sec.id = 'faq';
  const answers = el('div', 'answers');
  const common = [1, 5, 3, 6];
  const rest = copy.faq.items.map((_, i) => i).filter((i) => !common.includes(i));
  const more = el('details', 'more-questions');
  const toggle = el('summary', 'toggle');
  toggle.append(
    el('span', '', 'Show all ' + copy.faq.items.length + ' questions'),
    el('span', '', 'Show fewer questions'),
  );
  more.append(toggle, ...rest.map(question));
  answers.append(...common.map(question), more);
  sec.append(el('h2', '', copy.faq.h2), answers);
  return sec;
}
