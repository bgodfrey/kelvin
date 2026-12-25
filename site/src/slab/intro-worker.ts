import { Slab } from './engine';
import { introFrame, type Draw } from './intro-frame';

onmessage = async ({ data: name }: MessageEvent<string>) => {
  try {
    const surface = new OffscreenCanvas(1, 1);
    const slab = new Slab(surface, name);
    await slab.load(true);
    const draw = introFrame(slab);
    onmessage = ({ data }: MessageEvent<Draw>) => {
      if (!slab.ready) return postMessage(null);
      Object.assign(slab.rect, data.rect);
      const word = draw(data.now, data.viewport);
      const image = surface.transferToImageBitmap();
      postMessage({ image, word }, { transfer: [image] });
    };
    postMessage('ready');
  } catch {
    postMessage(null);
  }
};
