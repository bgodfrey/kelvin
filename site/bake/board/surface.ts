import { width, height, holes, pins, rows, packages, switches, passives, usb, crystal, leds, leads } from './model';
import wordmark from '../../public/brand/wordmark-banner.svg?raw';

const logo = new Path2D(wordmark.match(/ d="([^"]+)"/)![1]);
type Point = [number, number];

export function surface(mode: 'mask' | 'board' | 'gerber') {
  const mask = mode === 'mask';
  const design = mode === 'board';
  const canvas = document.createElement('canvas');
  const scale = 48;
  const edge = mask ? 0 : 2;
  canvas.width = scale * (width + edge * 2);
  canvas.height = scale * (height + edge * 2);
  const c = canvas.getContext('2d')!;
  c.scale(scale, scale);
  c.translate(edge, edge);
  c.lineJoin = c.lineCap = 'round';
  function box(x: number, y: number, w: number, h: number, r: number) {
    c.beginPath();
    c.roundRect(x - w / 2, y - h / 2, w, h, r);
  }
  function disk(x: number, y: number, r: number, color: string) {
    c.fillStyle = color;
    c.beginPath();
    c.arc(x, y, r, 0, 2 * Math.PI);
    c.fill();
  }
  function text(value: string, x: number, y: number, size = 0.71, color = silk) {
    c.fillStyle = color;
    c.font = '600 ' + size * scale + 'px Arial';
    c.textAlign = 'center';
    c.textBaseline = 'middle';
    c.save();
    c.scale(1 / scale, 1 / scale);
    c.fillText(value, x * scale, y * scale);
    c.restore();
  }
  function path(points: Point[], color: string, weight: number) {
    c.strokeStyle = color;
    c.lineWidth = weight;
    c.beginPath();
    for (const [x, y] of points) c.lineTo(x, y);
    c.stroke();
  }
  function part(x: number, y: number, w: number, h: number, r = 0.14) {
    if (mask) {
      for (let i = 5; i > 0; i--) {
        box(x + 0.055 * i, y + 0.042 * i, w + i * 0.25, h + i * 0.25, r + i * 0.1);
        c.fillStyle = 'rgba(4,5,7,' + (0.32 - i * 0.05) + ')';
        c.fill();
      }
    } else if (design) {
      box(x, y, w, h, r);
      c.lineWidth = 0.074;
      c.strokeStyle = silk;
      c.stroke();
    }
  }
  const silk = mask ? '#f0eee6' : design ? '#1d3053' : '#efecc9';
  const pad = mask ? '#716e68' : design ? '#da4734' : '#edc378';
  const bg = mask ? '#272a2d' : design ? '#dbe9f7' : '#113936';
  box(28, 13, 56, 26, 2.35);
  c.fillStyle = bg;
  c.fill();
  if (!mask) {
    c.strokeStyle = design ? '#526189' : '#286559';
    c.lineWidth = 0.11;
    c.stroke();
  }
  c.clip();
  const vias: Point[] = [];
  function wire(points: Point[], front: boolean, weight = 0.128) {
    const color = mask
      ? front
        ? '#42454a'
        : '#303336'
      : design
        ? front
          ? '#d9462b'
          : '#4684dc'
        : front
          ? '#367462'
          : '#175049';
    path(points, mask ? '#18191d' : design ? '#fcfdff' : '#082721', weight + 0.13);
    path(points, color, weight);
  }
  for (let side = 0; side < 2; side++) {
    const y0 = rows[side];
    const sign = side === 0 ? 1 : -1;
    const y = (n: number) => y0 + sign * n;
    for (let i = 0; i < pins.length; i++) {
      const x = pins[i];
      const d = i < 9 ? 1 : -1;
      const j = i < 9 ? i : 17 - i;
      const end = 28 - d * (0.75 + 0.5 * (8 - j));
      const offset = Math.abs(end - x);
      const bend = 1.42 + 0.325 * j;
      if (offset < 3.46) {
        wire(
          [
            [x, y(0)],
            [x, y(1.06)],
            [end, y(1.06 + offset)],
            [end, y(5.8)],
          ],
          true,
        );
      } else {
        const viaX = x + d * (bend - 1.08);
        const viaY = y(bend);
        wire(
          [
            [x, y(0)],
            [x, y(1.08)],
            [viaX, viaY],
            [end - d * 0.6, viaY],
            [end, y(bend + 0.6)],
            [end, y(5.65)],
          ],
          j % 3 !== 0,
        );
        vias.push([viaX, viaY]);
      }
    }
  }
  for (const sign of [-1, 1]) {
    for (let i = 0; i < 20; i++) {
      const start = 28 + sign * 6;
      const y = 8.25 + i * 0.5;
      const bend = 1.35 + Math.min(i, 19 - i) * 0.24;
      const delta = (i > 9 ? 1 : -1) * (i < 10 ? (9 - i) * 0.29 : (i - 10) * 0.29);
      const end = start + sign * (bend + Math.abs(delta));
      const tail = sign === -1 ? 8 + (i % 4) * 0.62 : 46.8 - (i % 3) * 0.74;
      wire(
        [
          [start, y],
          [start + sign * bend, y],
          [end, y + delta],
          [tail, y + delta],
        ],
        i % 5 !== 2,
        i % 5 === 0 ? 0.18 : 0.115,
      );
      if (i % 2 === 1) vias.push([end + sign * 0.52, y + delta]);
    }
  }
  for (let i = 0; i < 12; i++) {
    const y = 10.25 + 0.5 * i;
    const step = (i - 5.5) * 0.24;
    wire(
      [
        [4, y],
        [7.9, y],
        [7.9 + Math.abs(step), y + step],
        [12, y + step],
      ],
      i % 2 === 1,
    );
  }
  for (let i = 0; i < 7; i++) {
    const x = 45.5 + i * 0.55;
    const y = 10.45 + i * 0.67;
    wire(
      [
        [35, 8.1 + i * 0.42],
        [x - 2.35 - i * 0.25, 8.1 + i * 0.42],
        [x, y],
        [52 - (i % 3), y],
        [54.35, y + 2.35 + (i % 3)],
      ],
      i % 2 === 0,
    );
    vias.push([x + 0.5, y]);
  }
  for (const [x, y] of vias) {
    disk(x, y, 0.224, mask ? '#555453' : design ? '#5477a9' : '#79a68a');
    disk(x, y, 0.109, mask ? '#0c0c0c' : design ? 'white' : '#092926');
  }
  for (const { x, y, w, h } of [...packages, usb, crystal]) part(x, y, w, h);
  for (const y of switches) part(49.2, y, 4.45, 4.45);
  for (const { x, y, size, vertical } of passives)
    part(x, y, vertical ? size * 0.52 : size, vertical ? size : size * 0.52, 0.05);
  function land(x: number, y: number, w: number, h: number) {
    box(x, y, w, h, 0.064);
    if (!mask) {
      c.lineWidth = 0.094;
      c.strokeStyle = design ? '#fff' : '#102622';
      c.stroke();
    }
    c.fillStyle = pad;
    c.fill();
  }
  for (const { x, y, dx, dy, size } of leads)
    land(x + dx * 0.61, y + dy * 0.61, dx ? 1.12 : size + 0.04, dy ? 1.12 : size + 0.04);
  for (const d of [-1, 1]) {
    for (const { x, y, size, vertical } of passives) {
      const a = size * 0.42 * d;
      land(
        x + (vertical ? 0 : a),
        y + (vertical ? a : 0),
        size * (vertical ? 0.56 : 0.41),
        size * (vertical ? 0.41 : 0.56),
      );
    }
    for (const y of switches) for (const v of [-1, 1]) land(49.2 + 2.33 * d, y + 1.36 * v, 1.02, 0.91);
    for (const v of [-1, 1]) land(crystal.x + 1.8 * d, crystal.y + v, 1.34, 1);
    for (const x of [1.35, 5.45]) land(x, 13 + d * 4.38, 1.7, 1);
    for (const y of leds) land(53.16 + 0.65 * d, y, 0.68, 0.85);
  }
  for (let i = 0; i < 12; i++) land(6.56, 10.25 + 0.5 * i, 1.23, 0.28);
  for (const { x, y, ring, radius } of holes) {
    disk(x, y, ring + 0.15, mask ? '#14151a' : design ? '#fff' : '#082723');
    disk(x, y, ring, pad);
    c.globalCompositeOperation = 'destination-out';
    disk(x, y, radius, 'black');
    c.globalCompositeOperation = 'source-over';
  }
  if (mode === 'gerber') return canvas;
  const labels = [
    ['VB', 'VS', 'G', '3V3', 'EN', 'A0', 'A1', 'A2', 'A3', 'A4', 'D13', 'D12', 'D11', 'D10', 'D9', 'D8', 'G', 'VIN'],
    ['TX', 'RX', 'G', 'D0', 'D1', 'D2', 'D3', 'D4', 'D5', 'D6', 'D7', 'SCL', 'SDA', 'RST', 'SWD', 'CLK', 'G', '3V3'],
  ];
  rows.forEach((y, i) => pins.forEach((x, j) => text(labels[i][j], x, y + (i ? -1 : 1) * 1.69, 0.69)));
  for (const { x, y, w, h, ref } of packages) {
    const l = x - w / 2,
      t = y - h / 2;
    for (const i of [-1, 1])
      for (const j of [-1, 1]) {
        const a = x + (w / 2 + 0.24) * i,
          b = y + (h / 2 + 0.2) * j;
        path(
          [
            [a - i * 0.65, b],
            [a, b],
            [a, b - j * 0.52],
          ],
          silk,
          0.1,
        );
      }
    if (!mask) {
      box(x, y, w - 0.22, h - 0.22, 0.18);
      c.fillStyle = '#f5f8ffaf';
      c.fill();
      disk(l + 0.45, t + 0.45, 0.18, silk);
      text(ref, x, y, ref === 'U1' ? 1.15 : 0.97);
    } else {
      text(ref, l - 0.91, t - 0.58, 0.72);
      disk(l - 0.78, t + 0.1, 0.16, silk);
    }
  }
  text('USB', 2.82, 7.36, 0.84);
  text('BOOT', 49.2, 5.76, 0.75);
  text('RESET', 49.2, 20.27, 0.75);
  text('Y1', 43.52, 19.74, 0.7);
  text('REV 01', 2.78, 18.98, 0.75);
  text('KELVIN   /   K01', 7.28, 20.9, 0.79);
  path(
    [
      [1.1, 6.7],
      [1.1, 5.96],
      [3, 5.96],
      [4.74, 7.7],
      [6.4, 7.7],
    ],
    silk,
    0.108,
  );
  path(
    [
      [1.1, 19.86],
      [1.1, 20.92],
      [3.24, 20.92],
    ],
    silk,
    0.108,
  );
  for (let i = 0; i < leds.length; i++) text(['PWR', 'TX', 'RX', 'L'][i], 53.2, leds[i] - 0.79, 0.52);
  if (mask) {
    for (const { x, y, w, h, ref } of packages) {
      box(x, y, w - 0.12, h - 0.12, 0.24);
      c.fillStyle = '#232326';
      c.fill();
      if (ref === 'U1') continue;
      text(ref === 'U2' ? '24C64' : ref === 'U3' ? '3V3' : 'QSPI', x, y - 0.16, 0.68, '#a5a5a2');
      text('K01', x, y + 0.68, 0.54, '#858581');
    }
    c.save();
    c.translate(28, 12.89);
    c.scale(0.0159, 0.0159);
    c.translate(-279.59, -279.96);
    c.scale(0.55968, 0.55968);
    c.fillStyle = '#e3ded3';
    c.fill(logo, 'evenodd');
    c.restore();
    disk(23.15, 8.15, 0.42, '#171719');
    disk(23.17, 8.17, 0.35, '#303034');
    text('K–01     32     240', 28, 16.05, 0.61, '#aeadae');
    text('H2412C', 28, 17.04, 0.57, '#848488');
  }
  return canvas;
}
