// VibeMAP website: theme switch, scroll reveals, the hero map, and the home-page speed summary.

const THEME_KEY = 'vibemap.site.theme';
const SUN = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><circle cx="12" cy="12" r="4"/><path d="M12 2.5v2.2M12 19.3v2.2M2.5 12h2.2M19.3 12h2.2M5.3 5.3l1.6 1.6M17.1 17.1l1.6 1.6M5.3 18.7l1.6-1.6M17.1 6.9l1.6-1.6"/></svg>';
const MOON = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M19.5 14.6A8 8 0 1 1 9.4 4.5a6.4 6.4 0 0 0 10.1 10.1z"/></svg>';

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

function initReveal() {
  const els = document.querySelectorAll('.reveal');
  if (!('IntersectionObserver' in window)) { els.forEach(e => e.classList.add('in')); return; }
  const io = new IntersectionObserver(entries => {
    for (const e of entries) if (e.isIntersecting) { e.target.classList.add('in'); io.unobserve(e.target); }
  }, { rootMargin: '0px 0px -8% 0px' });
  els.forEach(e => io.observe(e));
}

// ---- hero map: a deterministic little top-down world (value noise), one canvas pixel per block ----
function rng(seed) {
  return () => { seed |= 0; seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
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
    // a river winding across the map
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

// ---- home-page speed summary, only from measured results ----
async function speedTeaser() {
  const el = document.getElementById('speed-teaser');
  if (!el) return;
  let data;
  try { data = await (await fetch('data/benchmarks.json', { cache: 'no-cache' })).json(); } catch { return; }
  const vibe = data.renderers.find(r => r.id === 'vibemap');
  if (!vibe || vibe.status !== 'measured') return;
  const others = data.renderers.filter(r => r.id !== 'vibemap' && r.status === 'measured');
  const fmt = s => s < 60 ? `${s.toFixed(1)} s` : `${Math.floor(s / 60)} min ${String(Math.round(s % 60)).padStart(2, '0')} s`;
  const p = document.createElement('p');
  p.className = 'lead';
  p.textContent = `${vibe.version} renders a ${data.world.chunks.toLocaleString('en')}-chunk world in ${fmt(vibe.median_seconds)}`
    + (others.length ? `; ${others.map(o => `${o.version} took ${fmt(o.median_seconds)}`).join(', ')}.` : '.');
  const small = document.createElement('p');
  small.className = 'faint';
  small.textContent = `Recorded ${vibe.recorded} on one machine with each renderer's default settings. Method and caveats on the benchmarks page.`;
  el.prepend(p, small);
}

// ---- live embedded demo inside the hero card (falls back to the canvas when /demo/ isn't served) ----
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

initTheme();
initReveal();
drawHeroMap();
initHeroEmbed();
speedTeaser();
