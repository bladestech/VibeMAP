import type { EditorController, Tool } from './editor';
import type { Layer, Marker, RichText, Style } from './types';
import { el, safeLink, parseColor } from './util';
import { iconSvg, MARKER_ICONS, hasIcon } from './icons';
import { renderRichText, toast, closeAnimated } from './ui';
import { shapeArea, shapePerimeter, formatArea, formatLength } from './geometry';

const TOOLS: { tool: Tool; icon: string; label: string; key: string }[] = [
  { tool: 'select', icon: 'move', label: 'Select & edit', key: 'V' },
  { tool: 'polygon', icon: 'polygon', label: 'Draw area', key: 'P' },
  { tool: 'hole', icon: 'hole', label: 'Cut hole', key: 'H' },
  { tool: 'polyline', icon: 'line', label: 'Draw line', key: 'L' },
  { tool: 'circle', icon: 'circle', label: 'Draw circle', key: 'C' },
  { tool: 'rect', icon: 'rect', label: 'Draw rectangle', key: 'R' },
  { tool: 'point', icon: 'pin', label: 'Place marker', key: 'M' }
];

const SWATCHES = ['#34d562', '#4fd6e0', '#f5a623', '#e5484d', '#c678dd', '#5c9dff', '#ffffff', '#9aa79d'];

/** All editor chrome: toolbar, login, layer manager, property sheet, dialogs. */
export class EditorUI {
  private editor: EditorController;
  private app: HTMLElement;
  private layers: () => Layer[];
  private world: () => string;
  private toolbar: HTMLElement | null = null;
  private sheet: HTMLElement | null = null;
  private sheetId: string | null = null;
  private enterBtn: HTMLElement | null = null;
  private modal: HTMLElement | null = null;
  private mode3d: () => boolean;

  constructor(editor: EditorController, app: HTMLElement, layers: () => Layer[], world: () => string, mode3d: () => boolean = () => false) {
    this.editor = editor;
    this.app = app;
    this.layers = layers;
    this.world = world;
    this.mode3d = mode3d;
  }

  /** "Edit" affordance in the navbar's right end (before Settings); shown when signed out. */
  mountEnterButton(onClick: () => void): void {
    const b = el('button', 'btn editor-enter');
    b.innerHTML = iconSvg('edit', 16);
    const label = el('span', 'ee-label');
    label.textContent = 'Edit';
    b.appendChild(label);
    b.setAttribute('aria-label', 'Enter the map editor');
    b.title = 'Enter the map editor';
    b.addEventListener('click', onClick);
    // main.ts marks demo mode by writing "Enter editor (demo)" into the first span. Keep the
    // navbar label compact: turn that into a small "demo" tag and restore the short label.
    const watch = new MutationObserver(() => {
      const text = label.textContent ?? '';
      if (text === 'Edit') return;
      if (/demo/i.test(text)) {
        b.dataset.demo = '';
        b.setAttribute('aria-label', 'Enter the map editor (demo)');
        b.title = 'Enter the map editor (demo: any code works)';
      }
      label.textContent = 'Edit';
    });
    watch.observe(label, { childList: true, characterData: true, subtree: true });
    const settings = this.app.querySelector('.navbar .nav-settings');
    if (settings?.parentElement) settings.parentElement.insertBefore(b, settings);
    else (this.app.querySelector('.navbar') ?? this.app).appendChild(b);
    this.enterBtn = b;
  }

  sync(): void {
    const active = this.editor.active;
    this.app.classList.toggle('editing', active);
    if (this.enterBtn) {
      // `hidden` belongs to main.ts (no editor backend); editing hides via a class, and 3D
      // only disables the button so the navbar doesn't reflow on a 2D/3D toggle.
      const in3d = this.mode3d();
      const b = this.enterBtn as HTMLButtonElement;
      b.classList.toggle('is-off', active);
      if (b.disabled !== in3d) {
        b.disabled = in3d;
        b.title = in3d ? 'Switch to 2D to edit the map' : b.dataset.demo !== undefined ? 'Enter the map editor (demo: any token works)' : 'Enter the map editor';
      }
    }
    if (active && !this.toolbar) this.buildToolbar();
    if (!active && this.toolbar) { this.toolbar.remove(); this.toolbar = null; }
    if (!active && this.sheet) { this.sheet.remove(); this.sheet = null; this.sheetId = null; }
    if (this.toolbar) this.syncToolbar();
    const sel = this.editor.selected;
    if (active && sel && this.editor.tool === 'select') {
      if (!this.sheet || this.sheetId !== sel.id) this.buildSheet(sel);
    } else if (this.sheet) {
      closeAnimated(this.sheet, 'closing', 180);
      this.sheet = null; this.sheetId = null;
    }
  }

