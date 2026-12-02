import type { Effect } from './types';
import type { ParticleLayer } from './effects';
import { el } from './util';
import { iconSvg } from './icons';
import { closeAnimated } from './ui';
import { panelHead, emptyState } from './panels';

const KIND: Record<Effect['type'], { icon: string; label: string }> = {
  field: { icon: 'wind', label: 'Flow field' },
  emitter: { icon: 'sparkle', label: 'Emitter' },
  path: { icon: 'road', label: 'Path' }
};

/** Sidebar panel listing the world's particle effects with a switch each. */
export class EffectsPanel {
  readonly root: HTMLElement;
  private body: HTMLElement;
  private sub: HTMLElement;
  onClose: (() => void) | null = null;

  constructor(private layer: ParticleLayer) {
    this.root = el('section', 'panel glass glass-dense effects-panel', { 'aria-label': 'Map effects' });
    const { head, sub } = panelHead('wind', 'Effects', 'Close effects', () => this.onClose?.());
    this.sub = sub;
    this.root.appendChild(head);
    this.body = el('div', 'panel-body');
    this.root.appendChild(this.body);
    this.render();
  }

  close(): void { closeAnimated(this.root, 'closing', 200); }

  render(): void {
    const list = this.layer.list().sort((a, b) =>
      a.type.localeCompare(b.type) || (a.label ?? a.id).localeCompare(b.label ?? b.id));
    this.body.textContent = '';
    const on = list.filter(e => this.layer.isVisible(e)).length;
    this.sub.textContent = list.length ? `${on} of ${list.length} shown` : '';
    if (this.layer.quality === 'off') {
      const note = el('div', 'fx-note');
      note.innerHTML = iconSvg('info', 14);
      note.appendChild(el('span')).textContent = 'Particles are off. Turn them on under Settings → Particles.';
      this.body.appendChild(note);
    }
    if (!list.length) {
      this.body.appendChild(emptyState('wind', 'No effects here', 'Plugins can add wind, smoke and moving paths to this world.'));
      return;
    }
    const ul = el('ul', 'fx-list');
    for (const e of list) {
      const k = KIND[e.type];
      const li = el('li', 'fx-row');
      const label = el('label', 'fx-label');
      const ic = el('span', `fx-icon fx-${e.type}`);
      ic.innerHTML = iconSvg(k.icon, 15);
      label.appendChild(ic);
      const text = el('span', 'fx-text');
      text.appendChild(el('span', 'fx-name')).textContent = e.label || e.id;
      text.appendChild(el('span', 'fx-kind')).textContent = k.label;
      label.appendChild(text);
      const input = el('input', '', { type: 'checkbox', 'aria-label': `Show ${e.label || e.id}` });
      input.checked = this.layer.isVisible(e);
      input.addEventListener('change', () => { this.layer.setVisible(e.id, input.checked); this.render(); });
      label.appendChild(input);
      label.appendChild(el('i', 'fx-switch'));
      li.appendChild(label);
      ul.appendChild(li);
    }
    this.body.appendChild(ul);
  }
}
