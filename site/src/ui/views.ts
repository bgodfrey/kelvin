import copy from '../content/copy.json';
import { el } from './dom';
import { pinViews } from './pin';

export function buildViews(): HTMLElement {
  const sec = el('section', 'chapter');
  sec.id = 'views';
  const stage = el('div', 'view-stage');
  const c = copy.views;
  const tabs = el('div', 'view-tabs');
  tabs.setAttribute('role', 'tablist');
  tabs.setAttribute('aria-label', c.h2);
  const marker = el('i', 'view-marker');
  marker.setAttribute('aria-hidden', 'true');
  tabs.append(marker);
  const panel = el('div', 'gallery');
  panel.id = 'views-panel';
  panel.setAttribute('role', 'tabpanel');
  const edge = el('div', 'wipe');
  edge.setAttribute('aria-hidden', 'true');
  const caption = el('p', 'view-caption');
  const frames = c.tabs.map(({ file, alt }) => {
    const img = el('img');
    img.width = 2880;
    img.height = 1440;
    img.alt = alt;
    img.decoding = 'async';
    img.loading = 'lazy';
    img.src = '/board/' + file;
    panel.append(img);
    return img;
  });
  panel.append(edge);
  const motion = matchMedia('(prefers-reduced-motion: reduce)');
  let active = -1;
  let value = 0;
  let manual: Animation[] = [];
  const select = (index: number) => {
    if (active === index) return;
    active = index;
    buttons.forEach((button, i) => {
      button.tabIndex = i === index ? 0 : -1;
      button.setAttribute('aria-selected', String(i === index));
      frames[i].setAttribute('aria-hidden', String(i !== index));
    });
    panel.setAttribute('aria-labelledby', buttons[index].id);
    caption.textContent = c.tabs[index].caption;
  };
  const show = (base: number, next: number, fraction: number) => {
    const moving = base !== next && fraction > 0 && fraction < 1;
    frames.forEach((frame, i) => {
      const front = moving && i === next;
      frame.style.visibility = i === base || front ? 'visible' : 'hidden';
      frame.style.zIndex = front ? '1' : '0';
      frame.style.clipPath = !moving
        ? 'none'
        : front
          ? 'inset(0 ' + (1 - fraction) * 100 + '% 0 0)'
          : 'inset(0 0 0 ' + fraction * 100 + '%)';
    });
    edge.style.opacity = moving ? '1' : '0';
    edge.style.transform = 'translateX(' + fraction * 100 + '%)';
  };
  const scrub = (v: number) => {
    if (v === value && active >= 0 && !manual.length) return;
    manual.forEach((a) => a.cancel());
    manual = [];
    value = v;
    select(Math.round(v));
    marker.style.transform = 'translateX(' + v * 100 + '%)';
    show(Math.floor(v), Math.ceil(v), v % 1);
  };
  const move = pinViews(sec, stage, frames.length, scrub);
  const pick = (index: number) => {
    const old = active;
    move(index);
    scrub(index);
    if (index === old || motion.matches || !frames[index].naturalWidth) return;
    const left = index > old;
    frames[old].style.visibility = 'visible';
    frames[index].style.zIndex = '1';
    const from = 'inset(0 100% 0 0)';
    const to = 'inset(0 0 0 100%)';
    const full = 'inset(0 0 0 0)';
    const timing = { duration: 480, easing: 'cubic-bezier(.22,.68,.26,1)' };
    manual = [
      frames[index].animate([{ clipPath: left ? from : to }, { clipPath: full }], timing),
      frames[old].animate([{ clipPath: full }, { clipPath: left ? to : from }], timing),
    ];
    manual[0].onfinish = (event) => {
      if (manual[0] !== event.target) return;
      frames[old].style.visibility = 'hidden';
      manual = [];
    };
  };
  const buttons = c.tabs.map((tab, i) => {
    const button = el('button');
    button.textContent = tab.name;
    button.id = 'view-' + tab.name.toLowerCase();
    button.setAttribute('role', 'tab');
    button.setAttribute('aria-controls', panel.id);
    button.onclick = () => pick(i);
    button.onkeydown = (e) => {
      const n = frames.length;
      const target = {
        Home: 0,
        End: n - 1,
        ArrowRight: (i + 1) % n,
        ArrowLeft: (i + n - 1) % n,
        ArrowUp: (i + n - 1) % n,
        ArrowDown: (i + 1) % n,
      }[e.key];
      if (target === undefined) return;
      e.preventDefault();
      buttons[target].focus({ preventScroll: true });
      pick(target);
    };
    tabs.append(button);
    return button;
  });
  scrub(0);
  const desk = el('div', 'view-desk');
  desk.append(tabs, panel, caption);
  stage.append(el('h2', '', c.h2), desk);
  sec.append(stage);
  return sec;
}
