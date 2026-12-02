import type { Marker, Pos } from './types';
import type { Camera } from './camera';
import { el, clamp, formatInt } from './util';
import { iconSvg, hasIcon } from './icons';
import { renderRichText, closeAnimated, toast } from './ui';

/** Gap kept clear below the floating navbar (12px offset + 52px bar + 2px). */
const TOP_CLEAR = 66;
const EDGE = 10;

/** Click popup anchored to a world position; safe rich text only. */
export class Popup {
  private host: HTMLElement;
  private node: HTMLElement | null = null;
  private arrow: HTMLElement | null = null;
  private anchor: Pos | null = null;
  private ro: ResizeObserver | null = null;
  // Cached geometry so frame() never forces layout at 60fps.
  private w = 0;
  private h = 0;
  private leftClear = EDGE;
  private lastX = NaN;
  private lastY = NaN;
  private lastArrow = NaN;
  private below = false;
  onClose: (() => void) | null = null;

  constructor(host: HTMLElement) { this.host = host; }

  get open(): boolean { return this.node !== null; }

  show(marker: Marker, anchor: Pos): void {
    this.hide(true);
    this.anchor = anchor;
    const node = el('div', 'popup glass glass-dense');
    node.setAttribute('role', 'dialog');
    node.setAttribute('aria-label', marker.label ?? 'Marker details');
    const inner = el('div', 'popup-inner');

    const close = el('button', 'popup-close', { type: 'button', 'aria-label': 'Close popup' });
    close.innerHTML = iconSvg('x', 13);
    close.addEventListener('click', () => this.hide());

    const head = el('div', 'popup-head');
    const ic = marker.type === 'point' && marker.icon && hasIcon(marker.icon) ? marker.icon
      : marker.type === 'point' ? 'pin' : marker.type === 'polyline' ? 'line' : marker.type === 'circle' ? 'circle'
      : marker.type === 'rect' ? 'rect' : 'polygon';
    const badge = el('span', 'popup-icon');
    badge.innerHTML = iconSvg(ic, 15);
    head.appendChild(badge);
    const title = el('div', 'popup-title');
    // Unlabelled markers (survey stakes, plugin dots) use their tooltip as the title.
    title.textContent = marker.label || marker.tooltip || 'Marker';
    head.appendChild(title);
    head.appendChild(close);
    inner.appendChild(head);

    const hasBody = !!(marker.popup && marker.popup.length) || !!(marker.label && marker.tooltip && marker.tooltip !== marker.label);
    if (hasBody) {
      const content = el('div', 'popup-content');
      if (marker.popup && marker.popup.length) content.appendChild(renderRichText(marker.popup));
      else content.textContent = marker.tooltip ?? '';
      inner.appendChild(content);
    }

    const foot = el('div', 'popup-foot');
    const coords = el('span', 'popup-coords');
    const cx = formatInt(anchor.x), cz = formatInt(anchor.z);
    coords.innerHTML = '<i>X</i>';
    coords.appendChild(document.createTextNode(cx));
    coords.appendChild(el('i')).textContent = 'Z';
    coords.appendChild(document.createTextNode(cz));
    foot.appendChild(coords);
    const copy = el('button', 'popup-copy', { type: 'button', 'aria-label': 'Copy coordinates', title: 'Copy coordinates' });
    copy.innerHTML = iconSvg('copy', 13);
    copy.addEventListener('click', () => {
      const text = `${Math.round(anchor.x)}, ${Math.round(anchor.z)}`;
      const ok = () => toast('Coordinates copied', 'copy');
      const fail = () => toast(`Coordinates: ${text}`, 'info');
      try { navigator.clipboard.writeText(text).then(ok, fail); } catch { fail(); }
    });
    foot.appendChild(copy);
    inner.appendChild(foot);

    node.appendChild(inner);
    const arrow = el('div', 'popup-arrow');
    node.appendChild(arrow);
    node.style.visibility = 'hidden'; // until frame() has placed it
    this.host.appendChild(node);
    this.node = node;
    this.arrow = arrow;
    this.lastX = this.lastY = this.lastArrow = NaN;
    this.below = false;
    // One measurement now; later size changes (rich text images, fonts) arrive via the observer.
    this.w = node.offsetWidth || 280;
    this.h = node.offsetHeight || 110;
    const inset = parseFloat(getComputedStyle(this.host).getPropertyValue('--left-inset'));
    this.leftClear = Number.isFinite(inset) && inset > EDGE ? inset : EDGE;
    if (typeof ResizeObserver !== 'undefined') {
      this.ro = new ResizeObserver(entries => {
        const b = entries[0]?.borderBoxSize?.[0];
        if (b) { this.w = b.inlineSize; this.h = b.blockSize; }
        else if (this.node) { this.w = this.node.offsetWidth; this.h = this.node.offsetHeight; }
        this.lastX = NaN; // force a re-place next frame
      });
      this.ro.observe(node);
    }
    close.focus({ preventScroll: true });
  }

