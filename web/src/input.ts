import type { Camera } from './camera';
import { clamp } from './util';

export type WheelMode = 'normal' | 'ctrl' | 'off';

export interface InputCallbacks {
  click(sx: number, sy: number): void;
  hover(sx: number, sy: number): void;
  hoverEnd(): void;
  home(): void;
  escape(): void;
  interact(): void;
  contextMenu?(sx: number, sy: number, e: MouseEvent): void;
  wheelBlocked?(): void;
}

/** Lets the editor take over single-pointer gestures while a tool is active. */
export interface GestureInterceptor {
  active(): boolean;
  /** Return true to consume the press (start an editor gesture instead of panning). */
  down(sx: number, sy: number, e: PointerEvent): boolean;
  move(sx: number, sy: number, e: PointerEvent): void;
  up(sx: number, sy: number, e: PointerEvent): void;
  /** Return true to consume the double-click (e.g. finish a polygon). */
  dbl(sx: number, sy: number): boolean;
  /** True when the current tool acts on a click (place a point or corner): presses then pan
   *  the map as usual, and a press released without moving is passed to `tap`. */
  wantsTap?(): boolean;
  /** A click (no drag) while `wantsTap()` was true. Return true if it was consumed. */
  tap?(sx: number, sy: number, e: PointerEvent): boolean;
  cancel(): void;
}

interface PointerRec { x: number; y: number; t: number }

/** Pointer / wheel / keyboard input → camera. Native-feeling pan, pinch and zoom. */
export class Input {
  private pointers = new Map<number, PointerRec>();
  private dragging = false;
  private moved = 0;
  private downAt = 0;
  private lastX = 0; private lastY = 0; private lastT = 0;
  private velX = 0; private velY = 0;
  private wVelX = 0; private wVelY = 0; // 3D drag velocity (blocks/s)
  private pinchDist = 0;
  private pinchMidX = 0; private pinchMidY = 0;
  private pinchAngle = 0;
  private rotating = false;
  private rotMoved = 0;
  private rotVel = 0;
  private suppressCtx = false;
  private el: HTMLElement;
  private cam: Camera;
  private cb: InputCallbacks;
  private gesture: GestureInterceptor | null = null;
  private intercepting = false;
  /** The current press may be an editor click (see GestureInterceptor.wantsTap). */
  private tapCandidate = false;
  private spaceHeld = false;
  wheelMode: WheelMode = 'normal';

  constructor(el: HTMLElement, cam: Camera, cb: InputCallbacks) {
    this.el = el; this.cam = cam; this.cb = cb;
    el.style.touchAction = 'none';
    el.addEventListener('pointerdown', this.onDown);
    el.addEventListener('pointermove', this.onMove);
    el.addEventListener('pointerup', this.onUp);
    el.addEventListener('pointercancel', this.onUp);
    el.addEventListener('pointerleave', this.onLeave);
    el.addEventListener('wheel', this.onWheel, { passive: false });
    el.addEventListener('dblclick', this.onDbl);
    el.addEventListener('contextmenu', this.onCtx);
    window.addEventListener('keydown', this.onKey);
    window.addEventListener('keyup', this.onKeyUp);
  }

  setGesture(g: GestureInterceptor | null): void { this.gesture = g; }

  dispose(): void {
    const el = this.el;
    el.removeEventListener('pointerdown', this.onDown);
    el.removeEventListener('pointermove', this.onMove);
    el.removeEventListener('pointerup', this.onUp);
    el.removeEventListener('pointercancel', this.onUp);
    el.removeEventListener('pointerleave', this.onLeave);
    el.removeEventListener('wheel', this.onWheel);
    el.removeEventListener('dblclick', this.onDbl);
    el.removeEventListener('contextmenu', this.onCtx);
    window.removeEventListener('keydown', this.onKey);
    window.removeEventListener('keyup', this.onKeyUp);
  }

  private local(e: PointerEvent | MouseEvent): { x: number; y: number } {
    const r = this.el.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  }

