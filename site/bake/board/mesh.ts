import { holes, packages, switches, passives, usb, crystal, leds, leads } from './model';

type Point = [number, number, number];
export const materials = {
  mask: 0,
  edge: 1,
  gold: 2,
  silver: 3,
  plastic: 4,
  chip: 5,
  ceramic: 6,
  orange: 7,
  socket: 8,
  amber: 9,
  foil: 10,
};

function outline(x: number, y: number, z: number, w: number, h: number, r: number, steps = 3) {
  const points: Point[] = [];
  for (let i = 0; i < 4; i++) {
    const cx = x + (i === 1 || i === 2 ? -1 : 1) * (w / 2 - r);
    const cy = y + (i < 2 ? 1 : -1) * (h / 2 - r);
    for (let j = 0; j <= steps; j++) {
      const t = ((i + j / steps) * Math.PI) / 2;
      points.push([cx + Math.cos(t) * r, cy + Math.sin(t) * r, z]);
    }
  }
  return points;
}

function circle(x: number, y: number, z: number, radius: number) {
  return Array.from({ length: 32 }, (_, i): Point => {
    const a = (i * Math.PI) / 16;
    return [x + radius * Math.cos(a), y + radius * Math.sin(a), z];
  });
}

export function mesh() {
  const { mask, edge, gold, silver, plastic, chip, ceramic, orange, socket, amber, foil } = materials;
  const data: number[] = [];
  function face(a: Point, b: Point, c: Point, material: number, d?: Point) {
    const x = b[0] - a[0],
      y = b[1] - a[1],
      z = b[2] - a[2];
    const u = c[0] - a[0],
      v = c[1] - a[1],
      w = c[2] - a[2];
    const nx = y * w - z * v,
      ny = z * u - x * w,
      nz = x * v - y * u;
    const vertex = (p: Point) => data.push(p[0], p[1], p[2], nx, ny, nz, material);
    vertex(a);
    vertex(b);
    vertex(c);
    if (d) {
      vertex(a);
      vertex(c);
      vertex(d);
    }
  }
  function bridge(a: Point[], b: Point[], material: number) {
    for (let i = 0; i < a.length; i++) {
      const j = (i + 1) % a.length;
      face(a[i], a[j], b[j], material, b[i]);
    }
  }
  function cap(ring: Point[], material: number) {
    for (let i = 1; i < ring.length - 1; i++) face(ring[0], ring[i], ring[i + 1], material);
  }
  function block(
    x: number,
    y: number,
    z: number,
    w: number,
    h: number,
    depth: number,
    material: number,
    b = 0.055,
    r = b * 1.65,
    top = material,
  ) {
    const steps = r > 0.18 ? 5 : 1;
    const rim = outline(x, y, z + depth - b, w, h, r, steps);
    const lid = outline(x, y, z + depth, w - 2 * b, h - 2 * b, r - b, steps);
    bridge(outline(x, y, z, w, h, r, steps), rim, material);
    bridge(rim, lid, material);
    cap(lid, top);
  }
  function button(x: number, y: number, z: number, r: number, h: number, material: number) {
    const shoulder = circle(x, y, z + h - 0.08, r);
    const lid = circle(x, y, z + h, r - 0.07);
    bridge(circle(x, y, z, r), shoulder, material);
    bridge(shoulder, lid, material);
    cap(lid, material);
  }

  block(28, 13, -1.5, 56, 26, 1.5, edge, 0.085, 2.35, mask);
  for (const { x, y, ring, radius } of holes) {
    const lip = circle(x, y, 0.054, radius + 0.042);
    const rim = circle(x, y, 0.054, ring - 0.041);
    const inner = circle(x, y, -0.025, radius);
    bridge(circle(x, y, 0, ring), rim, gold);
    bridge(rim, lip, gold);
    bridge(lip, inner, gold);
    bridge(inner, circle(x, y, -1.5, radius), gold);
  }

  for (const { x, y, w, h, ref } of packages) {
    const main = ref === 'U1';
    block(x, y, 0.1, w - 0.16, h - 0.16, 0.75, plastic, 0.08, 0.2);
    block(x, y, 0.7, w, h, 0.88, plastic, main ? 0.167 : 0.14, 0.24, chip);
    if (!main) button(x - 1.28, y - 1.83, 1.57, 0.23, 0.1, socket);
  }
  for (const { x, y, dx, dy, size } of leads) {
    const point = (u: number, v: number, z: number): Point => [x + dx * u - dy * v, y + dy * u + dx * v, z];
    const path = [
      [-0.04, 0.87],
      [0.23, 0.87],
      [0.38, 0.74],
      [0.52, 0.27],
      [0.65, 0.18],
      [1.06, 0.18],
      [1.13, 0.08],
      [1.13, 0.02],
      [0.56, 0.02],
      [0.39, 0.15],
      [0.25, 0.62],
      [0.16, 0.7],
      [-0.04, 0.7],
    ];
    const sides = [-1, 1].map((side) => path.map(([d, z]) => point(d, (side * size) / 2, z)));
    bridge(sides[0], sides[1], silver);
    for (const sidePath of sides) {
      for (let i = 0; i < 6; i++) face(sidePath[i], sidePath[i + 1], sidePath[11 - i], silver, sidePath[12 - i]);
    }
  }
  for (const { x, y, size, vertical, ceramic: tan } of passives) {
    const part = (offset: number, len: number, breadth: number, d: number, m: number) =>
      block(
        x + (vertical ? 0 : offset),
        y + (vertical ? offset : 0),
        0,
        vertical ? breadth : len,
        vertical ? len : breadth,
        d,
        m,
        0.055,
      );
    part(0, size * 0.63, size * 0.49, size * 0.376, tan ? ceramic : plastic);
    for (const s of [-1, 1]) part(s * size * 0.419, size * 0.256, size * 0.53, size * 0.405, silver);
  }
  const { x, y, w, h } = crystal;
  block(x, y, 0, w, h, 0.53, plastic);
  block(x, y, 0.51, w - 0.05, h - 0.05, 0.35, silver, 0.08, 0.54);
  block(x, y, 0.85, w - 0.46, h - 0.46, 0.28, foil, 0.087, 0.41);
  button(x - 1.71, y + 0.79, 1.125, 0.177, 0.09, plastic);
  for (const y of switches) {
    const x = 49.2;
    for (const i of [-1, 1])
      for (const j of [-1, 1]) {
        block(x + 2.23 * i, y + 1.36 * j, 0, 1, 0.8, 0.24, silver);
        button(x + 1.56 * i, y + 1.56 * j, 1.5, 0.24, 0.24, plastic);
      }
    block(x, y, 0, 4.54, 4.54, 1.35, plastic, 0.15, 0.32);
    block(x, y, 1.32, 4.35, 4.35, 0.29, silver, 0.08, 0.38);
    button(x, y, 1.57, 1.56, 0.18, socket);
    button(x, y, 1.66, 1.31, 0.78, y === switches[1] ? orange : plastic);
  }
  for (const y of leds) {
    block(53.16, y, 0, 1.84, 0.82, 0.49, silver);
    block(53.16, y, 0.19, 1.17, 0.84, 0.52, y === leds[0] ? amber : ceramic);
  }
  const mouth = (x: number, b: number) =>
    outline(usb.y, 1.72, x, usb.h - 2 * b, 3.36 - 2 * b, 1.53 - b, 10).map(([y, z, x]): Point => [x, y, z]);
  bridge(mouth(-1.02, 0), mouth(6.52, 0), foil);
  bridge(mouth(-1.09, 0.06), mouth(-1.02, 0), silver);
  bridge(mouth(-1.09, 0.24), mouth(-1.09, 0.06), silver);
  bridge(mouth(4.88, 0.24), mouth(-1.09, 0.24), socket);
  cap(mouth(4.88, 0.22), socket);
  block(5.7, 13, 0, 1.58, 7.82, 3.19, plastic, 0.26, 0.46);
  block(2.09, 13, 1.42, 5.68, 6.43, 0.56, plastic, 0.084, 0.21);
  for (let i = 0; i < 12; i++) {
    block(1.38, 10.25 + 0.5 * i, 1.95, 3.72, 0.23, 0.073, gold, 0.025);
    block(6.98, 10.25 + 0.5 * i, 0, 1.05, 0.26, 0.34, silver);
  }
  for (const i of [-1, 1]) {
    for (const x of [1.35, 5.45]) block(x, 13 + i * 4.38, 0, 1.41, 0.8, 0.56, silver);
    block(2.69, 13 + i * 1.86, 3.395, 2.72, 0.71, 0.065, socket, 0.022, 0.24);
    block(2.9, 13 + i * 1.86, 3.44, 2.1, 0.51, 0.062, silver, 0.025, 0.18);
  }
  return new Float32Array(data);
}
