// Verifies world-anchored widget positioning (CSS translate + viewport clamping).
// Run: node web/scripts/widgetcheck.mjs  (needs `vite preview` on :4173)
import { chromium } from 'playwright';
import { mkdirSync } from 'node:fs';

mkdirSync('web/shots', { recursive: true });

const browser = await chromium.launch({ args: ['--enable-unsafe-swiftshader'] });
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
await page.goto('http://127.0.0.1:4173/#world;0;0;-1.35', { waitUntil: 'load' });
await page.waitForTimeout(3500);

const rect = () => page.evaluate(() => {
  const el = document.querySelector('section.widget[aria-label="Spawnhold"]');
  if (!el) return null;
  const r = el.getBoundingClientRect();
  return { x: r.x, y: r.y, width: r.width, height: r.height };
});

const desktop = await rect();
await page.screenshot({ path: 'web/shots/14-widget-anchor.png' });

await page.setViewportSize({ width: 390, height: 844 });
await page.waitForTimeout(800);
const mobile = await rect();

console.log(JSON.stringify({ desktop, mobile }, null, 2));
await browser.close();