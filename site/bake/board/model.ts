export const width = 56,
  height = 26;
export const rows = [1.65, height - 1.65];
export const pins = Array.from({ length: 18 }, (_, i) => 28 + (i - 8.5) * 2.54);
export const holes = [
  ...[2.65, 53.35].flatMap((x) => [2.65, 23.35].map((y) => ({ x, y, radius: 1.24, ring: 1.92 }))),
  ...rows.flatMap((y) => pins.map((x) => ({ x, y, radius: 0.49, ring: 0.89 }))),
];

export const packages = [
  { ref: 'U1', x: 28, y: 13, w: 12, h: 12, n: 20, pitch: 0.5 },
  { ref: 'U2', x: 12.6, y: 9.1, w: 3.9, h: 4.9, n: 4, pitch: 1.27 },
  { ref: 'U3', x: 12.6, y: 17.2, w: 3.9, h: 4.9, n: 4, pitch: 1.27 },
  { ref: 'U4', x: 42.6, y: 9.2, w: 3.9, h: 4.9, n: 4, pitch: 1.27 },
];

export const leads = packages.flatMap(({ x, y, w, h, n, pitch }) =>
  Array.from({ length: n }, (_, i) => {
    const d = (i - (n - 1) / 2) * pitch;
    const size = pitch * 0.47;
    return [
      { x: x - w / 2, y: y + d, dx: -1, dy: 0, size },
      { x: x + w / 2, y: y + d, dx: 1, dy: 0, size },
      ...(n === 20
        ? [
            { x: x + d, y: y - h / 2, dx: 0, dy: -1, size },
            { x: x + d, y: y + h / 2, dx: 0, dy: 1, size },
          ]
        : []),
    ];
  }).flat(),
);
export const switches = [8.85, 17.15];
export const crystal = { x: 40.4, y: 16.85, w: 4.8, h: 3.15 };
export const usb = { x: 2.82, y: 13, w: 7.7, h: 9.1 };
export const leds = [6.35, 8.25, 10.15, 12.05];
export const passives: { x: number; y: number; size: number; vertical: boolean; ceramic: boolean }[] = [];
function bank(x: number, y: number, n: number, step: number, vertical: boolean, size = 1.5, ceramic = true) {
  for (let i = 0; i < n; i++)
    passives.push({ x: x + (vertical ? i * step : 0), y: y + (vertical ? 0 : i * step), size, vertical, ceramic });
}
bank(8.12, 7.6, 4, 1.18, false, 1.32);
bank(8.12, 15.8, 4, 1.18, false, 1.32, false);
bank(12.4, 13.16, 6, 1.13, true, 1.5, false);
bank(17.35, 6.7, 5, 1.18, false, 1.58, false);
bank(17.55, 15.25, 3, 1.86, false, 2.42);
bank(19.7, 8.15, 3, 1.1, false, 1.34);
bank(19.72, 15.7, 3, 1.14, false, 1.34);
bank(22.4, 5.1, 4, 1.1, true, 1.2);
bank(30.1, 5.1, 4, 1.1, true, 1.2, false);
bank(22.4, 20.95, 4, 1.1, true, 1.2, false);
bank(30.1, 20.95, 4, 1.1, true, 1.2);
bank(36.08, 8.2, 3, 1.1, false, 1.12);
bank(36.4, 15.7, 3, 1.1, false, 1.35);
bank(38.03, 7.17, 2, 2.15, false, 2.01);
bank(38.28, 11.23, 2, 1.18, false, 1.5, false);
bank(39, 19.78, 3, 1.4, true, 1.46);
bank(44.48, 15.1, 4, 1.22, false, 1.62);
bank(52.95, 14.62, 5, 1.24, false, 1.34, false);
