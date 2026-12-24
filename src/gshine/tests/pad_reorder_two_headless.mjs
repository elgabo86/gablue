// Preuve TK-58 (sans jeu) : réordonnancement avec DEUX manettes identiques,
// flèche et glisser-déposer, roster serveur réordonné, persistance.
import { createRequire } from 'node:module';
import path from 'node:path';
const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');
const base = process.env.TEST_BASE;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(c, m) { console.log((c ? 'OK   ' : 'FAIL ') + m); if (!c) failures.push(m); }
const browser = await chromium.launch({ headless: true, args: ['--no-sandbox', '--disable-dev-shm-usage'] });
const out = { failures, steps: {} };
const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
await ctx.addInitScript(() => {
  window.__fakeGamepads = [0, 1].map((i) => ({
    index: i, id: '054c-09cc-Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: 09cc)',
    connected: true, mapping: 'standard', axes: [0, 0, 0, 0],
    buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })),
    vibrationActuator: { playEffect: () => Promise.resolve('complete'), reset: () => Promise.resolve('complete') },
  }));
  navigator.getGamepads = () => window.__fakeGamepads;
});
const page = await ctx.newPage();
const errs = []; page.on('pageerror', (e) => errs.push(e.message));
const order = () => page.evaluate(() => window.__gshinePadUiState().order.slice());
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshinePadUiState && window.__gshineState, null, { timeout: 15000 });
  await page.click('#settingsSubmenuBtn');
  await page.click('#connectBtn');
  await page.waitForFunction(() => window.__gshineChatState && window.__gshineChatState().id && window.__gshinePadUiState().order.length === 2, null, { timeout: 12000 });
  await sleep(300);
  out.steps.initial = await order();
  check(JSON.stringify(out.steps.initial) === '[0,1]', 'deux manettes ordre initial [0,1] : ' + JSON.stringify(out.steps.initial));
  await page.click('.pad-row[data-index="1"] .pad-up');
  await sleep(150);
  out.steps.afterArrow = await order();
  check(JSON.stringify(out.steps.afterArrow) === '[1,0]', 'flèche ↑ réordonne deux manettes : ' + JSON.stringify(out.steps.afterArrow));
  await page.waitForFunction(() => { const r = window.__gshinePadUiState().roster || []; return r.length === 2 && r.some((e) => e.key.endsWith('#2') && e.slot === 1); }, null, { timeout: 6000 });
  out.steps.roster = await page.evaluate(() => window.__gshinePadUiState().roster.map((r) => ({ slot: r.slot, key: r.key })));
  check(out.steps.roster.every((r) => r.slot <= 2) && out.steps.roster[0].key === 'wireless-controller-kl0ue5#2', 'roster serveur réordonné : ' + JSON.stringify(out.steps.roster));
  await sleep(700);
  out.steps.afterSync = await order();
  check(JSON.stringify(out.steps.afterSync) === '[1,0]', 'ordre conservé après cycle poll/sync 500 ms : ' + JSON.stringify(out.steps.afterSync));
  const src = await page.locator('.pad-handle[data-index="0"]').boundingBox();
  const dst = await page.locator('.pad-row[data-index="1"]').boundingBox();
  await page.mouse.move(src.x + src.width / 2, src.y + src.height / 2);
  await page.mouse.down();
  await page.mouse.move(src.x + 3, src.y + 3, { steps: 2 });
  await page.mouse.move(dst.x + dst.width / 2, dst.y + dst.height * 0.18, { steps: 10 });
  out.steps.duringDrag = await page.evaluate(() => window.__gshinePadDragState());
  await page.mouse.up();
  await sleep(400);
  out.steps.afterDrag = await order();
  check(JSON.stringify(out.steps.afterDrag) === '[0,1]', 'glisser-déposer réordonne deux manettes : ' + JSON.stringify(out.steps.afterDrag));
  out.steps.stored = await page.evaluate(() => localStorage.getItem('gshine.padOrder'));
  check((out.steps.stored || '').includes('#1') && out.steps.stored.includes('#2'), 'ordre persisté localStorage : ' + out.steps.stored);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshinePadUiState && window.__gshinePadUiState().order.length === 2, null, { timeout: 15000 });
  await sleep(300);
  out.steps.reloaded = await order();
  check(JSON.stringify(out.steps.reloaded) === '[0,1]', 'ordre conservé au rechargement : ' + JSON.stringify(out.steps.reloaded));
  check(errs.length === 0, 'aucune pageerror : ' + JSON.stringify(errs));
  console.log('PAD_REORDER_TWO_JSON ' + JSON.stringify(out));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e); failures.push('exception');
  console.log('PAD_REORDER_TWO_JSON ' + JSON.stringify(out));
  console.error(out.error);
} finally { try { await ctx.close(); } catch (_) {} try { await browser.close(); } catch (_) {} }
if (failures.length) process.exit(1);
