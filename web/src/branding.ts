import { safeLink } from './util';

/**
 * Server branding from `ui:` in config.yml (via /api/settings or settings.json):
 * title, tagline, logo, favicon, accent colour and a link for the logo. Everything is
 * validated here: text only ever goes into textContent, links must be http(s), images
 * are either http(s) URLs or plain file names served from `branding/`, and the accent
 * must be #rrggbb. Anything invalid falls back to the VibeMAP default.
 */
export interface Branding {
  title: string;
  /** null = the default tagline; "" = hidden. */
  tagline: string | null;
  logo: string | null;
  favicon: string | null;
  accent: string | null;
  link: string | null;
}

const IMAGE_FILE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}\.(png|jpe?g|webp|gif|svg|ico)$/i;
const HEX = /^#[0-9a-fA-F]{6}$/;
const DEFAULT_TITLE = 'VibeMAP';

function str(v: unknown, max: number): string | null {
  return typeof v === 'string' ? v.trim().slice(0, max) : null;
}

/** An image reference: an http(s) URL, or a file in the branding folder. */
export function brandImage(v: unknown): string | null {
  const s = str(v, 2048);
  if (!s) return null;
  if (/^https?:\/\//i.test(s)) return safeLink(s);
  return IMAGE_FILE.test(s) && !s.includes('..') ? `branding/${s}` : null;
}

export function readBranding(ui: Record<string, unknown> | undefined): Branding {
  const u = ui ?? {};
  const title = str(u.title, 48) || DEFAULT_TITLE;
  const accent = str(u.accent, 7);
  return {
    title,
    tagline: typeof u.tagline === 'string' ? u.tagline.trim().slice(0, 40) : null,
    logo: brandImage(u.logo),
    favicon: brandImage(u.favicon),
    accent: accent && HEX.test(accent) ? accent.toLowerCase() : null,
    link: safeLink(str(u.link, 2048) ?? undefined)
  };
}

function rgb(hex: string): [number, number, number] {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

/** Mix towards black (t > 0) or white (t < 0). */
function shade([r, g, b]: [number, number, number], t: number): string {
  const f = (c: number) => Math.round(t >= 0 ? c * (1 - t) : c + (255 - c) * -t);
  return `rgb(${f(r)}, ${f(g)}, ${f(b)})`;
}

/** Relative luminance (WCAG), 0..1. */
function luminance([r, g, b]: [number, number, number]): number {
  const lin = (c: number) => { c /= 255; return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4; };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

/** Mix two RGB triples into a solid opaque hex colour (zero alpha for Lite flat carbon). */
function mixHex(a: [number, number, number], b: [number, number, number], t: number): string {
  const ch = (i: number) => Math.round(a[i] * t + b[i] * (1 - t)).toString(16).padStart(2, '0');
  return `#${ch(0)}${ch(1)}${ch(2)}`;
}

/** CSS that swaps the accent tokens for both Default themes and the flat-carbon Lite theme. */
export function accentCss(hex: string): string {
  const c = rgb(hex);
  const a = (alpha: number) => `rgba(${c[0]}, ${c[1]}, ${c[2]}, ${alpha})`;
  // Text drawn on the accent (primary buttons, active tools): dark on light accents, white otherwise.
  const onAccent = luminance(c) > 0.35 ? '#06110a' : '#ffffff';
  // A very dark accent would vanish on the dark theme: lift it there.
  const lifted: [number, number, number] = luminance(c) < 0.12
    ? [Math.round(c[0] + (255 - c[0]) * 0.45), Math.round(c[1] + (255 - c[1]) * 0.45), Math.round(c[2] + (255 - c[2]) * 0.45)]
    : c;
  const darkAccent = luminance(c) < 0.12 ? `rgb(${lifted[0]}, ${lifted[1]}, ${lifted[2]})` : hex;
  const carbon: [number, number, number] = [18, 21, 19];
  const carbonBorder: [number, number, number] = [37, 40, 38];
  return `
:root, :root[data-theme='dark'] {
  --grass: ${darkAccent}; --grass-deep: ${shade(c, 0.35)};
  --glow: ${a(0.32)}; --active: ${a(0.15)};
  --border: ${a(0.16)}; --border-strong: ${a(0.3)}; --hover: ${a(0.08)};
  --on-accent: ${onAccent};
}
:root[data-theme='light'] {
  --grass: ${luminance(c) > 0.4 ? shade(c, 0.3) : hex}; --grass-deep: ${shade(c, 0.45)};
  --glow: ${a(0.28)}; --active: ${a(0.13)};
  --on-accent: ${onAccent};
}
:root[data-style='lite'], :root[data-style='lite'][data-theme='dark'], :root[data-style='lite'][data-theme='light'] {
  --grass: ${darkAccent}; --grass-deep: ${shade(c, 0.35)};
  --border: ${mixHex(lifted, carbonBorder, 0.10)};
  --border-strong: ${mixHex(lifted, carbonBorder, 0.34)};
  --active: ${mixHex(lifted, carbon, 0.15)};
  --hover: ${mixHex(lifted, carbon, 0.08)};
  --glow: transparent;
  --on-accent: ${onAccent};
}`;
}

/** Applies the branding to the page chrome. Safe to call again (reload). */
export function applyBranding(b: Branding): void {
  document.title = `${b.title} · live map`;
  const custom = b.title !== DEFAULT_TITLE;

  for (const el of document.querySelectorAll<HTMLElement>('.brand-name, .splash-name')) {
    // The default keeps its two-tone wordmark; a server name is plain text.
    if (custom) el.textContent = b.title;
  }
  const tag = document.querySelector<HTMLElement>('.brand-tag');
  if (tag && b.tagline !== null) {
    tag.textContent = b.tagline;
    tag.hidden = b.tagline === '';
  }
  if (b.logo) {
    for (const img of document.querySelectorAll<HTMLImageElement>('.brand-mark, .splash-mark')) {
      img.src = b.logo;
      img.classList.add('custom');
      img.alt = '';
    }
  }
  const icon = b.favicon ?? b.logo;
  if (icon) {
    for (const l of document.querySelectorAll<HTMLLinkElement>('link[rel="icon"], link[rel="apple-touch-icon"]')) {
      l.href = icon;
      l.removeAttribute('type');
    }
  }
  if (b.accent) {
    let style = document.getElementById('brand-accent') as HTMLStyleElement | null;
    if (!style) {
      style = document.createElement('style');
      style.id = 'brand-accent';
      document.head.appendChild(style);
    }
    style.textContent = accentCss(b.accent);
  }
  const brand = document.querySelector<HTMLElement>('.navbar .brand');
  if (brand && b.link && !brand.closest('a')) {
    const a = document.createElement('a');
    a.className = 'brand brand-link';
    a.href = b.link;
    a.target = '_blank';
    a.rel = 'noopener noreferrer';
    a.title = `${b.title} website`;
    a.setAttribute('aria-label', `${b.title} website (opens in a new tab)`);
    while (brand.firstChild) a.appendChild(brand.firstChild);
    brand.replaceWith(a);
  }
}
