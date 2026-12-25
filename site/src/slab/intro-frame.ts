import type { Rect, Slab, Viewport } from './engine';

export type Draw = { now: number; rect: Rect; viewport: Viewport };
export type Frame = { image: ImageBitmap; word?: DOMRect };

export function introFrame(slab: Slab) {
  const end = Number(slab.manifest.t_word_end);
  const [x, y, w, h] = slab.manifest.word as number[];
  slab.hold[1] = slab.hold[2] = 0.14;
  slab.done[1] = end - 0.85;
  slab.done[2] = end;
  slab.focus = [0.5, (y + h / 2) / slab.manifest.H];
  let start: number | undefined;
  let previous = 0;
  let slow = 0;
  return (now: number, viewport: Viewport) => {
    start ??= now;
    const t = (now - start) / 1000;
    if (now - previous > 27 && t > 0.1) slow++;
    previous = now;
    slab.time = 0.18 + t * 1.66;
    slab.syncRect();
    const done = slab.time >= end + 1.22;
    const cap = slow >= 5 && !done ? Math.max(0.72, 1 / viewport.devicePixelRatio) : 1;
    slab.draw(now / 1000, false, cap, viewport);
    if (!done) return;
    const [left, top] = slab.toClient(x, y);
    const [right, bottom] = slab.toClient(x + w, y + h);
    return new DOMRect(left, top, right - left, bottom - top);
  };
}