  // ---------- toolbar ----------
  private buildToolbar(): void {
    const bar = el('div', 'editor-toolbar glass');
    bar.setAttribute('role', 'toolbar');
    bar.setAttribute('aria-label', 'Map editor tools');
    // Tools live in a scrollable strip so the identity pill + Leave never get pushed off.
    const scroll = el('div', 'et-scroll');
    const group = el('div', 'et-group');
    for (const t of TOOLS) {
      const b = el('button', 'btn et-tool');
      b.dataset.tool = t.tool;
      b.innerHTML = iconSvg(t.icon, 17);
      b.title = `${t.label} (${t.key})`;
      b.setAttribute('aria-label', t.label);
      b.setAttribute('aria-pressed', 'false');
      b.addEventListener('click', () => this.editor.setTool(t.tool));
      group.appendChild(b);
    }
    scroll.appendChild(group);
    scroll.appendChild(el('div', 'et-sep'));

    const snap = el('button', 'btn et-snap');
    snap.innerHTML = iconSvg('target', 16);
    snap.title = 'Toggle snapping (hold Alt to bypass)';
    snap.setAttribute('aria-label', 'Toggle snapping');
    snap.addEventListener('click', () => this.editor.toggleSnap());
    scroll.appendChild(snap);

    const undo = el('button', 'btn et-undo');
    undo.innerHTML = iconSvg('undo', 16);
    undo.title = 'Undo (Ctrl+Z)';
    undo.setAttribute('aria-label', 'Undo');
    undo.addEventListener('click', () => this.editor.undo());
    const redo = el('button', 'btn et-redo');
    redo.innerHTML = iconSvg('redo', 16);
    redo.title = 'Redo (Ctrl+Shift+Z)';
    redo.setAttribute('aria-label', 'Redo');
    redo.addEventListener('click', () => this.editor.redo());
    scroll.appendChild(undo); scroll.appendChild(redo);
    scroll.appendChild(el('div', 'et-sep'));

    const layerWrap = el('div', 'et-layer');
    layerWrap.appendChild(el('span', 'et-layer-label')).textContent = 'Layer';
    const select = el('select', 'et-layer-select');
    select.setAttribute('aria-label', 'Active editor layer');
    select.addEventListener('change', () => this.editor.setActiveLayer(select.value || null));
    layerWrap.appendChild(select);
    const manage = el('button', 'btn et-manage');
    manage.innerHTML = iconSvg('layers', 15);
    manage.title = 'Manage layers';
    manage.setAttribute('aria-label', 'Manage layers');
    manage.addEventListener('click', () => this.openLayerManager());
    layerWrap.appendChild(manage);
    const widgetsBtn = el('button', 'btn et-manage');
    widgetsBtn.innerHTML = iconSvg('widgets', 15);
    widgetsBtn.title = 'Widgets on the map';
    widgetsBtn.setAttribute('aria-label', 'Widgets on the map');
    widgetsBtn.addEventListener('click', () => void this.openWidgetManager());
    layerWrap.appendChild(widgetsBtn);
    scroll.appendChild(layerWrap);
    bar.appendChild(scroll);

    const hint = el('div', 'et-hint3d');
    hint.innerHTML = iconSvg('box', 13);
    hint.appendChild(el('span')).textContent = 'Switch to 2D to edit';
    hint.hidden = true;
    bar.appendChild(hint);

    const who = el('div', 'et-who');
    who.innerHTML = iconSvg('edit', 14);
    who.appendChild(el('span', 'et-who-pre')).textContent = 'Editing as';
    const name = el('span', 'et-who-name');
    who.appendChild(name);
    bar.appendChild(who);
    const leave = el('button', 'btn et-leave');
    leave.innerHTML = iconSvg('logout', 15);
    leave.appendChild(el('span')).textContent = 'Leave';
    leave.title = 'Leave the editor';
    leave.setAttribute('aria-label', 'Leave the editor');
    leave.addEventListener('click', () => void this.editor.logout());
    bar.appendChild(leave);

    this.app.appendChild(bar);
    this.toolbar = bar;
    this.syncToolbar();
  }

