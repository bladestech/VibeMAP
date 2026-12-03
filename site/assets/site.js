// VibeMAP website: theme switch, floating header, scroll reveals, card spotlight,
// hero live embed, and proportional-speed measured benchmark bars.

const THEME_KEY = 'vibemap.site.theme';
const SUN = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><circle cx="12" cy="12" r="4"/><path d="M12 2.5v2.2M12 19.3v2.2M2.5 12h2.2M19.3 12h2.2M5.3 5.3l1.6 1.6M17.1 17.1l1.6 1.6M5.3 18.7l1.6-1.6M17.1 6.9l1.6-1.6"/></svg>';
const MOON = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M19.5 14.6A8 8 0 1 1 9.4 4.5a6.4 6.4 0 0 0 10.1 10.1z"/></svg>';
const CHECK_SVG = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12.5 9.5 17 19 7.5"/></svg>';
const COPY_SVG = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>';
const TIP_FLAME_SVG = `<svg class="sr-flame" viewBox="0 0 118 36" aria-hidden="true">
  <defs>
    <radialGradient id="vm-fl-halo" cx="88%" cy="50%" r="26%">
      <stop offset="0%" stop-color="#ffeab0" stop-opacity="0.45"/>
      <stop offset="48%" stop-color="#ff9b30" stop-opacity="0.2"/>
      <stop offset="100%" stop-color="#ff5a1c" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="vm-fl-outer" x1="100%" y1="50%" x2="0%" y2="50%">
      <stop offset="0%" stop-color="#ffbc47" stop-opacity="0.72"/>
      <stop offset="44%" stop-color="#ff7426" stop-opacity="0.58"/>
      <stop offset="78%" stop-color="#e04318" stop-opacity="0.3"/>
      <stop offset="100%" stop-color="#c9290c" stop-opacity="0"/>
    </linearGradient>
    <linearGradient id="vm-fl-mid" x1="100%" y1="50%" x2="0%" y2="50%">
      <stop offset="0%" stop-color="#ffedb0" stop-opacity="0.82"/>
      <stop offset="52%" stop-color="#ffb032" stop-opacity="0.65"/>
      <stop offset="100%" stop-color="#ff661c" stop-opacity="0"/>
    </linearGradient>
    <linearGradient id="vm-fl-core" x1="100%" y1="50%" x2="0%" y2="50%">
      <stop offset="0%" stop-color="#fff8dc" stop-opacity="0.88"/>
      <stop offset="58%" stop-color="#ffe799" stop-opacity="0.68"/>
      <stop offset="100%" stop-color="#ffc145" stop-opacity="0"/>
    </linearGradient>
  </defs>
  <ellipse cx="102" cy="18" rx="16" ry="14" fill="url(#vm-fl-halo)"/>
  <path class="fl-wisp" fill="url(#vm-fl-outer)" d="M98,10 C82,4 66,11 46,6 C34,3 22,8 8,5 C24,11 36,12 52,14 C36,16 20,17 4,18 C22,20 38,21 54,23 C36,26 24,27 10,31 C28,29 44,27 64,29 C79,30 88,26 100,25 C108,24 112,21 112,18 C112,14 107,11 98,10 Z"/>
  <path class="fl-outer" fill="url(#vm-fl-outer)" d="M104,9 C90,5 76,10 60,7 C48,5 36,11 22,11 C38,14 48,14 58,17 C42,18 30,20 18,22 C35,23 50,24 64,27 C78,30 92,27 104,26 C111,25 113,22 113,18 C113,14 110,11 104,9 Z"/>
  <path class="fl-mid" fill="url(#vm-fl-mid)" d="M105,11 C93,8 82,12 68,11 C57,10 47,14 38,15 C51,17 58,17 66,18 C55,19 46,21 36,22 C50,23 64,23 76,25 C88,26 98,25 106,24 C111,23 113,21 113,18 C113,15 110,12 105,11 Z"/>
  <path class="fl-core" fill="url(#vm-fl-core)" d="M107,13 C98,12 88,15 76,15 C68,15 62,17 56,18 C64,19 72,21 82,21 C92,21 100,23 107,22 C111,22 113,20 113,18 C113,16 111,14 107,13 Z"/>
</svg>`;

