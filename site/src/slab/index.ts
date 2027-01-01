import { Slab, setScrolling } from './engine';
import { introFrame, type Frame } from './intro-frame';

const motion = matchMedia('(prefers-reduced-motion: reduce)');

function playOffscreen(canvas: HTMLCanvasElement, name: string, signal: AbortSignal) {
  return new Promise<DOMRect | undefined>((resolve, reject) => {
    const worker = new Worker(new URL('./intro-worker.ts', import.meta.url), { type: 'module' });
    let frame = 0;
    let ctx: ImageBitmapRenderingContext | null = null;
    const stop = () => {
      cancelAnimationFrame(frame);
      worker.terminate();
      signal.removeEventListener('abort', abort);
    };
    const abort = () => {
      stop();
      resolve(undefined);
    };
    const failed = () => {
      stop();
      if (ctx) resolve(undefined);
      else reject(new Error('Offscreen WebGL unavailable'));
    };
    signal.addEventListener('abort', abort);
    worker.onerror = (event) => {
      event.preventDefault();
      failed();
    };
    worker.onmessageerror = failed;
    worker.onmessage = ({ data }: MessageEvent<Frame | 'ready' | null>) => {
      if (!data) return failed();
      if (data !== 'ready') {
        const { image, word } = data;
        ctx ??= canvas.getContext('bitmaprenderer');
        if (!ctx) {
          image.close();
          return failed();
        }
        if (canvas.width !== image.width) canvas.width = image.width;
        if (canvas.height !== image.height) canvas.height = image.height;
        ctx.transferFromImageBitmap(image);
        canvas.classList.add('is-lit');
        if (word) {
          stop();
          return resolve(word);
        }
      }
      frame = requestAnimationFrame((now) => {
        const viewport = { innerWidth, innerHeight, devicePixelRatio, scrollY };
        worker.postMessage({ now, viewport, rect: canvas.getBoundingClientRect().toJSON() });
      });
    };
    worker.postMessage(name);
  });
}

export async function playIntro(canvas: HTMLCanvasElement, signal: AbortSignal): Promise<DOMRect | undefined> {
  const name = matchMedia('(max-aspect-ratio: 5/4)').matches ? 'intro-m' : 'intro';
  if (typeof Worker !== 'undefined' && typeof OffscreenCanvas !== 'undefined' && typeof ImageBitmapRenderingContext !== 'undefined') {
    try {
      return await playOffscreen(canvas, name, signal);
    } catch {
      if (signal.aborted) return;
    }
  }
  const slab = new Slab(canvas, name);
  let frame = 0;
  signal.addEventListener('abort', () => {
    cancelAnimationFrame(frame);
    if (canvas.classList.contains('is-lit')) window.setTimeout(() => slab.dispose(), 600);
    else slab.dispose();
  });
  await slab.load(true);
  if (signal.aborted || !slab.ready) return;
  const render = introFrame(slab);
  slab.attachDirect();
  return new Promise((resolve) => {
    signal.addEventListener('abort', () => resolve(undefined), { once: true });
    const draw = (now: number) => {
      if (!slab.ready) return resolve(undefined);
      const word = render(now, window);
      if (!word) {
        frame = requestAnimationFrame(draw);
        return;
      }
      slab.detachDirect(true);
      canvas.classList.add('is-lit');
      resolve(word);
    };
    frame = requestAnimationFrame(draw);
  });
}

async function mount(canvas: HTMLCanvasElement): Promise<void> {
  const key = canvas.dataset.slab!;
  const slab = new Slab(canvas, key);
  const priority = new IntersectionObserver((entries) => {
    slab.visible = entries[entries.length - 1].isIntersecting;
  });
  priority.observe(canvas);
  try {
    await slab.load();
  } catch (error) {
    slab.dispose();
    throw error;
  } finally {
    priority.disconnect();
  }
  const end = Number(slab.manifest.end);
  slab.hold[1] = 0.1;
  slab.done[1] = end - 0.58;
  let elapsed = 0;
  let last = 0;
  let visible = false;
  let frame = 0;
  let settle = 0;
  let slow = 0;
  const draw = (now: number) => {
    frame = 0;
    if (!visible || !slab.ready) return;
    const r = slab.syncRect();
    const dt = last ? Math.min(60, now - last) : 0;
    last = now;
    const started = r.top < innerHeight * 0.87;
    const before = elapsed;
    if (motion.matches) elapsed = 1600;
    else if (started) elapsed = Math.min(1600, elapsed + dt);
    const running = elapsed < 1600 && started;
    if (running && dt > 29) slow++;
    if (before < 1600 && elapsed === 1600) slab.invalidateFull();
    slab.time = elapsed === 1600 ? 30 : 0.16 + (elapsed / 1600) * (end + 1.35);
    slab.draw(now / 1000, false, running && slow >= 5 && devicePixelRatio > 1 ? 0.78 : 1);
    canvas.classList.add('is-lit');
    if (running || slab.warm) schedule();
  };
  function schedule() {
    if (visible && !frame) frame = requestAnimationFrame(draw);
  }
  const resize = () => {
    if (key === 'everything') {
      const layout = canvas.clientWidth < canvas.clientHeight ? 'compact' : 'view';
      slab.view = slab.manifest[layout] as [number, number, number];
    } else slab.view = [800, 344, innerWidth < 720 ? 1110 : 1600];
    slab.invalidateFull();
  };
  const onScroll = () => {
    if (elapsed === 0) schedule();
    clearTimeout(settle);
    settle = window.setTimeout(schedule, 110);
  };
  const observer = new IntersectionObserver((entries) => {
    slab.visible = visible = entries[entries.length - 1].isIntersecting;
    if (visible) {
      last = 0;
      window.addEventListener('scroll', onScroll, { passive: true });
      schedule();
    } else {
      window.removeEventListener('scroll', onScroll);
      clearTimeout(settle);
    }
  });
  canvas.addEventListener('invalidate', schedule);
  new ResizeObserver(resize).observe(canvas);
  motion.addEventListener('change', schedule);
  canvas.addEventListener('pointermove', (e) => {
    if (motion.matches || e.pointerType === 'touch') return;
    slab.syncRect();
    slab.pointer(e.clientX, e.clientY, true);
    schedule();
  });
  canvas.addEventListener('pointerleave', () => {
    slab.pointer(0, 0, false);
    schedule();
  });
  resize();
  observer.observe(canvas);
}

export function mountSlabs(): void {
  let settle = 0;
  window.addEventListener('scroll', () => {
    setScrolling(true);
    clearTimeout(settle);
    settle = window.setTimeout(() => setScrolling(false), 110);
  }, { passive: true });
  const lazy = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        const canvas = entry.target as HTMLCanvasElement;
        lazy.unobserve(canvas);
        void mount(canvas).catch(() => canvas.classList.add('is-off'));
      }
    },
    { rootMargin: '120% 0px' },
  );
  for (const canvas of document.querySelectorAll('main canvas[data-slab]')) lazy.observe(canvas);
}