  private syncToolbar(): void {
    const bar = this.toolbar!;
    const in3d = this.mode3d();
    bar.classList.toggle('in-3d', in3d);
    const hint = bar.querySelector('.et-hint3d') as HTMLElement;
    hint.hidden = !in3d;
    bar.querySelectorAll('.et-tool').forEach(b => {
      const on = (b as HTMLElement).dataset.tool === this.editor.tool;
      b.setAttribute('aria-pressed', String(on));
      b.classList.toggle('on', on);
      (b as HTMLButtonElement).disabled = in3d;
    });
    const snap = bar.querySelector('.et-snap') as HTMLButtonElement;
    snap.classList.toggle('on', this.editor.snapEnabled);
    snap.setAttribute('aria-pressed', String(this.editor.snapEnabled));
    snap.disabled = in3d;
    (bar.querySelector('.et-undo') as HTMLButtonElement).disabled = !this.editor.canUndo;
    (bar.querySelector('.et-redo') as HTMLButtonElement).disabled = !this.editor.canRedo;
    (bar.querySelector('.et-who-name') as HTMLElement).textContent = this.editor.session?.player ?? '';
    const select = bar.querySelector('.et-layer-select') as HTMLSelectElement;
    const editable = this.layers().filter(l => l.owner === 'editor' && l.world === this.world());
    const sig = editable.map(l => l.id + l.label).join('|') + '#' + this.editor.activeLayerId;
    if (select.dataset.sig !== sig) {
      select.dataset.sig = sig;
      select.textContent = '';
      if (!editable.length) {
        const o = el('option'); o.value = ''; o.textContent = 'No editor layers — create one';
        select.appendChild(o);
      }
      for (const l of editable) {
        const o = el('option'); o.value = l.id; o.textContent = l.label;
        if (l.id === this.editor.activeLayerId) o.selected = true;
        select.appendChild(o);
      }
    }
  }

  // ---------- login ----------
  /**
   * The editor login: a one-time code from `/vibemap editor`. `demo` = the mock backend, where
   * any code works.
   */
  openLogin(demo = false): void {
    const api = this.editor;
    const body = el('div', 'modal-body login-body');
    body.appendChild(el('p', 'modal-text')).textContent = demo
      ? 'Demo mode: type any code to try the editor. On a real server, admins get a code with /vibemap editor.'
      : 'Run /vibemap editor in game (or /vibemap editor <name> from the console) and enter the code it gives you, or open its link. Each code works once and expires after a few minutes.';
    const input = el('input', 'field-input login-code', {
      type: 'text', placeholder: 'XXXX-XXXX-XXXX', 'aria-label': 'Login code', autocomplete: 'one-time-code',
      autocapitalize: 'characters', spellcheck: 'false', maxlength: '16', inputmode: 'text'
    });
    // Group as XXXX-XXXX-XXXX while typing; the server also accepts any spacing and case.
    input.addEventListener('input', () => {
      if (demo) return;
      const raw = input.value.toUpperCase().replace(/[^0-9A-Z]/g, '').slice(0, 12);
      const grouped = raw.match(/.{1,4}/g)?.join('-') ?? '';
      if (grouped !== input.value) input.value = grouped;
    });
    body.appendChild(input);
    const err = el('div', 'modal-err');
    err.setAttribute('role', 'alert');
    body.appendChild(err);
    let busy = false;
    const submit = async () => {
      if (busy || !input.value.trim()) return;
      busy = true;
      err.textContent = '';
      const ok = await api.login(input.value, true);
      busy = false;
      if (ok) this.closeModal();
      else { err.textContent = api.lastError ?? 'That code did not work.'; input.select(); }
    };
    input.addEventListener('keydown', e => { if (e.key === 'Enter') void submit(); });
    this.showModal('Editor login', 'login', body, [
      { label: 'Cancel', kind: 'ghost', onClick: () => this.closeModal() },
      { label: 'Log in', kind: 'primary', onClick: () => void submit() }
    ]);
    setTimeout(() => input.focus(), 60);
  }

  // ---------- widgets ----------
  /** Lists every widget with a switch that shows or hides it on the public map. */
  async openWidgetManager(): Promise<void> {
    const body = el('div', 'modal-body layer-manager');
    body.appendChild(el('p', 'modal-text')).textContent =
      'Choose which widgets visitors see. Built-in widgets start hidden; widgets from other plugins start shown.';
    const list = el('div', 'lm-list wm-list');
    body.appendChild(list);
    this.showModal('Widgets', 'widgets', body, [{ label: 'Done', kind: 'primary', onClick: () => this.closeModal() }]);
    let items;
    try { items = await this.editor.widgetList(); } catch (e) {
      list.appendChild(el('div', 'lm-empty')).textContent = `Could not load widgets: ${(e as Error).message}`;
      return;
    }
    if (!items.length) {
      const empty = el('div', 'lm-empty');
      empty.innerHTML = iconSvg('widgets', 20);
      empty.appendChild(el('span')).textContent = 'No widgets yet. They appear here once the server or a plugin offers them.';
      list.appendChild(empty);
      return;
    }
    items.sort((a, b) => (a.title ?? a.id).localeCompare(b.title ?? b.id));
    for (const w of items) {
      const row = el('label', 'lm-row wm-row td-toggle');
      const text = el('span', 'wm-text');
      text.appendChild(el('span', 'td-label')).textContent = w.title || w.id;
      text.appendChild(el('span', 'wm-owner')).textContent = w.owner === 'VibeMAP' ? 'Built in' : w.owner ? `From ${w.owner}` : 'Plugin widget';
      row.appendChild(text);
      const input = el('input', '', { type: 'checkbox', role: 'switch' });
      input.checked = w.visible;
      input.setAttribute('aria-label', `Show ${w.title || w.id} on the map`);
      input.addEventListener('change', async () => {
        input.disabled = true;
        const ok = await this.editor.setWidgetVisible(w.id, input.checked);
        if (!ok) input.checked = !input.checked;
        input.disabled = false;
      });
      row.appendChild(input);
      row.appendChild(el('i', 'td-switch')).setAttribute('aria-hidden', 'true');
      list.appendChild(row);
    }
  }