  /** Presses on controls inside the map (widget buttons, player "follow" buttons, inputs)
   *  belong to them. Capturing the pointer for those retargeted the click to the map, so
   *  widget close/collapse never fired. */
  private onUi(e: Event): boolean {
    const t = e.target as Element | null;
    return !!t && t !== this.el && typeof t.closest === 'function' &&
      !!t.closest('button, [role="button"], a, input, select, textarea, label, .widget');
  }

  private onDown = (e: PointerEvent): void => {
    if (this.onUi(e)) return;
    // Pressing the map takes keyboard focus back from any panel field, so map and
    // editor shortcuts work again.
    const focused = document.activeElement as HTMLElement | null;
    if (focused && focused !== document.body && focused.matches('input, textarea, select, [contenteditable="true"]')) focused.blur();
    this.suppressCtx = false;
    if (e.button === 2) {
      // Right-drag orbits/tilts in 3D; a plain right-click still opens the menu.
      if (this.cam.mode3d) {
        const p = this.local(e);
        this.el.setPointerCapture(e.pointerId);
        this.pointers.set(e.pointerId, { x: p.x, y: p.y, t: performance.now() });
        this.rotating = true;
        this.rotMoved = 0;
        this.rotVel = 0;
        this.lastX = p.x; this.lastY = p.y; this.lastT = performance.now();
        this.cam.catchOrbit();
        this.cb.interact();
      }
      return;
    }
    const p = this.local(e);
    this.cb.interact();
    this.cam.catchOrbit();
    const wantPan = e.button === 1 || this.spaceHeld;
    this.tapCandidate = false;
    if (this.gesture && this.gesture.active() && !wantPan && e.button === 0 && this.pointers.size === 0) {
      if (this.gesture.wantsTap?.()) {
        // Click tools: pan on drag, place on click (handled in onUp).
        this.tapCandidate = true;
      } else if (this.gesture.down(p.x, p.y, e)) {
        this.el.setPointerCapture(e.pointerId);
        this.pointers.set(e.pointerId, { x: p.x, y: p.y, t: performance.now() });
        this.intercepting = true;
        this.dragging = false;
        this.cam.stopMotion();
        return;
      }
    }
    if (e.pointerType === 'mouse' && e.button !== 0 && e.button !== 1) return;
    this.el.setPointerCapture(e.pointerId);
    this.pointers.set(e.pointerId, { x: p.x, y: p.y, t: performance.now() });
    if (this.pointers.size === 1) {
      this.dragging = true;
      this.moved = 0;
      this.downAt = performance.now();
      this.lastX = p.x; this.lastY = p.y; this.lastT = performance.now();
      this.velX = 0; this.velY = 0;
      this.wVelX = 0; this.wVelY = 0;
      this.cam.stopMotion();
      this.cam.beginDrag(p.x, p.y);
      this.el.classList.add('grabbing');
    } else if (this.pointers.size === 2) {
      if (this.intercepting) { this.gesture?.cancel(); this.intercepting = false; }
      const [a, b] = [...this.pointers.values()];
      this.pinchDist = Math.hypot(a.x - b.x, a.y - b.y);
      this.pinchAngle = Math.atan2(b.y - a.y, b.x - a.x);
      this.pinchMidX = (a.x + b.x) / 2; this.pinchMidY = (a.y + b.y) / 2;
      this.dragging = false;
    }
  };

