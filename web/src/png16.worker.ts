/// <reference lib="webworker" />
// 16-bit greyscale PNG decoder. Canvas is 8-bit, so height tiles are decoded
// here: parse IHDR/IDAT, inflate with DecompressionStream('deflate'), unfilter
// (bpp = 2) and emit big-endian Uint16 samples. 8-bit inputs are scaled ×257.

interface Job { id: number; buffer: ArrayBuffer }
interface Result { id: number; width: number; height: number; data: ArrayBuffer | null; error?: string }

const SIG = [137, 80, 78, 71, 13, 10, 26, 10];

function paeth(a: number, b: number, c: number): number {
  const p = a + b - c;
  const pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
  return pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
}

async function inflate(bytes: Uint8Array): Promise<Uint8Array> {
  const ds = new DecompressionStream('deflate');
  const stream = new Blob([bytes.buffer as ArrayBuffer]).stream().pipeThrough(ds);
  const buf = await new Response(stream).arrayBuffer();
  return new Uint8Array(buf);
}

async function decode(buffer: ArrayBuffer): Promise<{ width: number; height: number; data: Uint16Array }> {
  const b = new Uint8Array(buffer);
  if (b.length < 33) throw new Error('truncated');
  for (let i = 0; i < 8; i++) if (b[i] !== SIG[i]) throw new Error('not png');
  const dv = new DataView(buffer);
  let pos = 8;
  let width = 0, height = 0, bitDepth = 0, colorType = 0, interlace = 0;
  const idat: Uint8Array[] = [];
  let idatLen = 0;
  while (pos + 8 <= b.length) {
    const len = dv.getUint32(pos);
    const type = String.fromCharCode(b[pos + 4], b[pos + 5], b[pos + 6], b[pos + 7]);
    const body = pos + 8;
    if (type === 'IHDR') {
      width = dv.getUint32(body);
      height = dv.getUint32(body + 4);
      bitDepth = b[body + 8];
      colorType = b[body + 9];
      interlace = b[body + 12];
    } else if (type === 'IDAT') {
      idat.push(b.subarray(body, body + len));
      idatLen += len;
    } else if (type === 'IEND') break;
    pos = body + len + 4;
  }
  if (!width || !height) throw new Error('no IHDR');
  if (colorType !== 0) throw new Error('not greyscale');
  if (interlace !== 0) throw new Error('interlaced');
  if (bitDepth !== 16 && bitDepth !== 8) throw new Error('bit depth');
  const joined = new Uint8Array(idatLen);
  let o = 0;
  for (const chunk of idat) { joined.set(chunk, o); o += chunk.length; }
  const raw = await inflate(joined);
  const bpp = bitDepth === 16 ? 2 : 1;
  const stride = width * bpp;
  if (raw.length < (stride + 1) * height) throw new Error('short inflate');
  // Unfilter in place into a tight pixel buffer.
  const px = new Uint8Array(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    const row = y * stride;
    const src = y * (stride + 1) + 1;
    for (let x = 0; x < stride; x++) {
      const a = x >= bpp ? px[row + x - bpp] : 0;
      const up = y > 0 ? px[row - stride + x] : 0;
      const c = x >= bpp && y > 0 ? px[row - stride + x - bpp] : 0;
      let v = raw[src + x];
      switch (filter) {
        case 0: break;
        case 1: v = (v + a) & 255; break;
        case 2: v = (v + up) & 255; break;
        case 3: v = (v + ((a + up) >> 1)) & 255; break;
        case 4: v = (v + paeth(a, up, c)) & 255; break;
        default: throw new Error('filter');
      }
      px[row + x] = v;
    }
  }
  const out = new Uint16Array(width * height);
  if (bitDepth === 16) {
    for (let i = 0; i < out.length; i++) out[i] = (px[i * 2] << 8) | px[i * 2 + 1];
  } else {
    for (let i = 0; i < out.length; i++) out[i] = px[i] * 257;
  }
  return { width, height, data: out };
}

self.onmessage = async (ev: MessageEvent<Job>) => {
  const { id, buffer } = ev.data;
  const post = (r: Result, transfer: Transferable[] = []) =>
    (self as unknown as Worker).postMessage(r, transfer);
  try {
    const { width, height, data } = await decode(buffer);
    const buf = data.buffer as ArrayBuffer;
    post({ id, width, height, data: buf }, [buf]);
  } catch (e) {
    post({ id, width: 0, height: 0, data: null, error: String(e) });
  }
};