  // ---------- layer manager ----------
  openLayerManager(): void {
    const body = el('div', 'modal-body layer-manager');
    const list = el('div', 'lm-list');
    const rebuild = () => {
      list.textContent = '';
      const editable = this.layers().filter(l => l.owner === 'editor' && l.world === this.world());
      if (!editable.length) {
        const empty = el('div', 'lm-empty');
        empty.innerHTML = iconSvg('layers', 20);
        empty.appendChild(el('span')).textContent = 'No editor layers yet. Name one below to start drawing.';
        list.appendChild(empty);
      }
      const byId = new Map(editable.map(l => [l.id, l]));
      const depth = (l: Layer): number => { let d = 0, p = l.parent; while (p && byId.has(p)) { d++; p = byId.get(p)!.parent; } return d; };
      const sorted = [...editable].sort((a, b) => (b.priority ?? 0) - (a.priority ?? 0));
      for (const l of sorted) {
        const row = el('div', 'lm-row');
        row.style.paddingLeft = `${8 + depth(l) * 16}px`;
        const name = el('input', 'lm-name', { value: l.label, 'aria-label': `Rename ${l.label}` });
        name.addEventListener('change', () => { if (name.value.trim()) this.editor.renameLayer(l.id, name.value.trim()); });
        row.appendChild(name);
        const up = el('button', 'btn lm-btn'); up.innerHTML = iconSvg('chevron', 13, 'flip'); up.title = 'Raise priority'; up.setAttribute('aria-label', `Raise ${l.label}`);
        up.addEventListener('click', () => this.editor.setLayerPriority(l.id, (l.priority ?? 0) + 1));
        const down = el('button', 'btn lm-btn'); down.innerHTML = iconSvg('chevron', 13); down.title = 'Lower priority'; down.setAttribute('aria-label', `Lower ${l.label}`);
        down.addEventListener('click', () => this.editor.setLayerPriority(l.id, (l.priority ?? 0) - 1));
        row.appendChild(up); row.appendChild(down);
        const parent = el('select', 'lm-parent');
        parent.setAttribute('aria-label', `Parent of ${l.label}`);
        const none = el('option'); none.value = ''; none.textContent = 'No parent'; parent.appendChild(none);
        for (const o of editable) {
          if (o.id === l.id) continue;
          const op = el('option'); op.value = o.id; op.textContent = o.label;
          if (o.id === l.parent) op.selected = true;
          parent.appendChild(op);
        }
        parent.addEventListener('change', () => this.editor.reparentLayer(l.id, parent.value || null));
        row.appendChild(parent);
        const del = el('button', 'btn lm-btn danger'); del.innerHTML = iconSvg('trash', 14); del.title = 'Delete layer'; del.setAttribute('aria-label', `Delete ${l.label}`);
        del.addEventListener('click', () => this.confirmDeleteLayer(l));
        row.appendChild(del);
        list.appendChild(row);
      }
    };
    rebuild();
    body.appendChild(list);

    const create = el('div', 'lm-create');
    const nameInput = el('input', 'field-input', { placeholder: 'New layer name', 'aria-label': 'New layer name' });
    const parentSel = el('select', 'field-input');
    const none = el('option'); none.value = ''; none.textContent = 'Top level'; parentSel.appendChild(none);
    for (const l of this.layers().filter(l => l.world === this.world())) {
      const o = el('option'); o.value = l.id; o.textContent = `${l.label}${l.owner === 'editor' ? '' : ' (read-only)'}`;
      parentSel.appendChild(o);
    }
    const addBtn = el('button', 'btn primary');
    addBtn.innerHTML = iconSvg('plus', 15);
    addBtn.appendChild(el('span')).textContent = 'Create';
    addBtn.addEventListener('click', () => {
      const label = nameInput.value.trim();
      if (!label) { toast('Name the layer first', 'info'); return; }
      this.editor.createLayer(label, parentSel.value || null, '#34d562');
      nameInput.value = '';
      rebuild();
      this.syncToolbar();
    });
    create.appendChild(nameInput); create.appendChild(parentSel); create.appendChild(addBtn);
    body.appendChild(create);

    this.showModal('Manage layers', 'layers', body, [
      { label: 'Done', kind: 'primary', onClick: () => { this.closeModal(); this.sync(); } }
    ], rebuild);
  }