  private onMove = (e: PointerEvent): void => {
    const p = this.local(e);
    const rec = this.pointers.get(e.pointerId);
    if (!rec) {
      if (e.pointerType === 'mouse') {
        this.cb.hover(p.x, p.y);
        // Hover also feeds the editor/ruler: rubber-band preview, handle highlight.
        if (this.gesture?.active() && !this.onUi(e)) this.gesture.move(p.x, p.y, e);
      }
      return;
    }
    rec.x = p.x; rec.y = p.y;
    if (this.rotating) {
      const now = performance.now();
      const dx = p.x - this.lastX, dy = p.y - this.lastY;
      const dt = Math.max(1, now - this.lastT) / 1000;
      this.cam.rotateBy(dx * 0.0045, dy * 0.0035);
      this.rotMoved += Math.abs(dx) + Math.abs(dy);
      this.rotVel = this.rotVel * 0.7 + (dx * 0.0045 / dt) * 0.3;
      this.lastX = p.x; this.lastY = p.y; this.lastT = now;
      if (this.rotMoved > 6) this.suppressCtx = true;
      return;
    }
    if (this.intercepting) { this.gesture?.move(p.x, p.y, e); return; }
    if (this.pointers.size === 2) {
      const [a, b] = [...this.pointers.values()];
      const dist = Math.hypot(a.x - b.x, a.y - b.y);
      const midX = (a.x + b.x) / 2, midY = (a.y + b.y) / 2;
      const angle = Math.atan2(b.y - a.y, b.x - a.x);
      if (this.pinchDist > 0 && dist > 0) {
        if (this.cam.mode3d) {
          // Two fingers: pinch zooms, twist rotates, vertical drag tilts.
          let dA = angle - this.pinchAngle;
          if (dA > Math.PI) dA -= Math.PI * 2;
          if (dA < -Math.PI) dA += Math.PI * 2;
          this.cam.rotateBy(-dA, (midY - this.pinchMidY) * 0.0022);
          this.cam.zoomImmediate(Math.log2(dist / this.pinchDist), midX, midY);
        } else {
          this.cam.panBy(midX - this.pinchMidX, midY - this.pinchMidY);
          this.cam.zoomImmediate(Math.log2(dist / this.pinchDist), midX, midY);
        }
      }
      this.pinchDist = dist;
      this.pinchAngle = angle;
      this.pinchMidX = midX; this.pinchMidY = midY;
      this.moved = 100;
      return;
    }
    if (!this.dragging) return;
    const now = performance.now();
    const dx = p.x - this.lastX, dy = p.y - this.lastY;
    const dt = Math.max(1, now - this.lastT) / 1000;
    if (this.cam.mode3d) {
      // Keep the grabbed ground point under the cursor; velocity is world-space.
      const shift = this.cam.dragTo(p.x, p.y);
      if (shift) {
        this.wVelX = this.wVelX * 0.72 + (shift.dx / dt) * 0.28;
        this.wVelY = this.wVelY * 0.72 + (shift.dz / dt) * 0.28;
      }
    } else {
      this.cam.panBy(dx, dy);
      const instX = dx / dt, instY = dy / dt;
      this.velX = this.velX * 0.72 + instX * 0.28;
      this.velY = this.velY * 0.72 + instY * 0.28;
    }
    this.moved += Math.abs(dx) + Math.abs(dy);
    this.lastX = p.x; this.lastY = p.y; this.lastT = now;
  };

  private onUp = (e: PointerEvent): void => {
    const rec = this.pointers.get(e.pointerId);
    if (!rec) return;
    this.pointers.delete(e.pointerId);
    try { this.el.releasePointerCapture(e.pointerId); } catch { /* already released */ }
    if (this.rotating) {
      this.rotating = false;
      if (this.rotMoved > 6) {
        this.suppressCtx = true;
        const stale = performance.now() - this.lastT > 90;
        if (!stale) this.cam.flingRotate(this.rotVel);
      }
      if (this.pointers.size === 0) this.el.classList.remove('grabbing');
      return;
    }
    if (this.intercepting) {
      this.intercepting = false;
      const p = this.local(e);
      this.gesture?.up(p.x, p.y, e);
      if (this.pointers.size === 0) this.el.classList.remove('grabbing');
      return;
    }
    if (this.pointers.size === 1) {
      const [rest] = [...this.pointers.values()];
      this.dragging = true;
      this.lastX = rest.x; this.lastY = rest.y; this.lastT = performance.now();
      this.velX = 0; this.velY = 0;
      this.wVelX = 0; this.wVelY = 0;
      this.cam.beginDrag(rest.x, rest.y);
      this.pinchDist = 0;
      return;
    }
    if (this.pointers.size > 0) return;
    this.el.classList.remove('grabbing');
    const wasDrag = this.dragging;
    this.dragging = false;
    this.pinchDist = 0;
    if (!wasDrag) return;
    const p = this.local(e);
    const dt = performance.now() - this.downAt;
    if (this.moved < 6 && dt < 500) {
      const tapped = this.tapCandidate && this.gesture?.active() && this.gesture.tap?.(p.x, p.y, e);
      if (!tapped) this.cb.click(p.x, p.y);
    } else {
      const stale = performance.now() - this.lastT > 90;
      if (!stale) {
        if (this.cam.mode3d) this.cam.flingWorld(this.wVelX, this.wVelY);
        else this.cam.fling(this.velX, this.velY);
      }
    }
    this.cam.endDrag();
  };