const REDUCED_MOTION = matchMedia('(prefers-reduced-motion: reduce)').matches;
const fmtInt = n => Math.round(n).toLocaleString('en');

function currentTheme() {
  const set = document.documentElement.dataset.theme;
  if (set === 'light' || set === 'dark') return set;
  return matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
}

function initTheme() {
  const btn = document.querySelector('.theme-btn');
  if (!btn) return;
  const paint = () => { btn.innerHTML = currentTheme() === 'dark' ? SUN : MOON; };
  paint();
  btn.addEventListener('click', () => {
    const next = currentTheme() === 'dark' ? 'light' : 'dark';
    document.documentElement.dataset.theme = next;
    try { localStorage.setItem(THEME_KEY, next); } catch { /* storage blocked */ }
    paint();
  });
}

function initHeaderScroll() {
  const head = document.querySelector('.site-head');
  if (!head) return;
  const sync = () => head.classList.toggle('scrolled', window.scrollY > 12);
  sync();
  window.addEventListener('scroll', sync, { passive: true });
}

function initReveal() {
  const els = document.querySelectorAll('.reveal');
  if (REDUCED_MOTION || !('IntersectionObserver' in window)) {
    els.forEach(e => e.classList.add('in'));
    return;
  }
  const io = new IntersectionObserver(entries => {
    for (const e of entries) {
      if (e.isIntersecting) {
        e.target.classList.add('in');
        io.unobserve(e.target);
      }
    }
  }, { rootMargin: '0px 0px 80px 0px', threshold: 0.01 });
  els.forEach(e => io.observe(e));
}

function initCardSpotlight() {
  if (REDUCED_MOTION || !matchMedia('(hover: hover)').matches) return;
  document.addEventListener('pointermove', e => {
    const card = e.target.closest?.('.card');
    if (!card) return;
    const rect = card.getBoundingClientRect();
    card.style.setProperty('--mx', `${(e.clientX - rect.left).toFixed(1)}px`);
    card.style.setProperty('--my', `${(e.clientY - rect.top).toFixed(1)}px`);
  }, { passive: true });
}

function initCopyButtons() {
  document.querySelectorAll('[data-copy-target]').forEach(btn => {
    btn.addEventListener('click', async () => {
      const target = document.getElementById(btn.dataset.copyTarget);
      if (!target) return;
      try {
        await navigator.clipboard.writeText(target.textContent || '');
        btn.classList.add('copied');
        btn.innerHTML = `${CHECK_SVG}<span>Copied</span>`;
        setTimeout(() => {
          btn.classList.remove('copied');
          btn.innerHTML = `${COPY_SVG}<span>Copy</span>`;
        }, 1800);
      } catch { /* clipboard unavailable */ }
    });
  });
}

