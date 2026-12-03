import { iconSvg } from './icons';
import { el, safeLink, parseColor, storageGet, storageSet, mulberry32, hashString } from './util';
import type { RichText } from './types';

/** Safe rich text: spans only, never HTML. Links restricted to http(s). */
export function renderRichText(rt: RichText): DocumentFragment {
  const frag = document.createDocumentFragment();
  for (const span of rt) {
    if (span.newline) { frag.appendChild(document.createElement('br')); continue; }
    let node: HTMLElement;
    const link = safeLink(span.link);
    if (link) {
      const a = el('a', 'rt-link');
      a.href = link; a.target = '_blank'; a.rel = 'noopener noreferrer';
      node = a;
    } else {
      node = el('span');
    }
    node.textContent = span.text;
    if (span.bold) node.style.fontWeight = '700';
    if (span.italic) node.style.fontStyle = 'italic';
    const c = parseColor(span.color);
    if (c) node.style.color = `rgb(${c[0]},${c[1]},${c[2]})`;
    frag.appendChild(node);
  }
  return frag;
}

let toastRoot: HTMLElement | null = null;
export function initToasts(root: HTMLElement): void { toastRoot = root; }

export function toast(msg: string, icon = 'check'): void {
  if (!toastRoot) return;
  const t = el('div', 'toast');
  t.setAttribute('role', 'status');
  t.innerHTML = iconSvg(icon, 15);
  t.appendChild(el('span')).textContent = msg;
  toastRoot.appendChild(t);
  setTimeout(() => {
    t.classList.add('out');
    setTimeout(() => t.remove(), 280);
  }, 2600);
}

export type ThemeMode = 'system' | 'light' | 'dark';
export type ThemeStyle = 'default' | 'lite';

export interface ThemeOptions {
  /** Override initial style in memory without modifying localStorage (used by ?embed / ?style=). */
  overrideStyle?: ThemeStyle;
}

export class Theme {
  mode: ThemeMode;
  style: ThemeStyle;
  onChange: (() => void) | null = null;
  private mq = window.matchMedia('(prefers-color-scheme: dark)');

  constructor(opts?: ThemeOptions) {
    const saved = storageGet('vibemap.theme');
    this.mode = saved === 'light' || saved === 'dark' ? saved : 'system';
    const savedStyle = storageGet('vibemap.style');
    this.style = opts?.overrideStyle ?? (savedStyle === 'lite' ? 'lite' : 'default');
    this.mq.addEventListener('change', () => { if (this.mode === 'system') this.apply(); });
    this.apply();
  }

  get dark(): boolean {
    return this.style === 'lite' || document.documentElement.dataset.theme === 'dark';
  }

  cycle(): ThemeMode {
    this.set(this.mode === 'system' ? 'light' : this.mode === 'light' ? 'dark' : 'system');
    return this.mode;
  }

  set(mode: ThemeMode): void {
    this.mode = mode;
    storageSet('vibemap.theme', mode);
    this.apply();
  }

  setStyle(style: ThemeStyle): void {
    this.style = style;
    storageSet('vibemap.style', style);
    this.apply();
  }

  apply(): void {
    const dark = this.mode === 'dark' || (this.mode === 'system' && this.mq.matches);
    document.documentElement.dataset.theme = dark ? 'dark' : 'light';
    document.documentElement.dataset.style = this.style;
    const meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
    if (meta) {
      meta.content = this.style === 'lite' ? '#0a0c0b' : dark ? '#030604' : '#e7efe6';
    }
    this.onChange?.();
  }

  icon(): string {
    return this.mode === 'system' ? 'monitor' : this.mode === 'light' ? 'sun' : 'moon';
  }
}

const avatarCache = new Map<string, string>();

/** Deterministic 8×8 pixel-art avatar from a UUID. */
export function avatarDataUrl(uuid: string): string {
  let hit = avatarCache.get(uuid);
  if (hit) return hit;
  const rng = mulberry32(hashString(uuid));
  const cnv = document.createElement('canvas');
  cnv.width = 8; cnv.height = 8;
  const ctx = cnv.getContext('2d')!;
  const hue = Math.floor(rng() * 360);
  const skin = `hsl(${hue}, ${35 + rng() * 30}%, ${38 + rng() * 22}%)`;
  const dark = `hsl(${hue}, ${40 + rng() * 25}%, ${22 + rng() * 14}%)`;
  const light = `hsl(${(hue + 30) % 360}, 45%, ${62 + rng() * 16}%)`;
  ctx.fillStyle = skin;
  ctx.fillRect(0, 0, 8, 8);
  for (let y = 0; y < 8; y++) {
    for (let x = 0; x < 4; x++) {
      const r = rng();
      if (r < 0.22) ctx.fillStyle = dark;
      else if (r < 0.36) ctx.fillStyle = light;
      else continue;
      ctx.fillRect(x, y, 1, 1);
      ctx.fillRect(7 - x, y, 1, 1);
    }
  }
  // Eyes.
  ctx.fillStyle = '#ffffff';
  ctx.fillRect(1, 3, 2, 1); ctx.fillRect(5, 3, 2, 1);
  ctx.fillStyle = '#2b2b3a';
  ctx.fillRect(2, 3, 1, 1); ctx.fillRect(5, 3, 1, 1);
  hit = cnv.toDataURL();
  avatarCache.set(uuid, hit);
  return hit;
}

/** Animate a panel/widget out, then remove it. */
export function closeAnimated(node: HTMLElement, cls = 'closing', ms = 220): void {
  node.classList.add(cls);
  setTimeout(() => node.remove(), ms);
}