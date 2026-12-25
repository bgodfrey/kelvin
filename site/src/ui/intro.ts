import { el } from './dom';
import { wordmark } from './nav';
import { playIntro } from '../slab';

const skip = new AbortController();

export function buildIntro(): HTMLElement {
  const root = el('div');
  root.id = 'intro';
  const canvas = el('canvas', 'slab');
  canvas.dataset.slab = 'intro';
  const button = el('button', 'sr-only', 'Skip intro');
  button.onclick = () => endIntro();
  canvas.setAttribute('aria-hidden', 'true');
  root.append(button, wordmark(), canvas);
  return root;
}

function land(from: DOMRect): void {
  const mark = document.querySelector<SVGSVGElement>('#nav-mark svg');
  const source = document.querySelector<HTMLCanvasElement>('#intro canvas.is-lit');
  const path = mark?.querySelector('path');
  if (!mark || !source || !path) return;
  const to = mark.getBoundingClientRect();
  if (!to.width || !from.width) return;
  const scale = source.width / source.clientWidth;
  const twin = el('canvas', 'intro-twin');
  twin.width = Math.round(from.width * scale);
  twin.height = Math.round(from.height * scale);
  const ctx = twin.getContext('2d');
  if (!ctx) return;
  const bounds = path.getBBox();
  ctx.scale(twin.width / bounds.width, twin.height / bounds.height);
  ctx.translate(-bounds.x, -bounds.y);
  ctx.clip(new Path2D(path.getAttribute('d')!), 'evenodd');
  ctx.resetTransform();
  const viewport = source.getBoundingClientRect();
  ctx.drawImage(source, (viewport.left - from.left) * scale, (viewport.top - from.top) * scale);
  twin.style.left = from.left + 'px';
  twin.style.top = from.top + 'px';
  twin.style.width = from.width + 'px';
  twin.style.height = from.height + 'px';
  twin.setAttribute('aria-hidden', 'true');
  document.body.append(twin);
  mark.style.visibility = 'hidden';
  const end = `translate(${to.left - from.left}px, ${to.top - from.top}px) scale(${to.width / from.width})`;
  const flight = twin.animate([{ transform: 'none' }, { transform: end }], {
    delay: 145,
    duration: 545,
    easing: 'cubic-bezier(.65,0,.18,1)',
    fill: 'both',
  });
  const done = () => {
    mark.style.visibility = '';
    twin.remove();
  };
  flight.finished.then(done, done);
}

function endIntro(from?: DOMRect): void {
  if (skip.signal.aborted) return;
  skip.abort();
  const intro = document.getElementById('intro')!;
  if (from) {
    land(from);
    intro.classList.add('is-done');
    intro.inert = true;
    window.setTimeout(() => intro.remove(), 620);
  } else {
    document.documentElement.classList.add('is-instant');
    intro.remove();
  }
  document.documentElement.classList.add('is-live');
}

export function initIntro(): void {
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
  if (location.hash || reduced.matches || scrollY > 0 || new URLSearchParams(location.search).has('nointro')) {
    endIntro();
    return;
  }
  const { signal } = skip;
  for (const type of ['keydown', 'pointerdown', 'wheel', 'touchstart', 'pagehide'] as const) {
    window.addEventListener(type, () => endIntro(), { passive: true, signal });
  }
  reduced.addEventListener('change', () => endIntro(), { signal });
  const timeout = window.setTimeout(() => endIntro(), 4000);
  signal.addEventListener('abort', () => clearTimeout(timeout));
  void playIntro(document.querySelector<HTMLCanvasElement>('#intro canvas')!, signal).then(endIntro, () => endIntro());
}