  hide(immediate = false): void {
    if (!this.node) return;
    const n = this.node;
    this.node = null;
    this.arrow = null;
    this.anchor = null;
    this.ro?.disconnect();
    this.ro = null;
    if (immediate) n.remove();
    else closeAnimated(n, 'closing', 170);
    this.onClose?.();
  }

  frame(cam: Camera): void {
    const node = this.node;
    if (!node || !this.anchor) return;
    const pr = cam.project(this.anchor.x, this.anchor.z);
    const sx = pr.depth < 0 ? cam.width / 2 : pr.x;
    const sy = pr.depth < 0 ? cam.height / 2 : pr.y;
    const w = this.w, h = this.h;
    const minX = Math.min(this.leftClear, Math.max(EDGE, cam.width - w - EDGE));
    const x = Math.round(clamp(sx - w / 2, minX, cam.width - w - EDGE));
    let y = sy - h - 16;
    const below = y < TOP_CLEAR;
    if (below) y = sy + 18;
    y = Math.round(clamp(y, TOP_CLEAR, cam.height - h - EDGE));
    const ax = Math.round(clamp(sx - x, 18, w - 18));
    if (x === this.lastX && y === this.lastY && ax === this.lastArrow && below === this.below) return;
    // left/top, not transform: the pop-in/close animations own `transform` (fill both),
    // which would otherwise override the position and pin the popup to the corner.
    node.style.left = `${x}px`;
    node.style.top = `${y}px`;
    if (below !== this.below) { node.classList.toggle('below', below); this.below = below; }
    if (ax !== this.lastArrow && this.arrow) this.arrow.style.left = `${ax}px`;
    if (Number.isNaN(this.lastX)) node.style.visibility = '';
    this.lastX = x; this.lastY = y; this.lastArrow = ax;
  }
}

/** Hover tooltip following the cursor. */
export class Tooltip {
  private node: HTMLElement | null = null;
  private text = '';
  private w = 0;
  private h = 0;

  show(text: string, x: number, y: number): void {
    if (!this.node) {
      this.node = el('div', 'tooltip');
      this.node.setAttribute('role', 'tooltip');
      document.body.appendChild(this.node);
    }
    if (text !== this.text) {
      this.text = text;
      this.node.textContent = text;
      // Measure only when the text changes, not on every mouse move.
      this.w = this.node.offsetWidth || 100;
      this.h = this.node.offsetHeight || 28;
    }
    const pad = 14;
    const vw = window.innerWidth, vh = window.innerHeight;
    const px = clamp(x + pad, 8, vw - this.w - 8);
    // Below-right of the cursor; flip above it near the bottom edge.
    let py = y + pad + 6;
    if (py + this.h > vh - 8) py = y - this.h - 10;
    py = clamp(py, 8, vh - this.h - 8);
    this.node.style.left = `${Math.round(px)}px`;
    this.node.style.top = `${Math.round(py)}px`;
  }

  hide(): void {
    this.node?.remove();
    this.node = null;
    this.text = '';
  }
}
