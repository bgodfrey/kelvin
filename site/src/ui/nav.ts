import copy from '../content/copy.json';
import wordmarkRaw from '../../public/brand/wordmark-banner.svg?raw';
import { el, link, svg, REPO, SPONSOR } from './dom';
import { ICONS } from './os-icons';
import { release } from './release';

const SVG_NS = 'http://www.w3.org/2000/svg';

export function wordmark(): SVGSVGElement {
  const path = wordmarkRaw.match(/<path\b[^>]*>/)?.[0] ?? '';
  const d = path.match(/\sd="([^"]+)"/)?.[1] ?? '';
  const transform = path.match(/transform="([^"]+)"/)?.[1] ?? '';
  const root = document.createElementNS(SVG_NS, 'svg');
  root.setAttribute('viewBox', '360 72 560 116');
  root.setAttribute('height', '26');
  root.setAttribute('width', String(Math.round((26 * 560) / 116)));
  root.setAttribute('aria-hidden', 'true');
  root.setAttribute('focusable', 'false');
  const p = document.createElementNS(SVG_NS, 'path');
  p.setAttribute('transform', transform);
  p.setAttribute('fill', '#c9744a');
  p.setAttribute('fill-rule', 'evenodd');
  p.setAttribute('d', d);
  root.append(p);
  return root;
}

const STARS_SHOWN_FROM = 50;
const compact = new Intl.NumberFormat('en', { notation: 'compact', maximumFractionDigits: 1 });

const line = (d: string): string =>
  `<svg class="ico ico--line" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="${d}"/></svg>`;

export function fillStars(a: HTMLAnchorElement): void {
  const stars = a.querySelector<HTMLElement>('.nav-count')!;
  const count = stars.firstElementChild as HTMLElement;
  void release().then((r) => {
    if (r?.stars == null || r.stars < STARS_SHOWN_FROM) return;
    count.textContent = compact.format(r.stars).toLowerCase();
    a.setAttribute('aria-label', `${copy.nav.github} ${count.textContent} on GitHub`);
    stars.classList.add('is-here');
  });
}

function star(): HTMLAnchorElement {
  const a = link('nav-pill nav-star', REPO, '');
  a.setAttribute('aria-label', `${copy.nav.github} on GitHub`);
  const stars = el('span', 'nav-count');
  stars.append(el('span', '', ''));
  a.append(svg(line(ICONS.star)), el('span', 'nav-pill-name', copy.nav.github), ' ', stars);
  fillStars(a);
  return a;
}

function sponsor(): HTMLAnchorElement {
  const a = link('nav-pill nav-heart', SPONSOR, '');
  a.setAttribute('aria-label', copy.nav.sponsor);
  a.append(svg(line(ICONS.heart)), el('span', 'nav-pill-name', copy.nav.sponsor));
  return a;
}

let lastY = 0;

export function buildNav(): HTMLElement {
  const header = el('header');
  header.id = 'nav';

  const mark = link('nav-mark', '#top', '');
  mark.id = 'nav-mark';
  mark.setAttribute('aria-label', 'Kelvin');
  mark.append(wordmark());

  const nav = el('nav', 'nav-links');
  nav.setAttribute('aria-label', 'Sections');
  copy.nav.links.forEach((name, i) => {
    const target = copy.nav.targets[i];
    nav.append(link('', target.startsWith('/') ? target : `#${target}`, name));
  });

  const cta = link('btn btn--primary btn--sm', '#download', copy.nav.cta);
  const actions = el('div', 'nav-actions');
  const menu = el('button', 'menu', 'Menu');
  nav.id = 'site-sections';
  menu.setAttribute('aria-controls', nav.id);
  const expand = (open: boolean) => {
    header.classList.toggle('expanded', open);
    menu.setAttribute('aria-expanded', String(open));
    menu.textContent = open ? 'Close' : 'Menu';
  };
  expand(false);
  menu.onclick = () => {
    expand(!header.classList.contains('expanded'));
    if (header.classList.contains('expanded')) nav.querySelector('a')?.focus();
  };
  header.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && header.classList.contains('expanded')) {
      expand(false);
      menu.focus();
    }
  });
  header.addEventListener('focusout', (e) => {
    if (!header.contains(e.relatedTarget as Node | null)) expand(false);
  });
  header.addEventListener('click', (e) => {
    if ((e.target as Element).closest('a')) expand(false);
  });
  actions.append(star(), sponsor(), cta, menu);
  header.append(link('sr-only', '#top', 'Skip to content'), mark, nav, actions);
  wireNav(header);
  return header;
}

export function wireNav(header: HTMLElement): void {
  if (location.hash) {
    const root = document.documentElement;
    root.style.scrollBehavior = 'auto';
    addEventListener('pageshow', () => requestAnimationFrame(() => root.style.removeProperty('scroll-behavior')), { once: true });
  }
  let jumping = 0;
  header.addEventListener('click', (e) => {
    if (!(e.target as Element).closest('a[href^="#"]')) return;
    header.classList.remove('is-hidden');
    clearTimeout(jumping);
    const end = () => {
      clearTimeout(jumping);
      jumping = 0;
      lastY = scrollY;
    };
    jumping = window.setTimeout(end, 1500);
    addEventListener('scrollend', end, { once: true });
  });

  let queued = false;
  const update = () => {
    queued = false;
    header.classList.toggle('is-scrolled', window.scrollY > 40);
    const y = window.scrollY;
    if (!jumping && Math.abs(y - lastY) > 6) {
      header.classList.toggle('is-hidden', y > lastY && y > 240);
      lastY = y;
    }
  };
  window.addEventListener(
    'scroll',
    () => {
      if (queued) return;
      queued = true;
      requestAnimationFrame(update);
    },
    { passive: true },
  );
  update();
}