  private confirmDeleteLayer(l: Layer): void {
    const ids = this.descendantIds(l.id);
    const markerCount = 0;
    const body = el('div', 'modal-body');
    body.appendChild(el('p', 'modal-text')).textContent =
      `Delete “${l.label}”${ids.length > 1 ? ` and ${ids.length - 1} child layer(s)` : ''}? Markers in these layers are removed too. You can undo this.`;
    this.showModal('Delete layer', 'trash', body, [
      { label: 'Cancel', kind: 'ghost', onClick: () => this.closeModal() },
      { label: 'Delete', kind: 'danger', onClick: () => { this.editor.deleteLayer(l.id); this.closeModal(); this.openLayerManager(); } }
    ]);
    void markerCount;
  }

  private descendantIds(root: string): string[] {
    const layers = this.layers();
    const out = [root]; const queue = [root];
    while (queue.length) {
      const cur = queue.shift()!;
      for (const l of layers) if (l.parent === cur && !out.includes(l.id)) { out.push(l.id); queue.push(l.id); }
    }
    return out;
  }

  // ---------- property sheet ----------
  private buildSheet(m: Marker): void {
    if (this.sheet) this.sheet.remove();
    const sheet = el('aside', 'editor-sheet glass glass-dense');
    sheet.setAttribute('aria-label', 'Marker properties');
    this.sheetId = m.id;

    const head = el('div', 'sheet-head');
    const title = el('div', 'sheet-title');
    title.innerHTML = iconSvg(m.type === 'point' ? (m.icon && hasIcon(m.icon) ? m.icon : 'pin') : m.type === 'circle' ? 'circle' : m.type === 'rect' ? 'rect' : m.type === 'polyline' ? 'line' : 'polygon', 16);
    title.appendChild(el('span')).textContent = m.label || 'Untitled';
    head.appendChild(title);
    const close = el('button', 'btn panel-close');
    close.innerHTML = iconSvg('x', 15);
    close.setAttribute('aria-label', 'Close properties');
    close.addEventListener('click', () => this.editor.select(null));
    head.appendChild(close);
    sheet.appendChild(head);

    const body = el('div', 'sheet-body');

    // metrics
    const area = shapeArea(m), peri = shapePerimeter(m);
    if (area > 0 || peri > 0) {
      const metrics = el('div', 'sheet-metrics');
      if (area > 0) metrics.appendChild(el('span')).textContent = formatArea(area);
      if (peri > 0) metrics.appendChild(el('span')).textContent = formatLength(peri);
      body.appendChild(metrics);
    }

    // label + tooltip
    const labelInput = el('input', 'field-input', { value: m.label ?? '', placeholder: 'Name this place' });
    labelInput.addEventListener('change', () => this.editor.updateSelected({ label: labelInput.value || null }));
    body.appendChild(this.field('Label', labelInput));
    body.appendChild(this.field('Tooltip', (() => {
      const i = el('input', 'field-input', { value: m.tooltip ?? '', placeholder: 'Shown on hover' });
      i.addEventListener('change', () => this.editor.updateSelected({ tooltip: i.value || null }));
      return i;
    })()));

    // point icon picker
    if (m.type === 'point') {
      const wrap = el('div', 'sheet-field');
      wrap.appendChild(el('label', 'field-label')).textContent = 'Icon';
      const grid = el('div', 'icon-grid');
      const current = m.icon && hasIcon(m.icon) ? m.icon : 'pin';
      for (const name of MARKER_ICONS) {
        const b = el('button', 'icon-cell' + (name === current ? ' on' : ''));
        b.innerHTML = iconSvg(name, 18);
        b.title = name;
        b.setAttribute('aria-label', `Icon ${name}`);
        b.setAttribute('aria-pressed', String(name === current));
        b.addEventListener('click', () => {
          this.editor.updateSelected({ icon: name });
          grid.querySelectorAll('.icon-cell').forEach(c => { c.classList.remove('on'); c.setAttribute('aria-pressed', 'false'); });
          b.classList.add('on'); b.setAttribute('aria-pressed', 'true');
        });
        grid.appendChild(b);
      }
      wrap.appendChild(grid);
      body.appendChild(wrap);
    }

    // popup rich text
    body.appendChild(this.richEditor(m));

    // style
    body.appendChild(this.styleEditor(m));

    // category + zoom
    const layer = this.layers().find(l => l.id === m.layer);
    const cats = this.flattenCategories(layer);
    if (cats.length) {
      body.appendChild(this.field('Category', (() => {
        const s = el('select', 'field-input');
        const none = el('option'); none.value = ''; none.textContent = 'None'; s.appendChild(none);
        for (const c of cats) {
          const o = el('option'); o.value = c.path; o.textContent = c.label;
          if (c.path === (m.category ?? '')) o.selected = true;
          s.appendChild(o);
        }
        s.addEventListener('change', () => this.editor.updateSelected({ category: s.value || null }));
        return s;
      })()));
    }
    const zoomRow = el('div', 'sheet-row');
    zoomRow.appendChild(this.field('Min zoom', (() => {
      const i = el('input', 'field-input', { type: 'number', step: '0.5', value: m.style?.min_zoom != null ? String(m.style.min_zoom) : '' });
      i.addEventListener('change', () => this.patchStyle({ min_zoom: i.value === '' ? null : Number(i.value) }));
      return i;
    })()));
    zoomRow.appendChild(this.field('Max zoom', (() => {
      const i = el('input', 'field-input', { type: 'number', step: '0.5', value: m.style?.max_zoom != null ? String(m.style.max_zoom) : '' });
      i.addEventListener('change', () => this.patchStyle({ max_zoom: i.value === '' ? null : Number(i.value) }));
      return i;
    })()));
    body.appendChild(zoomRow);

    sheet.appendChild(body);

    const foot = el('div', 'sheet-foot');
    const del = el('button', 'btn danger sheet-delete');
    del.innerHTML = iconSvg('trash', 15);
    del.appendChild(el('span')).textContent = 'Delete shape';
    del.addEventListener('click', () => this.editor.deleteSelected());
    foot.appendChild(del);
    sheet.appendChild(foot);

    this.app.appendChild(sheet);
    this.sheet = sheet;
    // After drawing a new shape, land in the name field ready to type. Selecting an existing
    // shape leaves focus on the map so editor shortcuts (Delete, arrows, Ctrl+Z) work.
    if (this.editor.focusNameFor === m.id) {
      this.editor.focusNameFor = null;
      setTimeout(() => { labelInput.focus({ preventScroll: true }); labelInput.select(); }, 90);
    }
  }

