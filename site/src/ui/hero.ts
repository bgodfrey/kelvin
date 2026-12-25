import copy from '../content/copy.json';
import { heroCta } from './cta';
import { el, svg } from './dom';
import board from '../board/programmer.svg?raw';

export function buildHero(): HTMLElement {
  const sec = el('section', 'hero');
  sec.id = 'top';
  const pcb = el('div', 'pcb');
  pcb.setAttribute('role', 'img');
  pcb.setAttribute('aria-label', 'PCB layout for a serial PIC programmer with front and back copper traces.');
  pcb.append(svg(board));
  sec.append(el('h1', 'reveal', copy.hero.h1), el('p', 'reveal', copy.hero.sub), heroCta(), pcb);
  return sec;
}
