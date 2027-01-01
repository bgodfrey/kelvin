import { program } from '../webgl';
import { FRAG, VERT } from './shader';

export type Manifest = {
  name: string;
  W: number;
  H: number;
  w: number;
  h: number;
  tw: number;
  th: number;
  tmax: number;
  [key: string]: unknown;
};

export type Viewport = Pick<Window, 'innerWidth' | 'innerHeight' | 'devicePixelRatio' | 'scrollY'>;

export interface Rect {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

const BASE = '/slabs/';
const MAPS = ['mask.webp', 'shade.webp', 'sdf.webp', 'tim.png', 'nx.webp', 'ny.webp'] as const;
const SAMPLERS = ['uMask', 'uShade', 'uSdf', 'uTim', 'uNx', 'uNy'] as const;
const TIM = 3;
const STRIP_ROWS = 384;
const NOISE_UNIT = 6;
const NOISE_SIZE = 128;
const UNIFORMS = [
  'uScreen',
  'uPulse',
  'uTexSize',
  'uTimSize',
  'uCrop',
  'uTime',
  'uCool',
  'uDone',
  'uHold',
  'uPtr',
  'uClock',
  'uPx',
  'uPageY',
  'uView',
  'uRail',
  'uFlags',
] as const;

async function bitmap(url: string): Promise<ImageBitmap> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${url}: ${res.status}`);
  return createImageBitmap(await res.blob(), { colorSpaceConversion: 'none', premultiplyAlpha: 'none' });
}

function buildNoiseTexture(): Uint8Array {
  const N = NOISE_SIZE;
  const g1 = new Float32Array(N * N);
  const g2 = new Float32Array(N * N);
  let seed = 1337;
  const rand = () => {
    seed = (seed * 16807) % 2147483647;
    return (seed - 1) / 2147483646;
  };
  for (let i = 0; i < N * N; i++) g1[i] = rand();
  for (let i = 0; i < N * N; i++) g2[i] = rand();
  const sample = (g: Float32Array, x: number, y: number, period: number) => {
    const ix = Math.floor(x);
    const iy = Math.floor(y);
    const x0 = ((ix % period) + period) % period;
    const y0 = ((iy % period) + period) % period;
    const x1 = (x0 + 1) % period;
    const y1 = (y0 + 1) % period;
    let fx = x - ix;
    let fy = y - iy;
    fx = fx * fx * (3 - 2 * fx);
    fy = fy * fy * (3 - 2 * fy);
    const a = g[y0 * N + x0];
    const b = g[y0 * N + x1];
    const c = g[y1 * N + x0];
    const d = g[y1 * N + x1];
    return a + (b - a) * fx + (c - a) * fy + (a - b - c + d) * fx * fy;
  };
  const out = new Uint8Array(N * N * 4);
  for (let y = 0; y < N; y++) {
    for (let x = 0; x < N; x++) {
      let fbm = 0;
      let amp = 0.5;
      let p = 16;
      for (let oct = 0; oct < 4; oct++) {
        fbm += amp * sample(g1, (x / N) * p, (y / N) * p, p);
        p *= 2;
        amp *= 0.5;
      }
      const vn = sample(g2, (x / N) * 32, (y / N) * 32, 32);
      const idx = (y * N + x) * 4;
      out[idx] = Math.round(g1[y * N + x] * 255);
      out[idx + 1] = Math.round(fbm * 255);
      out[idx + 2] = Math.round(vn * 255);
      out[idx + 3] = 255;
    }
  }
  return out;
}

interface UploadJob {
  slab: Slab;
  step: () => boolean;
}

const slabs = new Set<Slab>();
const uploads: UploadJob[] = [];
let pumping = false;
let scrolling = false;

export function setScrolling(on: boolean): void {
  scrolling = on;
}

const later: (run: (deadline?: IdleDeadline) => void) => void =
  'requestIdleCallback' in globalThis
    ? (run) => requestIdleCallback(run, { timeout: 300 })
    : (run) => setTimeout(() => run(), 16);

function pump(deadline?: IdleDeadline): void {
  if (!uploads.length) {
    pumping = false;
    return;
  }
  let idx = uploads.findIndex((u) => u.slab.visible);
  if (idx < 0) {
    if (scrolling && (!deadline || deadline.timeRemaining() < 6)) {
      later(pump);
      return;
    }
    idx = 0;
  }
  const job = uploads[idx];
  const done = job.step();
  if (done) uploads.splice(idx, 1);
  if (uploads.length) later(pump);
  else pumping = false;
}

function enqueue(slab: Slab, step: () => boolean): void {
  uploads.push({ slab, step });
  if (pumping) return;
  pumping = true;
  later(pump);
}

class Gpu {
  readonly gl: WebGL2RenderingContext;
  readonly loc: Record<string, WebGLUniformLocation | null> = {};
  alive = true;
  directSlab: Slab | null = null;

  constructor(readonly canvas: HTMLCanvasElement | OffscreenCanvas = document.createElement('canvas')) {
    const gl = this.canvas.getContext('webgl2', {
      antialias: false,
      alpha: false,
      powerPreference: 'high-performance',
    });
    if (!gl) throw new Error('webgl2');
    this.gl = gl;
    this.canvas.addEventListener('webglcontextlost', (e: Event) => {
      e.preventDefault();
      this.alive = false;
      for (const slab of slabs) slab.drop();
    });
    this.canvas.addEventListener('webglcontextrestored', () => {
      this.setup();
      this.alive = true;
      for (const slab of slabs) if (!slab.parked) void slab.load().then(() => slab.invalidateFull());
    });
    this.setup();
  }

  private setup(): void {
    const gl = this.gl;
    const prog = program(gl, VERT, FRAG);
    gl.useProgram(prog);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
    const a = gl.getAttribLocation(prog, 'aPos');
    gl.enableVertexAttribArray(a);
    gl.vertexAttribPointer(a, 2, gl.FLOAT, false, 0, 0);
    gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL, gl.NONE);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
    SAMPLERS.forEach((name, unit) => gl.uniform1i(gl.getUniformLocation(prog, name), unit));
    gl.uniform1i(gl.getUniformLocation(prog, 'uNoise'), NOISE_UNIT);
    for (const n of UNIFORMS) this.loc[n] = gl.getUniformLocation(prog, n);

    const noise = gl.createTexture()!;
    gl.activeTexture(gl.TEXTURE0 + NOISE_UNIT);
    gl.bindTexture(gl.TEXTURE_2D, noise);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
    gl.texImage2D(
      gl.TEXTURE_2D,
      0,
      gl.RGBA8,
      NOISE_SIZE,
      NOISE_SIZE,
      0,
      gl.RGBA,
      gl.UNSIGNED_BYTE,
      buildNoiseTexture(),
    );
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.REPEAT);
  }

  texture(unit: number, img: ImageBitmap): WebGLTexture {
    const gl = this.gl;
    const linear = unit !== TIM;
    const t = gl.createTexture()!;
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, t);
    if (linear) {
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, gl.RED, gl.UNSIGNED_BYTE, img);
      gl.generateMipmap(gl.TEXTURE_2D);
    } else {
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, img);
    }
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, linear ? gl.LINEAR_MIPMAP_NEAREST : gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, linear ? gl.LINEAR : gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    img.close();
    return t;
  }

  allocTexture(unit: number, w: number, h: number): WebGLTexture {
    const gl = this.gl;
    const linear = unit !== TIM;
    const t = gl.createTexture()!;
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, t);
    const levels = linear ? Math.floor(Math.log2(Math.max(w, h))) + 1 : 1;
    gl.texStorage2D(gl.TEXTURE_2D, levels, linear ? gl.R8 : gl.RGBA8, w, h);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, linear ? gl.LINEAR_MIPMAP_NEAREST : gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, linear ? gl.LINEAR : gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return t;
  }

  uploadStrip(unit: number, tex: WebGLTexture, img: ImageBitmap, y: number, h: number, finish: boolean): void {
    const gl = this.gl;
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    gl.pixelStorei(gl.UNPACK_ROW_LENGTH, img.width);
    gl.pixelStorei(gl.UNPACK_SKIP_ROWS, y);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, y, img.width, h, gl.RED, gl.UNSIGNED_BYTE, img);
    gl.pixelStorei(gl.UNPACK_SKIP_ROWS, 0);
    gl.pixelStorei(gl.UNPACK_ROW_LENGTH, 0);
    if (finish) {
      gl.generateMipmap(gl.TEXTURE_2D);
      img.close();
    }
  }

  fit(w: number, h: number, exact = false): void {
    const c = this.canvas;
    if (exact) {
      if (c.width !== w || c.height !== h) {
        c.width = w;
        c.height = h;
      }
      return;
    }
    if (c.width >= w && c.height >= h) return;
    c.width = Math.max(c.width, w);
    c.height = Math.max(c.height, h);
  }
}

let gpu: Gpu | null | undefined;

function shared(): Gpu {
  if (gpu === undefined) {
    try {
      gpu = new Gpu();
    } catch {
      gpu = null;
    }
  }
  if (!gpu) throw new Error('webgl2');
  return gpu;
}

export class Slab {
  time = 0;
  cool = 0;
  focus: [number, number] = [0.5, 0.5];
  view: [number, number, number] | null = null;
  readonly done = new Float32Array(16).fill(1e6);
  readonly hold = new Float32Array(16);
  readonly pulse = new Float32Array(16).fill(-10);
  readonly ptr = new Float32Array(3);
  readonly rail = new Float32Array([1e5, 1e5, 1, 0]);
  readonly rect: Rect = { left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0 };
  manifest!: Manifest;
  ready = false;
  visible = false;
  dirty = true;
  parked = false;
  fuzzy = false;
  lastTop = NaN;
  scale = 1;
  private gpu: Gpu;
  private ctx?: CanvasRenderingContext2D;
  private tex: WebGLTexture[] = [];
  private loading = 0;
  private ptrTarget = new Float32Array(3);
  private movedAt = 0;
  private flowClock = 0;
  private drawnAt = 0;
  private fullDrawn = false;

  get hasFullFrame(): boolean {
    return this.fullDrawn;
  }

  constructor(
    readonly canvas: HTMLCanvasElement | OffscreenCanvas,
    readonly name: string,
  ) {
    if ('getBoundingClientRect' in canvas) {
      this.gpu = shared();
      const ctx = canvas.getContext('2d', { alpha: false });
      if (!ctx) throw new Error('2d');
      this.ctx = ctx;
    } else {
      this.gpu = new Gpu(canvas);
      this.gpu.directSlab = this;
    }
    slabs.add(this);
  }

  syncRect(): Rect {
    if (!('getBoundingClientRect' in this.canvas)) return this.rect;
    const r = this.canvas.getBoundingClientRect();
    this.rect.left = r.left;
    this.rect.top = r.top;
    this.rect.right = r.right;
    this.rect.bottom = r.bottom;
    this.rect.width = r.width;
    this.rect.height = r.height;
    return this.rect;
  }

  attachDirect(): void {
    if (!('parentElement' in this.canvas) || !('className' in this.gpu.canvas)) return;
    const parent = this.canvas.parentElement;
    if (!parent || this.gpu.directSlab === this) return;
    this.gpu.directSlab = this;
    this.gpu.canvas.className = 'slab is-lit';
    this.gpu.canvas.setAttribute('aria-hidden', 'true');
    parent.append(this.gpu.canvas);
  }

  detachDirect(snapshot: boolean): void {
    if (this.gpu.directSlab !== this || !('remove' in this.gpu.canvas)) return;
    if (snapshot && this.ready && this.gpu.alive) {
      this.gpu.directSlab = null;
      this.fullDrawn = false;
      this.draw(this.drawnAt, false, 1);
    } else {
      this.gpu.directSlab = null;
    }
    this.gpu.canvas.remove();
    this.gpu.canvas.className = '';
  }

  invalidateFull(): void {
    this.canvas.dispatchEvent(new Event('invalidate'));
    this.fullDrawn = false;
    this.dirty = true;
  }

  async load(now = false): Promise<void> {
    const turn = ++this.loading;
    const dir = BASE + this.name + '/';
    const [man, ...maps] = await Promise.all([
      this.manifest ?? (fetch(dir + 'manifest.json').then((r) => r.json()) as Promise<Manifest>),
      ...MAPS.map((f) => bitmap(dir + f)),
    ]);
    this.manifest = man;
    const stale = () => turn !== this.loading || this.parked || !this.gpu.alive;
    if (stale()) {
      for (const img of maps) img.close();
      return;
    }
    if (!this.ctx) {
      this.tex = maps.map((img, unit) => this.gpu.texture(unit, img));
      this.ready = true;
      return;
    }
    if (now) {
      const made: WebGLTexture[] = [];
      const yieldTick = () => new Promise<void>((r) => setTimeout(r, 0));
      for (let unit = 0; unit < maps.length; unit++) {
        if (stale()) {
          for (let i = unit; i < maps.length; i++) maps[i].close();
          if (this.gpu.alive) for (const t of made) this.gpu.gl.deleteTexture(t);
          return;
        }
        const img = maps[unit];
        if (unit === TIM || img.height <= 1600) {
          made.push(this.gpu.texture(unit, img));
        } else {
          const tex = this.gpu.allocTexture(unit, img.width, img.height);
          const half = Math.ceil(img.height / 2);
          this.gpu.uploadStrip(unit, tex, img, 0, half, false);
          await yieldTick();
          if (stale()) {
            for (let i = unit; i < maps.length; i++) maps[i].close();
            if (this.gpu.alive) {
              this.gpu.gl.deleteTexture(tex);
              for (const t of made) this.gpu.gl.deleteTexture(t);
            }
            return;
          }
          this.gpu.uploadStrip(unit, tex, img, half, img.height - half, true);
          made.push(tex);
        }
        if (unit < maps.length - 1) await yieldTick();
      }
      this.tex = made;
      this.ready = true;
      this.fullDrawn = false;
      this.dirty = true;
      return;
    }
    await new Promise<void>((done) => {
      const made: WebGLTexture[] = [];
      let unit = 0;
      let y = 0;
      let curTex: WebGLTexture | null = null;
      const cleanup = () => {
        for (let i = unit; i < maps.length; i++) maps[i].close();
        if (this.gpu.alive) {
          for (const t of made) this.gpu.gl.deleteTexture(t);
          if (curTex) this.gpu.gl.deleteTexture(curTex);
        }
        done();
      };
      enqueue(this, () => {
        if (stale()) {
          cleanup();
          return true;
        }
        const img = maps[unit];
        if (unit === TIM) {
          made.push(this.gpu.texture(unit, img));
          unit++;
        } else {
          if (!curTex) {
            curTex = this.gpu.allocTexture(unit, img.width, img.height);
            y = 0;
          }
          const h = Math.min(STRIP_ROWS, img.height - y);
          const endOfMap = y + h >= img.height;
          this.gpu.uploadStrip(unit, curTex, img, y, h, endOfMap);
          y += h;
          if (endOfMap) {
            made.push(curTex);
            curTex = null;
            unit++;
          }
        }
        if (unit < maps.length) return false;
        this.tex = made;
        this.ready = true;
        this.fullDrawn = false;
        this.dirty = true;
        done();
        return true;
      });
    });
  }

  drop(): void {
    this.loading++;
    this.ready = false;
    this.fullDrawn = false;
    if (this.gpu.alive) for (const t of this.tex) this.gpu.gl.deleteTexture(t);
    this.tex = [];
  }

  park(on: boolean): void {
    if (on === this.parked) return;
    this.parked = on;
    if (on) {
      this.drop();
      this.canvas.width = 0;
      this.canvas.height = 0;
    } else void this.load();
  }

  dispose(): void {
    this.detachDirect(false);
    this.drop();
    this.canvas.width = 0;
    this.canvas.height = 0;
    slabs.delete(this);
  }

  pointer(clientX: number, clientY: number, on: boolean): void {
    const r = this.rect.width > 0 ? this.rect : this.syncRect();
    if (r.width === 0) return;
    const inside = on && clientX >= r.left && clientX <= r.right && clientY >= r.top && clientY <= r.bottom;
    if (!inside && this.ptrTarget[2] === 0 && this.ptr[2] <= 0.005) return;
    if (inside) {
      const c = this.crop(r.width, r.height);
      this.ptrTarget[0] = ((clientX - r.left) / r.width) * c[0] + c[2];
      this.ptrTarget[1] = ((clientY - r.top) / r.height) * c[1] + c[3];
    }
    this.ptrTarget[2] = inside ? 1 : 0;
    this.movedAt = performance.now();
  }

  private crop(cw: number, ch: number): [number, number, number, number] {
    const m = this.manifest;
    const ca = cw / ch;
    const ta = m.W / m.H;
    if (this.view) {
      let w = this.view[2] / m.W;
      let h = (w * ta) / ca;
      if (h > 1) {
        w /= h;
        h = 1;
      }
      const x0 = Math.min(1 - w, Math.max(0, this.view[0] / m.W - w / 2));
      const y0 = Math.min(1 - h, Math.max(0, this.view[1] / m.H - h / 2));
      return [w, h, x0, y0];
    }
    let sx = 1;
    let sy = 1;
    if (ca > ta) sy = ta / ca;
    else sx = ca / ta;
    return [sx, sy, (1 - sx) * this.focus[0], (1 - sy) * this.focus[1]];
  }

  toClient(x: number, y: number): [number, number] {
    const r = this.syncRect();
    const c = this.crop(r.width, r.height);
    const m = this.manifest;
    return [r.left + ((x / m.W - c[2]) / c[0]) * r.width, r.top + ((y / m.H - c[3]) / c[1]) * r.height];
  }

  toLocalY(clientY: number): number {
    const r = this.rect.width > 0 ? this.rect : this.syncRect();
    const c = this.crop(r.width, r.height);
    return (((clientY - r.top) / r.height) * c[1] + c[3]) * this.manifest.H;
  }

  get railHot(): boolean {
    if (!this.manifest || this.rail[3] <= 0.002 || this.rail[1] > 9e4) return false;
    return this.rail[0] >= 0.4 && this.rail[0] <= (this.manifest.H + 600) / 40 + this.rail[2] * 7.5;
  }

  private isTimedHot(): boolean {
    for (let g = 0; g < 16; g++) if (this.pulse[g] > 0) return true;
    if (this.cool >= 0.999 || this.time <= 0 || this.time >= 18) return false;
    for (let g = 0; g < 16; g++) if (this.done[g] < 1e5 && this.time < this.done[g] + 1.95) return true;
    return false;
  }

  draw(clock: number, moving = false, scaleCap = 1, viewport: Viewport = window): void {
    if (!this.ready || !this.gpu.alive) return;
    const direct = this.gpu.directSlab === this;
    if (this.gpu.directSlab && !direct) return;
    const { gl, loc } = this.gpu;
    const cv = this.canvas;
    const r = this.rect.width > 0 ? this.rect : this.syncRect();
    const cw = r.width;
    const ch = r.height;
    if (cw === 0 || ch === 0) return;
    const dpr = Math.min(viewport.devicePixelRatio || 1, 2);
    const k = Math.min(dpr, Math.max(2880, this.manifest.w) / cw);
    const pw = Math.round(cw * k);
    const ph = Math.round(ch * k);
    if (!direct && (cv.width !== pw || cv.height !== ph)) {
      cv.width = pw;
      cv.height = ph;
      this.fullDrawn = false;
    }
    const dt = Math.max(0, Math.min(0.05, clock - this.drawnAt));
    const settled = performance.now() - this.movedAt > 430;
    for (let i = 0; i < 3; i++) {
      const blend = settled ? 1 : 1 - Math.exp(-dt * (i === 2 ? 12 : 18));
      this.ptr[i] += (this.ptrTarget[i] - this.ptr[i]) * blend;
    }

    const c = this.crop(cw, ch);
    const m = this.manifest;
    const vw = viewport.innerWidth;
    const vh = viewport.innerHeight;
    const baseScale = direct ? 1 : moving ? Math.min(0.75, 1.15 / k) : 1;
    this.scale = Math.min(baseScale, scaleCap);

    let vy0 = 0;
    let vy1 = ph;
    if (!direct && this.fullDrawn) {
      const pad = moving ? Math.round(96 * k) : Math.round(16 * k);
      vy0 = Math.max(0, Math.floor(-r.top * k) - pad);
      vy1 = Math.min(ph, Math.ceil((vh - r.top) * k) + pad);
      if (vy1 <= vy0) {
        this.dirty = false;
        return;
      }
    }
    const slicePx = vy1 - vy0;
    const f0 = vy0 / ph;
    const f1 = vy1 / ph;
    const subCropY = c[1] * (f1 - f0);
    const subCropW = c[3] + c[1] * f0;
    const sw = Math.max(1, Math.round(pw * this.scale));
    const sh = Math.max(1, Math.round(slicePx * this.scale));
    const fullSh = Math.max(1, Math.round(ph * this.scale));

    this.gpu.fit(sw, sh, direct);
    gl.viewport(0, 0, sw, sh);
    this.tex.forEach((t, unit) => {
      gl.activeTexture(gl.TEXTURE0 + unit);
      gl.bindTexture(gl.TEXTURE_2D, t);
    });
    const lod = Math.max(0, Math.log2(Math.max((c[0] * m.w) / sw, (c[1] * m.h) / fullSh)) - 0.6);
    gl.uniform2f(loc.uTexSize, m.W * 1.6, m.H * 1.6);
    gl.uniform2f(loc.uTimSize, m.tw, m.th);
    gl.uniform4f(loc.uCrop, c[0], subCropY, c[2], subCropW);
    gl.uniform1f(loc.uTime, this.time);
    gl.uniform1f(loc.uCool, this.cool);
    gl.uniform1fv(loc.uDone, this.done);
    gl.uniform1fv(loc.uHold, this.hold);
    gl.uniform1fv(loc.uPulse, this.pulse);
    gl.uniform3fv(loc.uPtr, this.ptr);
    gl.uniform4fv(loc.uRail, this.rail);
    gl.uniform4f(loc.uFlags, this.isTimedHot() ? 1 : 0, this.railHot ? 1 : 0, 0, lod);
    this.flowClock += dt;
    this.drawnAt = clock;
    gl.uniform1f(loc.uClock, this.flowClock);
    gl.uniform1f(loc.uPx, k * this.scale);
    const sliceTop = r.top + f0 * r.height;
    const sliceH = (f1 - f0) * r.height;
    gl.uniform4f(loc.uScreen, r.width / vw, sliceH / vh, r.left / vw, sliceTop / vh);
    gl.uniform1f(loc.uPageY, (r.top + viewport.scrollY) * ((m.H * 1.6 * c[1]) / ch) - c[3] * m.H * 1.6);
    gl.uniform1f(loc.uView, vh / vw);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    if (!direct && this.ctx) {
      if (this.scale < 1 && sw > 2 && sh > 2) {
        this.ctx.drawImage(
          this.gpu.canvas,
          0.5,
          this.gpu.canvas.height - sh + 0.5,
          sw - 1,
          sh - 1,
          0,
          vy0,
          pw,
          slicePx,
        );
      } else {
        this.ctx.drawImage(this.gpu.canvas, 0, this.gpu.canvas.height - sh, sw, sh, 0, vy0, pw, slicePx);
      }
      if (vy0 === 0 && vy1 === ph) this.fullDrawn = true;
    }
    this.fuzzy = this.scale < 1;
    this.lastTop = r.top;
    this.dirty = false;
  }

  get warm(): boolean {
    if (this.ptrTarget[2] === 0 && this.ptr[2] < 0.008) {
      this.ptr[2] = 0;
      return false;
    }
    return performance.now() - this.movedAt < 500 && (this.ptr[2] > 0.008 || this.ptrTarget[2] > 0);
  }
}
