// Client Playwright : à l'arrivée sur la page, si un jeu tourne déjà, le
// stream WS+WebCodecs se connecte tout seul sans clic sur Démarrer.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.AUTOCONNECT_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const pageErrors = [];
const out = { pageErrors, shots: {}, steps: {} };
let ctx = null;
try {
  ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => pageErrors.push(e.message));
  await page.addInitScript(() => {
    window.__wsCount = 0;
    const OrigWS = window.WebSocket;
    window.WebSocket = class extends OrigWS {
      constructor(...args) {
        super(...args);
        // La page ouvre une WS audio dédiée (?audio=1) : seul le canal
        // principal compte comme connexion de session.
        if (!/[?&]audio=1(?:&|$)/.test(String(args[0] || ''))) window.__wsCount += 1;
      }
    };
  });
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  // Aucun clic : le jeu tourne déjà, la page doit se connecter seule.
  await page.waitForFunction(
    () => {
      const v = window.__gshineVideoUi && window.__gshineVideoUi();
      return v && v.state === 'playing' && v.overlayHidden === true && (v.frames || 0) > 3;
    },
    null,
    { timeout: 30000 }
  );
  await sleep(250);
  out.steps.auto = await page.evaluate(() => ({
    video: window.__gshineVideoUi(),
    launch: window.__gshineLaunchUi(),
    wsCount: window.__wsCount,
    connectDisabled: document.getElementById('connectBtn')
      ? document.getElementById('connectBtn').disabled
      : null,
    statusText: document.getElementById('status') ? document.getElementById('status').textContent : '',
  }));
  out.steps.status = await (await fetch(base + '/api/status')).json();
  await page.screenshot({ path: path.join(shotDir, 'autoconnect.png') });
  out.shots.auto = path.join(shotDir, 'autoconnect.png');
  await page.waitForFunction(
    () => (window.__gshineVideoUi().frames || 0) > 8,
    null,
    { timeout: 10000 }
  );
  out.steps.later = await page.evaluate(() => window.__gshineVideoUi());
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { if (ctx) await ctx.close(); } catch (_) {}
  try { await browser.close(); } catch (_) {}
}
console.log('AUTOCONNECT_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