  private patchStyle(patch: Partial<Style>): void {
    const m = this.editor.selected;
    if (!m) return;
    this.editor.updateSelected({ style: { ...(m.style ?? {}), ...patch } });
  }

  private field(label: string, control: HTMLElement): HTMLElement {
    const wrap = el('div', 'sheet-field');
    const l = el('label', 'field-label');
    l.textContent = label;
    wrap.appendChild(l);
    wrap.appendChild(control);
    return wrap;
  }

  private flattenCategories(layer: Layer | undefined): { path: string; label: string }[] {
    const out: { path: string; label: string }[] = [];
    const walk = (cats: { id: string; label: string; children?: unknown[] }[], path: string, depth: number) => {
      for (const c of cats) {
        const p = path ? `${path}/${c.id}` : c.id;
        out.push({ path: p, label: `${'— '.repeat(depth)}${c.label}` });
        walk((c.children ?? []) as { id: string; label: string; children?: unknown[] }[], p, depth + 1);
      }
    };
    walk((layer?.categories ?? []) as { id: string; label: string; children?: unknown[] }[], '', 0);
    return out;
  }

  private styleEditor(m: Marker): HTMLElement {
    const wrap = el('div', 'sheet-field');
    wrap.appendChild(el('label', 'field-label')).textContent = 'Style';
    const s = m.style ?? {};
    const isLine = m.type === 'polyline';

    const strokeRow = el('div', 'style-row');
    strokeRow.appendChild(el('span', 'style-name')).textContent = 'Stroke';
    const strokeColor = el('input', 'color-input', { type: 'color', value: this.hex6(s.stroke ?? '#34d562') });
    strokeColor.setAttribute('aria-label', 'Stroke colour');
    strokeColor.addEventListener('change', () => this.patchStyle({ stroke: strokeColor.value }));
    strokeRow.appendChild(strokeColor);
    const strokeW = el('input', 'range-input', { type: 'range', min: '1', max: '8', step: '1', value: String(s.stroke_width ?? 2) });
    strokeW.setAttribute('aria-label', 'Stroke width');
    strokeW.addEventListener('change', () => this.patchStyle({ stroke_width: Number(strokeW.value) }));
    strokeRow.appendChild(strokeW);
    const strokeO = el('input', 'range-input', { type: 'range', min: '0', max: '1', step: '0.05', value: String(s.stroke_opacity ?? 1) });
    strokeO.setAttribute('aria-label', 'Stroke opacity');
    strokeO.addEventListener('change', () => this.patchStyle({ stroke_opacity: Number(strokeO.value) }));
    strokeRow.appendChild(strokeO);
    wrap.appendChild(strokeRow);

    if (!isLine) {
      const fillRow = el('div', 'style-row');
      fillRow.appendChild(el('span', 'style-name')).textContent = 'Fill';
      const fillColor = el('input', 'color-input', { type: 'color', value: this.hex6(s.fill ?? '#34d562') });
      fillColor.setAttribute('aria-label', 'Fill colour');
      fillColor.addEventListener('change', () => this.patchStyle({ fill: fillColor.value }));
      fillRow.appendChild(fillColor);
      const fillO = el('input', 'range-input', { type: 'range', min: '0', max: '1', step: '0.05', value: String(s.fill_opacity ?? 0.18) });
      fillO.setAttribute('aria-label', 'Fill opacity');
      fillO.addEventListener('change', () => this.patchStyle({ fill_opacity: Number(fillO.value) }));
      fillRow.appendChild(fillO);
      const swatches = el('div', 'swatches');
      swatches.setAttribute('role', 'group');
      swatches.setAttribute('aria-label', 'Colour presets');
      const currentFill = this.hex6(s.fill ?? '#34d562').toLowerCase();
      const markSwatch = (hex: string) => swatches.querySelectorAll('.swatch').forEach(w => {
        const on = (w as HTMLElement).dataset.color === hex;
        w.classList.toggle('on', on);
        w.setAttribute('aria-pressed', String(on));
      });
      for (const c of SWATCHES) {
        const b = el('button', 'swatch');
        b.dataset.color = c.toLowerCase();
        b.style.background = c;
        b.title = c;
        b.setAttribute('aria-label', `Use colour ${c}`);
        b.addEventListener('click', () => {
          this.patchStyle({ stroke: c, fill: c });
          strokeColor.value = c; fillColor.value = c;
          markSwatch(c.toLowerCase());
        });
        swatches.appendChild(b);
      }
      markSwatch(currentFill);
      fillColor.addEventListener('input', () => markSwatch(fillColor.value.toLowerCase()));
      fillRow.appendChild(swatches);
      wrap.appendChild(fillRow);
    }
    return wrap;
  }

