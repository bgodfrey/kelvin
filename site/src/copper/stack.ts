import { copper, lastLayer, type Track, type Pad } from './board';
import { metal } from './metal';

function wireframe(ctx: CanvasRenderingContext2D, tracks: Track[], pads: Pad[]) {
  const layers = Array.from({ length: lastLayer + 1 }, (_, i) => ({
    lines: tracks.filter((line) => line[5] === i),
    pins: pads.filter((p) => p[4] <= i && p[5] >= i),
  }));
  return (yaw: number, pitch: number, gap: number) => {
    const size = ctx.canvas.width;
    ctx.resetTransform();
    ctx.clearRect(0, 0, size, size);
    ctx.translate(size / 2, size * .481);
    ctx.scale(size / 146, size / 146);
    const step = gap * Math.cos(pitch);
    for (let i = lastLayer; i >= 0; i--) {
      const { lines, pins } = layers[i];
      ctx.save();
      ctx.translate(0, (i - lastLayer / 2) * step);
      ctx.scale(1, Math.sin(pitch));
      ctx.rotate(yaw);
      ctx.lineCap = 'round';
      ctx.strokeStyle = i % 2 ? '#a64a22' : '#cc723d';
      for (const [x, y, ex, ey, w] of lines) {
        ctx.lineWidth = w;
        ctx.beginPath();
        ctx.moveTo(x, y);
        ctx.lineTo(ex, ey);
        ctx.stroke();
        if (w > 2) {
          ctx.save();
          ctx.strokeStyle = '#efb48d';
          ctx.lineWidth = w - .9;
          ctx.stroke();
          ctx.restore();
        }
      }
      ctx.fillStyle = '#ce6528';
      for (const [x, y, radius, bore, start, end] of pins) {
        if (i < end) {
          ctx.save();
          ctx.translate(x, y);
          ctx.rotate(-yaw);
          ctx.fillRect(-radius, 0, 2 * radius, step / Math.sin(pitch));
          ctx.restore();
        }
        if (i !== start && i !== end) continue;
        ctx.beginPath();
        ctx.arc(x, y, radius, 0, Math.PI * 2);
        if (bore) ctx.arc(x, y, bore, 0, Math.PI * 2, true);
        ctx.fill();
      }
      ctx.restore();
    }
  };
}

export function mountStack(host: HTMLElement) {
  const { tracks, pads } = copper();
  const motion = matchMedia('(prefers-reduced-motion: reduce)');
  let canvas = document.createElement('canvas');
  let gl = canvas.getContext('webgl2', { antialias: true, powerPreference: 'low-power' });
  function renderer() {
    if (gl) {
      try {
        return metal(gl, tracks, pads);
      } catch (error) {
        console.warn('Using Canvas for the copper stack', error);
        gl = null;
        const fallback = document.createElement('canvas');
        canvas.replaceWith(fallback);
        canvas = fallback;
      }
    }
    return wireframe(canvas.getContext('2d')!, tracks, pads);
  }
  let draw = renderer();
  let active = false;
  let frame = 0;
  let previous = -1;
  function update() {
    frame = 0;
    if (!active || gl?.isContextLost()) return;
    const rect = host.getBoundingClientRect();
    const size = Math.round(rect.width * 2);
    const center = (rect.top + rect.height / 2) / innerHeight;
    const t = motion.matches ? .9 : Math.max(0, Math.min(1, (1.11 - center) / .64));
    if (!size || (size === canvas.width && t === previous)) return;
    if (canvas.width !== size) canvas.width = canvas.height = size;
    previous = t;
    const open = t * t * (3 - 2 * t);
    draw(.23 + open * .52 + t * .13, .95 - open * .51, 1.07 + open * 5.15, open);
  }
  function schedule() {
    if (active && !frame) frame = requestAnimationFrame(update);
  }
  canvas.addEventListener('webglcontextlost', (e) => e.preventDefault());
  canvas.addEventListener('webglcontextrestored', () => {
    draw = renderer();
    previous = -1;
    schedule();
  });
  host.append(canvas);
  new IntersectionObserver(([entry]) => {
    active = entry.isIntersecting;
    if (active) {
      window.addEventListener('scroll', schedule, { passive: true });
      schedule();
    } else {
      window.removeEventListener('scroll', schedule);
    }
  }, { rootMargin: '120px 0px' }).observe(host);
  motion.addEventListener('change', schedule);
  window.addEventListener('resize', schedule);
  new ResizeObserver(schedule).observe(host);
}
