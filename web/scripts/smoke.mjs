// Runtime smoke test: drives the built app in headless Chromium and screenshots
// every major flow. Run: node web/scripts/smoke.mjs  (needs `vite preview` on :4173)
import { chromium } from 'playwright';
import { mkdirSync } from 'node:fs';

mkdirSync('web/shots', { recursive: true });
const base = 'http://127.0.0.1:4173/';
const errors = [];
const checks = {};

const browser = await chromium.launch({ args: ['--enable-unsafe-swiftshader'] });
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
page.on('console', m => { if (m.type() === 'error') errors.push('console: ' + m.text()); });
page.on('pageerror', e => errors.push('pageerror: ' + e.message));

await page.goto(base + '?mock', { waitUntil: 'load' });
await page.waitForTimeout(4000);
await page.screenshot({ path: 'web/shots/01-desktop.png' });

checks.navbar = await page.locator('.navbar').count();
checks.widgets = await page.locator('.widget').count();
checks.playerMarkers = await page.locator('.player-marker').count();
checks.conn = await page.locator('.conn-text').textContent();
checks.canvas = await page.evaluate(() => {
  const c = document.getElementById('tiles');
  return { w: c.width, h: c.height };
});
checks.splashGone = await page.locator('.splash').count();

// wheel zoom in
await page.mouse.move(720, 450);
await page.mouse.wheel(0, -700);
await page.waitForTimeout(1000);
await page.screenshot({ path: 'web/shots/02-zoomed.png' });
checks.zoomHash = await page.evaluate(() => location.hash);

// drag pan with momentum
await page.mouse.move(720, 450);
await page.mouse.down();
await page.mouse.move(500, 360, { steps: 14 });
await page.mouse.up();
await page.waitForTimeout(1300);

// home → click spawn marker → popup
await page.keyboard.press('Home');
await page.waitForTimeout(1600);
await page.mouse.click(720, 450);
await page.waitForTimeout(600);
checks.popup = await page.locator('.popup').count();
checks.popupText = (await page.locator('.popup-content').textContent().catch(() => ''))?.slice(0, 60);
await page.screenshot({ path: 'web/shots/03-popup.png' });
await page.keyboard.press('Escape');
await page.waitForTimeout(300);
checks.popupClosed = await page.locator('.popup').count();

// layers panel: tree, toggle, search
await page.click('.nav-layers');
await page.waitForTimeout(700);
checks.treeRows = await page.locator('.tree-row').count();
await page.screenshot({ path: 'web/shots/04-layers.png' });
await page.locator('.tri').first().click();
await page.waitForTimeout(500);
await page.screenshot({ path: 'web/shots/05-toggled.png' });
await page.locator('.tri').first().click();
await page.fill('.search-input', 'town');
await page.waitForTimeout(500);
checks.searchRows = await page.locator('.tree-row').count();
await page.screenshot({ path: 'web/shots/06-search.png' });
await page.fill('.search-input', '');
await page.waitForTimeout(300);
await page.click('.panel-close');
await page.waitForTimeout(400);

// players panel + follow
await page.click('.nav-players');
await page.waitForTimeout(600);
checks.playerRows = await page.locator('.player-row').count();
await page.locator('.player-row').first().click();
await page.waitForTimeout(2000);
checks.following = await page.locator('.player-marker.following').count();
await page.screenshot({ path: 'web/shots/07-follow.png' });
// drag cancels follow
await page.mouse.move(720, 450);
await page.mouse.down();
await page.mouse.move(640, 420, { steps: 8 });
await page.mouse.up();
await page.waitForTimeout(700);
checks.followStopped = await page.locator('.player-marker.following').count();
await page.click('.panel-close');
await page.waitForTimeout(300);

// world switch → nether
await page.click('.world-btn');
await page.waitForTimeout(400);
await page.screenshot({ path: 'web/shots/08-worldmenu.png' });
await page.locator('.world-item').nth(1).click();
await page.waitForTimeout(3000);
checks.worldName = await page.locator('.world-name').textContent();
await page.screenshot({ path: 'web/shots/09-nether.png' });

// theme cycle → light
await page.click('.nav-theme');
await page.waitForTimeout(900);
checks.theme = await page.evaluate(() => document.documentElement.dataset.theme);
await page.screenshot({ path: 'web/shots/10-light.png' });

// back to overworld, deep zoom for pixel-crisp magnification
await page.click('.world-btn');
await page.waitForTimeout(300);
await page.locator('.world-item').nth(0).click();
await page.waitForTimeout(2500);
await page.mouse.move(720, 450);
for (let i = 0; i < 6; i++) { await page.mouse.wheel(0, -400); await page.waitForTimeout(250); }
await page.waitForTimeout(1200);
await page.screenshot({ path: 'web/shots/11-deepzoom.png' });

// mobile
const mob = await browser.newPage({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
mob.on('pageerror', e => errors.push('mobile pageerror: ' + e.message));
mob.on('console', m => { if (m.type() === 'error') errors.push('mobile console: ' + m.text()); });
await mob.goto(base + '?mock', { waitUntil: 'load' });
await mob.waitForTimeout(4000);
await mob.screenshot({ path: 'web/shots/12-mobile.png' });
await mob.click('.nav-layers');
await mob.waitForTimeout(700);
await mob.screenshot({ path: 'web/shots/13-mobile-layers.png' });
checks.mobileWidgets = await mob.locator('.widget').count();

console.log(JSON.stringify({ checks, errors }, null, 2));
await browser.close();