  private onLeave = (): void => { this.cb.hoverEnd(); };

  private onWheel = (e: WheelEvent): void => {
    if (this.wheelMode === 'off') return;
    if (this.wheelMode === 'ctrl' && !e.ctrlKey && !e.metaKey) {
      this.cb.wheelBlocked?.();
      return;
    }
    e.preventDefault();
    this.cb.interact();
    const p = this.local(e);
    let dy = e.deltaY;
    if (e.deltaMode === 1) dy *= 16;
    else if (e.deltaMode === 2) dy *= this.cam.height;
    const factor = e.ctrlKey ? 0.011 : 0.0032;
    const dz = clamp(-dy * factor, -1.4, 1.4);
    this.cam.zoomBy(dz, p.x, p.y);
  };

  private onDbl = (e: MouseEvent): void => {
    if (this.onUi(e)) return;
    e.preventDefault();
    const p = this.local(e);
    if (this.gesture && this.gesture.active() && this.gesture.dbl(p.x, p.y)) return;
    this.cam.zoomBy(e.shiftKey ? -1 : 1, p.x, p.y);
  };

  private onCtx = (e: MouseEvent): void => {
    e.preventDefault();
    if (this.suppressCtx) { this.suppressCtx = false; return; }
    const p = this.local(e);
    this.cb.contextMenu?.(p.x, p.y, e);
  };

  private onKeyUp = (e: KeyboardEvent): void => {
    if (e.key === ' ') this.spaceHeld = false;
  };

  private onKey = (e: KeyboardEvent): void => {
    const t = e.target as HTMLElement | null;
    if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT' || t.isContentEditable)) return;
    if (e.key === ' ') { this.spaceHeld = true; e.preventDefault(); return; }
    const pan = 620;
    switch (e.key) {
      case 'ArrowLeft': case 'a': case 'A': this.cam.panImpulse(pan, 0); break;
      case 'ArrowRight': case 'd': case 'D': this.cam.panImpulse(-pan, 0); break;
      case 'ArrowUp': case 'w': case 'W': this.cam.panImpulse(0, pan); break;
      case 'ArrowDown': case 's': case 'S': this.cam.panImpulse(0, -pan); break;
      case '+': case '=': this.cam.zoomBy(0.5); break;
      case '-': case '_': this.cam.zoomBy(-0.5); break;
      case 'q': case 'Q': if (this.cam.mode3d) this.cam.rotateBy(0.07, 0); else return; break;
      case 'e': case 'E': if (this.cam.mode3d) this.cam.rotateBy(-0.07, 0); else return; break;
      case 'r': case 'R': case 'PageUp':
        if (this.cam.mode3d) this.cam.rotateBy(0, 0.05); else return; break;
      case 'f': case 'F': case 'PageDown':
        if (this.cam.mode3d) this.cam.rotateBy(0, -0.05); else return; break;
      case 'Home': this.cb.home(); break;
      case 'Escape': this.cb.escape(); break;
      default: return;
    }
    e.preventDefault();
  }
}