  private hex6(c: string): string {
    const p = parseColor(c);
    if (!p) return '#34d562';
    const h = (n: number) => Math.round(n).toString(16).padStart(2, '0');
    return `#${h(p[0])}${h(p[1])}${h(p[2])}`;
  }

  // ---------- safe span-based RichText editor ----------
  private richEditor(m: Marker): HTMLElement {
    const wrap = el('div', 'sheet-field');
    wrap.appendChild(el('label', 'field-label')).textContent = 'Popup content';
    let spans: RichText = (m.popup ?? []).map(s => ({ ...s }));
    const list = el('div', 'rt-list');
    const preview = el('div', 'rt-preview');

    const renderPreview = () => {
      preview.textContent = '';
      if (spans.length) preview.appendChild(renderRichText(spans));
      else preview.appendChild(el('span', 'rt-empty')).textContent = 'Empty popup';
    };
    const commit = () => {
      const cleaned = spans.filter(s => s.newline || s.text.length > 0);
      this.editor.updateSelected({ popup: cleaned.length ? cleaned : null });
      renderPreview();
    };

    const rebuild = () => {
      list.textContent = '';
      spans.forEach((span, idx) => {
        const row = el('div', 'rt-row');
        if (span.newline) {
          row.appendChild(el('span', 'rt-nl')).textContent = '↵ newline';
        } else {
          const text = el('input', 'rt-text', { value: span.text, placeholder: 'Text', 'aria-label': `Span ${idx + 1} text` });
          text.addEventListener('input', () => { span.text = text.value; renderPreview(); });
          text.addEventListener('change', commit);
          row.appendChild(text);
          const bold = el('button', 'btn rt-toggle' + (span.bold ? ' on' : ''));
          bold.innerHTML = iconSvg('bold', 13); bold.title = 'Bold';
          bold.setAttribute('aria-label', 'Bold'); bold.setAttribute('aria-pressed', String(!!span.bold));
          bold.addEventListener('click', () => { span.bold = !span.bold; bold.classList.toggle('on', !!span.bold); bold.setAttribute('aria-pressed', String(!!span.bold)); commit(); });
          const italic = el('button', 'btn rt-toggle' + (span.italic ? ' on' : ''));
          italic.innerHTML = iconSvg('italic', 13); italic.title = 'Italic';
          italic.setAttribute('aria-label', 'Italic'); italic.setAttribute('aria-pressed', String(!!span.italic));
          italic.addEventListener('click', () => { span.italic = !span.italic; italic.classList.toggle('on', !!span.italic); italic.setAttribute('aria-pressed', String(!!span.italic)); commit(); });
          const color = el('input', 'color-input rt-color', { type: 'color', value: this.hex6(span.color ?? '#eafff0') });
          color.title = 'Text colour'; color.setAttribute('aria-label', 'Text colour');
          color.addEventListener('change', () => { span.color = color.value; commit(); });
          const link = el('button', 'btn rt-toggle' + (span.link ? ' on' : ''));
          link.innerHTML = iconSvg('link', 13); link.title = 'Link (http/https)';
          link.setAttribute('aria-label', 'Link'); link.setAttribute('aria-pressed', String(!!span.link));
          link.addEventListener('click', () => {
            const url = window.prompt('Link URL (http or https):', span.link ?? 'https://');
            if (url === null) return;
            const safe = safeLink(url);
            if (url && !safe) { toast('Only http(s) links are allowed', 'x'); return; }
            span.link = safe;
            link.classList.toggle('on', !!safe);
            link.setAttribute('aria-pressed', String(!!safe));
            commit();
          });
          row.appendChild(bold); row.appendChild(italic); row.appendChild(color); row.appendChild(link);
        }
        const rm = el('button', 'btn rt-rm');
        rm.innerHTML = iconSvg('x', 12); rm.title = 'Remove span'; rm.setAttribute('aria-label', 'Remove span');
        rm.addEventListener('click', () => { spans.splice(idx, 1); rebuild(); commit(); });
        row.appendChild(rm);
        list.appendChild(row);
      });
      renderPreview();
    };

    const add = el('div', 'rt-add');
    const addText = el('button', 'btn rt-addbtn');
    addText.innerHTML = iconSvg('plus', 13); addText.appendChild(el('span')).textContent = 'Text';
    addText.addEventListener('click', () => { spans.push({ text: '' }); rebuild(); });
    const addNl = el('button', 'btn rt-addbtn');
    addNl.innerHTML = iconSvg('minus', 13); addNl.appendChild(el('span')).textContent = 'Newline';
    addNl.addEventListener('click', () => { spans.push({ text: '', newline: true }); rebuild(); commit(); });
    add.appendChild(addText); add.appendChild(addNl);

    wrap.appendChild(list);
    wrap.appendChild(add);
    wrap.appendChild(preview);
    rebuild();
    return wrap;
  }