// ---- hero map: deterministic fallback canvas when /demo/ isn't served ----
function rng(seed) {
  return () => {
    seed |= 0;
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
function noise2(w, h, cell, seed) {
  const r = rng(seed), gw = Math.ceil(w / cell) + 2, gh = Math.ceil(h / cell) + 2;
  const g = Array.from({ length: gw * gh }, r);
  const s = t => t * t * (3 - 2 * t);
  return (x, y) => {
    const gx = x / cell, gy = y / cell, x0 = Math.floor(gx), y0 = Math.floor(gy), fx = s(gx - x0), fy = s(gy - y0);
    const v = (i, j) => g[(y0 + j) * gw + (x0 + i)];
    return (v(0, 0) * (1 - fx) + v(1, 0) * fx) * (1 - fy) + (v(0, 1) * (1 - fx) + v(1, 1) * fx) * fy;
  };
}
function drawHeroMap() {
  const cv = document.getElementById('hero-map');
  if (!cv) return;
  const w = cv.width, h = cv.height, ctx = cv.getContext('2d');
  const n1 = noise2(w, h, 18, 7), n2 = noise2(w, h, 7, 11), n3 = noise2(w, h, 3, 19), r = rng(5);
  const img = ctx.createImageData(w, h);
  const height = new Float32Array(w * h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    let e = n1(x, y) * 0.62 + n2(x, y) * 0.28 + n3(x, y) * 0.1;
    const river = Math.abs(y - (h * 0.58 + Math.sin(x / 9) * 6 + Math.sin(x / 4.3) * 1.5));
    if (river < 1.6) e = Math.min(e, 0.3);
    height[y * w + x] = e;
  }
  const put = (i, c, k) => { img.data[i] = c[0] * k; img.data[i + 1] = c[1] * k; img.data[i + 2] = c[2] * k; img.data[i + 3] = 255; };
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const i = (y * w + x) * 4, e = height[y * w + x];
    const north = y > 0 ? height[(y - 1) * w + x] : e;
    const shade = e > north + 0.004 ? 1.1 : e < north - 0.004 ? 0.86 : 1;
    const jitter = 0.94 + r() * 0.1;
    let c;
    if (e < 0.33) { const d = Math.min(1, (0.33 - e) * 6); c = [46 - d * 20, 94 - d * 30, 196 - d * 40]; put(i, c, jitter); continue; }
    else if (e < 0.36) c = [214, 199, 140];
    else if (e < 0.6) c = n3(x * 3, y * 3) > 0.62 ? [62, 112, 44] : [104, 168, 66];
    else if (e < 0.7) c = [56, 104, 42];
    else c = [128, 128, 124];
    put(i, c, shade * jitter);
  }
  ctx.putImageData(img, 0, 0);
}

// ---- live embedded demo inside the hero card ----
async function initHeroEmbed() {
  const box = document.querySelector('.hero-visual');
  if (!box || location.protocol === 'file:') return;
  const src = box.dataset.embedSrc;
  if (!src) return;
  try {
    const base = src.split('?')[0].replace(/\/?$/, '/');
    const probe = await fetch(`${base}index.html`, { method: 'HEAD' });
    if (!probe.ok) return;
  } catch { return; }
  const frame = document.createElement('iframe');
  frame.className = 'hero-embed';
  frame.src = src;
  frame.title = 'Interactive VibeMAP demo';
  frame.loading = 'eager';
  frame.addEventListener('load', () => box.classList.add('embed-live'), { once: true });
  box.appendChild(frame);
}

// ============================================================
// Proportional-speed measured benchmark bars (flame tip on VibeMAP)
// ============================================================
async function initSpeedRace() {
  const card = document.getElementById('speed-race');
  const rowsEl = document.getElementById('sr-rows');
  const replayBtn = document.getElementById('speed-replay');
  const footnote = document.getElementById('sr-footnote');
  if (!card || !rowsEl) return;

  let data;
  try {
    data = await (await fetch('data/benchmarks.json', { cache: 'no-cache' })).json();
  } catch {
    rowsEl.innerHTML = '<p class="dim" style="margin:0">Benchmark data could not be loaded. See <a href="benchmarks.html">benchmarks.html</a>.</p>';
    return;
  }

  const measured = (data.renderers || []).filter(r => r.status === 'measured' && r.median_seconds > 0);
  const pending = (data.renderers || []).filter(r => r.status !== 'measured');
  if (!measured.length) return;

  measured.sort((a, b) => a.median_seconds - b.median_seconds);
  const vibe = measured.find(r => r.id === 'vibemap') || measured[0];

  const heroCps = document.getElementById('hero-cps');
  if (heroCps && vibe?.chunks_per_second) heroCps.textContent = fmtInt(vibe.chunks_per_second);

  const fmtSec = s => `${s.toFixed(s < 10 ? 2 : 1)} s`;

  rowsEl.innerHTML = '';
  const items = measured.map(r => {
    const isVibe = r.id === 'vibemap';
    const row = document.createElement('div');
    row.className = `sr-row${isVibe ? ' is-vibe' : ''}`;

    const head = document.createElement('div');
    head.className = 'sr-head';

    const left = document.createElement('div');
    left.className = 'sr-left';
    const name = document.createElement('span');
    name.className = 'sr-name';
    name.textContent = r.name;
    const ver = document.createElement('span');
    ver.className = 'sr-ver';
    ver.textContent = `${r.version} · ${r.recorded}`;
    left.append(name, ver);

    const right = document.createElement('div');
    right.className = 'sr-right';
    const timeEl = document.createElement('span');
    timeEl.className = 'sr-time';
    timeEl.textContent = fmtSec(r.median_seconds);
    const tagEl = document.createElement('span');
    tagEl.className = 'sr-tag';
    if (isVibe) {
      tagEl.textContent = `${fmtInt(r.chunks_per_second)} chunks/s`;
    } else {
      const x = r.median_seconds / vibe.median_seconds;
      tagEl.textContent = `${x.toFixed(1)}× slower · ${fmtInt(r.chunks_per_second)} ch/s`;
    }
    right.append(timeEl, tagEl);
    head.append(left, right);

    const track = document.createElement('div');
    track.className = 'sr-track';
    const bar = document.createElement('div');
    const kind = isVibe ? 'is-vibe' : (r.id === 'squaremap' ? 'other-squaremap' : r.id === 'pl3xmap' ? 'other-pl3xmap' : 'other-default');
    bar.className = `sr-bar ${kind}`;
    if (isVibe) bar.innerHTML = TIP_FLAME_SVG;
    track.appendChild(bar);

    row.append(head, track);
    rowsEl.appendChild(row);
    return { r, isVibe, bar, timeEl };
  });

  if (footnote) {
    const chunks = fmtInt(data.world?.chunks || 50176);
    const pendingNote = pending.length ? ` · ${pending.map(p => p.name).join(', ')} pending` : '';
    footnote.textContent = `Measured median of 3 runs on a ${chunks}-chunk world (${data.server}, ${data.machine?.cpu || 'single machine'}, recorded ${vibe.recorded})${pendingNote}.`;
  }

  const maxSec = Math.max(...measured.map(r => r.median_seconds));
  // Scale animation so slowest takes ~6.5 s while every bar fills strictly proportional to its measured speed
  const timeScale = Math.min(0.6, 6.5 / maxSec);
  let raf = 0;

  function showFinished() {
    if (raf) { cancelAnimationFrame(raf); raf = 0; }
    for (const it of items) {
      it.bar.style.width = '100%';
      it.timeEl.textContent = fmtSec(it.r.median_seconds);
      if (it.isVibe) { it.bar.classList.add('lit', 'done'); }
    }
  }

  function play() {
    if (REDUCED_MOTION) { showFinished(); return; }
    if (raf) cancelAnimationFrame(raf);
    for (const it of items) {
      it.bar.style.width = '0%';
      it.timeEl.textContent = '0.00 s';
      if (it.isVibe) { it.bar.classList.add('lit'); it.bar.classList.remove('done'); }
    }
    const t0 = performance.now();
    function tick(now) {
      const simSec = ((now - t0) / 1000) / timeScale;
      let allDone = true;
      for (const it of items) {
        const dur = it.r.median_seconds;
        const frac = Math.min(1, simSec / dur);
        it.bar.style.width = `${(frac * 100).toFixed(2)}%`;
        it.timeEl.textContent = fmtSec(Math.min(dur, simSec));
        if (frac >= 1 && it.isVibe) it.bar.classList.add('done');
        if (frac < 1) allDone = false;
      }
      if (!allDone) {
        raf = requestAnimationFrame(tick);
      } else {
        raf = 0;
      }
    }
    raf = requestAnimationFrame(tick);
  }

  replayBtn?.addEventListener('click', play);

  if (REDUCED_MOTION || !('IntersectionObserver' in window)) {
    showFinished();
  } else {
    const io = new IntersectionObserver(entries => {
      if (entries[0].isIntersecting) {
        play();
        io.disconnect();
      }
    }, { threshold: 0.2 });
    io.observe(card);
  }
}

initTheme();
initHeaderScroll();
initReveal();
initCardSpotlight();
initCopyButtons();
drawHeroMap();
initHeroEmbed();
initSpeedRace();
