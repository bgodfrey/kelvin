import copy from '../content/copy.json';
import { el, link, svg, REPO, SPONSOR } from './dom';
import { icon, ICONS } from './os-icons';

export function buildOpen(): HTMLElement {
  const sec = el('section', 'chapter');
  sec.id = 'open';
  const c = copy.open;
  const actions = el('div', 'support');
  const source = link('btn btn--lg btn--primary', REPO + '/tree/main', 'View source');
  const star = link('btn btn--lg btn--secondary open-star', REPO, 'Star on GitHub');
  star.prepend(svg(icon(ICONS.star)));
  const sponsor = link('btn btn--lg btn--secondary open-sponsor', SPONSOR, 'Sponsor');
  sponsor.prepend(svg(icon(ICONS.heart)));
  actions.append(source, star, sponsor);
  const lead = el('p', 'lead', c.sub + ' Licensed under ');
  lead.append(link('under', REPO + '/blob/main/LICENSE', 'GPL-3.0-or-later'), '.');
  const leads = [0, 1, 2, 3]
    .map((i) => `M-800 ${119 + i * 20} H${931 + i * 7} L${975 + i * 13.5} ${75 + i * 13.5}`)
    .join(' ');
  const pads = [0, 1, 2, 3].map((i) => `<circle cx="891" cy="${119 + i * 20}" r="6" fill="#faf6ed"/>`).join('');
  const circuit = svg(`<svg viewBox="0 0 1440 208" class="heart" aria-hidden="true">
    <defs>
      <linearGradient id="metal"><stop stop-color="#983707"/><stop offset=".41" stop-color="#bd5622"/><stop offset=".54" stop-color="#f79a60"/><stop offset=".69" stop-color="#9a3302"/><stop offset="1" stop-color="#c16b3b"/></linearGradient>
      <g id="half"><path d="${leads}"/>${pads}</g>
      <g id="circuit"><use href="#half"/><use href="#half" transform="translate(2130) scale(-1 1)"/>
      <path id="outline" d="M975 75V46L1004 17H1036L1065 46L1094 17H1126L1155 46V75L1065 165Z"/></g>
    </defs>
    <g fill="none" stroke-linejoin="round"><use href="#circuit" stroke="#843407" stroke-width="6"/>
    <use href="#circuit" stroke="url(#metal)" stroke-width="4"/>
    <use href="#circuit" stroke="#ffc495" stroke-width="1.5" transform="translate(0 -1)"/>
    <use class="pulse" href="#circuit" stroke="#ffb26c" stroke-width="5"/>
    <use class="heart-fill" href="#outline" fill="#e05b1e" stroke="#ba4a11" stroke-width="4"/>
    </g></svg>`);
  sec.append(el('h2', '', c.h2), lead, actions, circuit);
  return sec;
}