  // ---------- generic modal ----------
  private showModal(
    title: string, icon: string, body: HTMLElement,
    actions: { label: string; kind: 'primary' | 'ghost' | 'danger'; onClick: () => void }[],
    onSync?: () => void
  ): void {
    this.closeModal();
    const scrim = el('div', 'modal-scrim');
    const card = el('div', 'modal glass glass-dense');
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');
    card.setAttribute('aria-label', title);
    const head = el('div', 'modal-head');
    const t = el('div', 'modal-title');
    t.innerHTML = iconSvg(icon, 17);
    t.appendChild(el('span')).textContent = title;
    head.appendChild(t);
    const close = el('button', 'btn panel-close');
    close.innerHTML = iconSvg('x', 15);
    close.setAttribute('aria-label', 'Close dialog');
    close.addEventListener('click', () => this.closeModal());
    head.appendChild(close);
    card.appendChild(head);
    card.appendChild(body);
    const foot = el('div', 'modal-foot');
    for (const a of actions) {
      const b = el('button', `btn ${a.kind === 'primary' ? 'primary' : a.kind === 'danger' ? 'danger' : 'ghost'}`);
      b.textContent = a.label;
      b.addEventListener('click', a.onClick);
      foot.appendChild(b);
    }
    card.appendChild(foot);
    scrim.appendChild(card);
    scrim.addEventListener('pointerdown', e => { if (e.target === scrim) this.closeModal(); });
    this.app.appendChild(scrim);
    this.modal = scrim;
    this.modalSync = onSync ?? null;
    const first = card.querySelector('input, select, button.primary') as HTMLElement | null;
    setTimeout(() => first?.focus(), 50);
  }

  private modalSync: (() => void) | null = null;

  /** Re-render an open layer manager after external changes. */
  refreshModal(): void { this.modalSync?.(); }

  closeModal(): void {
    if (!this.modal) return;
    const m = this.modal;
    this.modal = null;
    this.modalSync = null;
    closeAnimated(m, 'closing', 160);
  }

  get modalOpen(): boolean { return this.modal !== null; }
}