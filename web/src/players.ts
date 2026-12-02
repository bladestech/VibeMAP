import type { Player } from './types';
import type { Camera } from './camera';
import type { MarkerOverlay } from './overlay';
import { el, lerpAngle } from './util';
import { avatarDataUrl } from './ui';

interface PState {
  player: Player;
  el: HTMLElement;
  rot: HTMLElement;
  label: HTMLElement;
  x: number; z: number; yaw: number;
  tx: number; tz: number; tyaw: number;
  labelW: number;
}

/** DOM player markers: glide between 500 ms samples, rotate by yaw, follow on click. */
export class PlayerMarkers {
  private layer: HTMLElement;
  private states = new Map<string, PState>();
  private world = '';
  following: string | null = null;
  onFollow: ((uuid: string) => void) | null = null;
  moved = false;

  constructor(layer: HTMLElement) { this.layer = layer; }

  setWorld(world: string): void {
    if (world === this.world) return;
    this.world = world;
    for (const s of this.states.values()) s.el.remove();
    this.states.clear();
  }

  update(players: Player[]): void {
    const seen = new Set<string>();
    for (const p of players) {
      if (p.world !== this.world) continue;
      seen.add(p.uuid);
      let s = this.states.get(p.uuid);
      if (!s) {
        s = this.create(p);
        this.states.set(p.uuid, s);
      }
      s.player = p;
      const jump = Math.hypot(p.x - s.tx, p.z - s.tz);
      if (jump > 256) { s.x = p.x; s.z = p.z; s.yaw = p.yaw; }
      s.tx = p.x; s.tz = p.z; s.tyaw = p.yaw;
    }
    for (const [uuid, s] of [...this.states]) {
      if (!seen.has(uuid)) {
        s.el.style.opacity = '0';
        setTimeout(() => s.el.remove(), 260);
        this.states.delete(uuid);
        if (this.following === uuid) this.following = null;
      }
    }
  }

  private create(p: Player): PState {
    const node = el('div', 'player-marker');
    const inner = el('div', 'pm-inner');
    const ring = el('div', 'pm-ring');
    const rot = el('div', 'pm-rot');
    // Direction wedge behind the head.
    const wedge = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    wedge.setAttribute('viewBox', '0 0 28 28');
    wedge.setAttribute('width', '28');
    wedge.setAttribute('height', '28');
    wedge.setAttribute('class', 'pm-wedge');
    wedge.setAttribute('aria-hidden', 'true');
    // Coloured by CSS (--grass) so it follows the theme.
    wedge.innerHTML = '<path d="M14 27.5 L9 17.5 Q14 19.5 19 17.5 Z" stroke-width="1.2" stroke-linejoin="round"/>';
    rot.appendChild(wedge);
    const head = el('img', 'pm-head', { src: avatarDataUrl(p.uuid), alt: '', width: '16', height: '16' });
    rot.appendChild(head);
    inner.appendChild(ring);
    inner.appendChild(rot);
    const label = el('div', 'pm-label');
    label.textContent = p.name;
    inner.appendChild(label);
    const hit = el('div', 'pm-hit', { role: 'button', tabindex: '0', 'aria-label': `Follow ${p.name}` });
    hit.addEventListener('click', e => { e.stopPropagation(); this.onFollow?.(p.uuid); });
    hit.addEventListener('keydown', e => {
      if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); this.onFollow?.(p.uuid); }
    });
    inner.appendChild(hit);
    node.appendChild(inner);
    this.layer.appendChild(node);
    return {
      player: p, el: node, rot, label,
      x: p.x, z: p.z, yaw: p.yaw, tx: p.x, tz: p.z, tyaw: p.yaw, labelW: 0
    };
  }

  setFollowing(uuid: string | null): void {
    this.following = uuid;
    for (const [id, s] of this.states) {
      s.el.classList.toggle('following', id === uuid);
    }
  }

  getFollowPos(): { x: number; z: number } | null {
    if (!this.following) return null;
    const s = this.states.get(this.following);
    return s ? { x: s.x, z: s.z } : null;
  }

  frame(dt: number, cam: Camera, overlay: MarkerOverlay, reserveLabels: boolean): void {
    this.moved = false;
    const a = 1 - Math.exp(-dt / 0.16);
    const ay = 1 - Math.exp(-dt / 0.22);
    for (const s of this.states.values()) {
      const px = s.x, pz = s.z;
      s.x += (s.tx - s.x) * a;
      s.z += (s.tz - s.z) * a;
      s.yaw = lerpAngle(s.yaw, s.tyaw, ay);
      if (Math.abs(s.x - px) > 0.002 || Math.abs(s.z - pz) > 0.002) this.moved = true;
      const pr = cam.project(s.x, s.z);
      const sx = pr.x, sy = pr.y;
      const vis = cam.visibility(s.x, s.z);
      const off = pr.depth < 0 || vis <= 0.02 || sx < -60 || sx > cam.width + 60 || sy < -60 || sy > cam.height + 60;
      s.el.style.visibility = off ? 'hidden' : '';
      if (off) continue;
      s.el.style.transform = `translate3d(${sx.toFixed(2)}px, ${sy.toFixed(2)}px, 0)`;
      const op = (cam.occluded(s.x, s.z) ? 0.28 : 1) * vis;
      s.el.style.opacity = op >= 0.999 ? '' : op.toFixed(2);
      // MC yaw: 0 = south (+z, screen down), 90 = west (screen left); CSS rotate is clockwise.
      s.rot.style.transform = `rotate(${s.yaw.toFixed(2)}deg)`;
      if (!s.labelW) s.labelW = s.label.offsetWidth || 50;
      if (reserveLabels) {
        const r = { x: sx - s.labelW / 2 - 4, y: sy + 15, w: s.labelW + 8, h: 18 };
        const ok = s.el.classList.contains('following') || overlay.tryReserve(r);
        s.el.classList.toggle('label-hidden', !ok);
      }
    }
  }
}