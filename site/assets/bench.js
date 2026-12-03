// Benchmarks page: everything is drawn from data/benchmarks.json (written by bench/summarize.py).
// Renderers without results are shown as pending; nothing is estimated.

const COLORS = { vibemap: '#34d562', squaremap: '#4aa8ff', pl3xmap: '#c084fc', bluemap: '#7c9cff', dynmap: '#ffb224' };
const LOG_MIN = 2, LOG_MAX = 5;   // dial range: 100 to 100,000 chunks/s
const CX = 120, CY = 122, R = 96, START = 150, SWEEP = 240;

const $ = sel => document.querySelector(sel);
const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
const fmtInt = n => Math.round(n).toLocaleString('en');
const fmtTime = s => s < 60 ? `${s.toFixed(s < 10 ? 2 : 1)} s` : s < 3600
  ? `${Math.floor(s / 60)} min ${String(Math.round(s % 60)).padStart(2, '0')} s`
  : `${Math.floor(s / 3600)} h ${String(Math.round((s % 3600) / 60)).padStart(2, '0')} min`;
const fmtMB = mb => mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${fmtInt(mb)} MB`;

function polar(deg, r = R) {
  const a = deg * Math.PI / 180;
  return [CX + r * Math.cos(a), CY + r * Math.sin(a)];
}
function arc(from, to, r = R) {
  const [x0, y0] = polar(from, r), [x1, y1] = polar(to, r);
  return `M${x0.toFixed(2)} ${y0.toFixed(2)}A${r} ${r} 0 ${to - from > 180 ? 1 : 0} 1 ${x1.toFixed(2)} ${y1.toFixed(2)}`;
}
const frac = v => Math.min(1, Math.max(0, (Math.log10(Math.max(v, 1)) - LOG_MIN) / (LOG_MAX - LOG_MIN)));

function gauge(r, lead, vibe) {
  const card = el('article', `card gauge${lead ? ' lead-card' : ''}${r.status !== 'measured' ? ' pending' : ''}`);
  const len = R * SWEEP * Math.PI / 180;
  const ticks = [];
  for (let p = LOG_MIN; p <= LOG_MAX; p++) {
    const a = START + SWEEP * (p - LOG_MIN) / (LOG_MAX - LOG_MIN);
    const [x0, y0] = polar(a, R - 14), [x1, y1] = polar(a, R - 22), [lx, ly] = polar(a, R - 36);
    ticks.push(`<line class="g-tick" x1="${x0}" y1="${y0}" x2="${x1}" y2="${y1}"/>`,
      `<text class="g-tick-label" x="${lx}" y="${ly + 3.5}">${p === 2 ? '100' : p === 3 ? '1k' : p === 4 ? '10k' : '100k'}</text>`);
  }
  const color = COLORS[r.id] ?? '#34d562';
  card.innerHTML = `
    <svg viewBox="0 0 240 168" role="img" aria-label="${r.name}: ${r.status === 'measured' ? fmtInt(r.chunks_per_second) + ' chunks per second' : 'pending'}">
      <path class="g-track" d="${arc(START, START + SWEEP)}"/>
      <path class="g-fill" d="${arc(START, START + SWEEP)}" stroke="${color}" stroke-dasharray="${len}" stroke-dashoffset="${len}"/>
      ${ticks.join('')}
      <g class="g-needle" style="transform: rotate(${START - 270}deg)"><path d="M118 122 120 40 122 122z"/></g>
      <circle class="g-hub" cx="${CX}" cy="${CY}" r="7"/>
    </svg>`;
  const val = el('div', 'g-value', r.status === 'measured' ? fmtInt(r.chunks_per_second) : 'Pending');
  card.append(val, el('div', 'g-unit', r.status === 'measured' ? 'chunks per second' : 'not measured yet'),
    el('div', 'g-name', r.name), el('div', 'g-ver', r.status === 'measured' ? `${r.version} · ${r.recorded}` : 'version recorded with each run'));
  if (r.status === 'measured' && vibe && r.id !== 'vibemap') {
    const x = vibe.chunks_per_second / r.chunks_per_second;
    card.append(el('div', 'g-x', x >= 1 ? `VibeMAP is ${x >= 10 ? Math.round(x) : x.toFixed(1)}× faster` : `${(1 / x).toFixed(1)}× faster than VibeMAP`));
  } else if (r.status === 'measured' && r.id === 'vibemap') {
    card.append(el('div', 'g-x', `${fmtTime(r.median_seconds)} for the whole world`));
  }
  card.dataset.frac = r.status === 'measured' ? frac(r.chunks_per_second) : '0';
  return card;
}

function animateGauges() {
  const cards = document.querySelectorAll('.gauge');
  const run = card => {
    const f = +card.dataset.frac;
    const fill = card.querySelector('.g-fill'), needle = card.querySelector('.g-needle');
    const len = parseFloat(fill.getAttribute('stroke-dasharray'));
    fill.style.strokeDashoffset = String(len * (1 - f));
    needle.style.transform = `rotate(${START - 270 + SWEEP * f}deg)`;
  };
  if (!('IntersectionObserver' in window)) { cards.forEach(run); return; }
  const io = new IntersectionObserver(es => es.forEach(e => { if (e.isIntersecting) { run(e.target); io.unobserve(e.target); } }), { threshold: 0.35 });
  cards.forEach(c => io.observe(c));
}

function bars(rs) {
  const box = $('#bars');
  const max = Math.max(...rs.map(r => r.median_seconds));
  for (const r of rs) {
    const row = el('div', 'bar-row');
    const label = el('div', 'bar-label', r.name);
    label.append(el('small', '', r.version));
    const track = el('div', 'bar-track');
    const fill = el('div', `bar-fill${r.id === 'vibemap' ? '' : ' other'}`);
    fill.dataset.w = String(Math.max(1.2, r.median_seconds / max * 100));
    const runs = r.runs_seconds.length > 1 ? ` (runs: ${r.runs_seconds.map(fmtTime).join(', ')})` : ' (single run)';
    track.append(fill, el('span', 'bar-value', fmtTime(r.median_seconds) + runs));
    row.append(label, track);
    box.append(row);
    if (r.note) box.append(el('p', 'bar-note faint', r.note));
  }
  const go = () => box.querySelectorAll('.bar-fill').forEach(f => { f.style.width = f.dataset.w + '%'; });
  if (!('IntersectionObserver' in window)) return go();
  const io = new IntersectionObserver(es => { if (es.some(e => e.isIntersecting)) { go(); io.disconnect(); } }, { threshold: 0.3 });
  io.observe(box);
}

function table(id, head, rows) {
  const t = $(id);
  const thead = el('thead'), tr = el('tr');
  head.forEach(h => tr.append(el('th', '', h)));
  thead.append(tr);
  const tbody = el('tbody');
  for (const row of rows) {
    const r = el('tr');
    row.cells.forEach((c, i) => {
      const td = el('td', `${i > 0 && row.num ? 'num' : ''}${row.vibe ? ' vibe' : ''}`.trim());
      if (c instanceof Node) td.append(c); else td.textContent = c;
      r.append(td);
    });
    tbody.append(r);
  }
  t.replaceChildren(thead, tbody);
}

function nameCell(r) {
  const d = el('div');
  const a = el('a', '', r.name);
  a.href = r.url;
  d.append(a, el('div', 'faint mono', r.status === 'measured' ? r.version : 'pending'));
  return d;
}

async function main() {
  let data;
  try {
    data = await (await fetch('data/benchmarks.json', { cache: 'no-cache' })).json();
  } catch {
    $('#status').append(el('div', 'callout', 'The benchmark data could not be loaded.'));
    return;
  }
  const rs = data.renderers;
  const measured = rs.filter(r => r.status === 'measured');
  const vibe = measured.find(r => r.id === 'vibemap');

  const pending = rs.filter(r => r.status !== 'measured');
  if (pending.length) {
    const c = el('div', 'callout');
    c.append(el('strong', '', measured.length ? 'Some results are still being recorded. ' : 'Results are being recorded. '));
    const names = pending.map(r => r.name);
    const list = names.length > 1 ? `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}` : names[0];
    c.append(document.createTextNode(`${list} ${pending.length === 1 ? 'has' : 'have'} not been measured yet. `
      + 'This page shows only measured runs, and the method below is how they are done.'));
    $('#status').append(c);
  }

  if (measured.length) {
    $('#speed').hidden = false;
    const g = $('#gauges');
    for (const r of rs) g.append(gauge(r, r.id === 'vibemap', vibe));
    animateGauges();

    $('#time').hidden = false;
    bars(measured);

    $('#impact').hidden = false;
    table('#impact-table',
      ['Renderer', 'Median tick', 'Worst 95th pct tick', 'Worst tick', 'Server memory', 'Daemon memory', 'CPU time', 'Output'],
      measured.map(r => ({
        vibe: r.id === 'vibemap', num: true,
        cells: [nameCell(r),
          r.tick_median_ms != null ? `${r.tick_median_ms} ms` : 'n/a',
          r.tick_p95_ms != null ? `${r.tick_p95_ms} ms` : 'n/a',
          r.tick_max_ms != null ? `${r.tick_max_ms} ms` : 'n/a',
          r.jvm_peak_mb ? fmtMB(r.jvm_peak_mb) : 'n/a',
          r.daemon_peak_mb ? fmtMB(r.daemon_peak_mb) : 'none',
          r.cpu_seconds != null ? `${fmtInt(r.cpu_seconds)} s` : 'n/a',
          r.output_mb ? fmtMB(r.output_mb) : 'n/a'],
      })));
  }

  table('#work-table', ['Renderer', 'What it renders (default settings)', 'Where it runs', 'Render threads'],
    rs.map(r => ({ vibe: r.id === 'vibemap', cells: [nameCell(r), r.produces, r.where, r.threads] })));

  const facts = $('#facts');
  const add = (k, v) => { facts.append(el('dt', '', k), el('dd', '', v)); };
  add('World', `${data.world.description}: ${fmtInt(data.world.chunks)} chunks in ${data.world.regions} region files, ${data.world.size}`);
  add('Server', data.server);
  if (data.machine) {
    add('CPU', `${data.machine.cpu} (${data.machine.physical_cores} cores, ${data.machine.logical_cores} threads)`);
    add('Memory', `${data.machine.ram_gb} GB; server JVM -Xms4G -Xmx4G`);
    add('System', data.machine.os);
  }
  const dates = [...new Set(measured.map(r => r.recorded))];
  add('Recorded', dates.length ? dates.join(', ') : 'not yet');
}

main();
