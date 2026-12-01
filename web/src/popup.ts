import type { Marker, Pos } from './types';
import type { Camera } from './camera';
import { el, clamp } from './util';
import { iconSvg, hasIcon } from './icons';
import { renderRichText, closeAnimated } from './ui';

/** Click popup anchored to a world position; safe rich text only. */
export class Popup {
  private host: HTMLElement;
  private node: HTMLElement | null = null;
  private anchor: Pos | null = null;
  onClose: (() => void) | null = null;

  constructor(host: HTMLElement) { this.host = host; }

  get open(): boolean { return this.node !== null; }

  show(marker: Marker, anchor: Pos): void {
    this.hide(true);
    this.anchor = anchor;
    const node = el('div', 'popup glass');
    node.setAttribute('role', 'dialog');
    node.setAttribute('aria-label', marker.label ?? 'Marker details');
    const inner = el('div', 'popup-inner');
    const close = el('button', 'btn popup-close');
    close.innerHTML = iconSvg('x', 13);
    close.setAttribute('aria-label', 'Close popup');
    close.addEventListener('click', () => this.hide());
    inner.appendChild(close);
    if (marker.label) {
      const title = el('div', 'popup-title');
      const ic = marker.type === 'point' && marker.icon && hasIcon(marker.icon) ? marker.icon : 'pin';
      title.innerHTML = iconSvg(ic, 15);
      title.appendChild(el('span')).textContent = marker.label;
      inner.appendChild(title);
    }
    const content = el('div', 'popup-content');
    if (marker.popup && marker.popup.length) {
      content.appendChild(renderRichText(marker.popup));
    } else if (marker.tooltip) {
      content.textContent = marker.tooltip;
    } else {
      content.textContent = marker.label ?? 'Marker';
    }
    inner.appendChild(content);
    node.appendChild(inner);
    node.appendChild(el('div', 'popup-arrow'));
    node.style.visibility = 'hidden'; // until frame() has placed it
    this.host.appendChild(node);
    this.node = node;
    close.focus({ preventScroll: true });
  }

  hide(immediate = false): void {
    if (!this.node) return;
    const n = this.node;
    this.node = null;
    this.anchor = null;
    if (immediate) n.remove();
    else closeAnimated(n, 'closing', 170);
    this.onClose?.();
  }

  frame(cam: Camera): void {
    if (!this.node || !this.anchor) return;
    const pr = cam.project(this.anchor.x, this.anchor.z);
    const sx = pr.depth < 0 ? cam.width / 2 : pr.x;
    const sy = pr.depth < 0 ? cam.height / 2 : pr.y;
    const w = this.node.offsetWidth || 264;
    const h = this.node.offsetHeight || 100;
    const x = clamp(sx - w / 2, 10, cam.width - w - 10);
    let y = sy - h - 18;
    if (y < 66) y = sy + 22;
    y = clamp(y, 66, cam.height - h - 10);
    // left/top, not transform: the pop-in/close animations own `transform` (fill both),
    // which would otherwise override the position and pin the popup to the corner.
    this.node.style.left = `${x.toFixed(1)}px`;
    this.node.style.top = `${y.toFixed(1)}px`;
    this.node.style.visibility = '';
    const arrow = this.node.querySelector('.popup-arrow') as HTMLElement | null;
    if (arrow) arrow.style.left = `${clamp(sx - x, 18, w - 18)}px`;
  }
}

/** Hover tooltip following the cursor. */
export class Tooltip {
  private node: HTMLElement | null = null;
  private text = '';

  show(text: string, x: number, y: number): void {
    if (!this.node) {
      this.node = el('div', 'tooltip');
      this.node.setAttribute('role', 'tooltip');
      document.body.appendChild(this.node);
    }
    if (text !== this.text) {
      this.text = text;
      this.node.textContent = text;
    }
    const pad = 14;
    const w = this.node.offsetWidth || 100;
    const px = clamp(x + pad, 8, window.innerWidth - w - 8);
    const py = clamp(y + pad + 6, 8, window.innerHeight - 34);
    this.node.style.left = `${px}px`;
    this.node.style.top = `${py}px`;
  }

  hide(): void {
    this.node?.remove();
    this.node = null;
    this.text = '';
  }
}