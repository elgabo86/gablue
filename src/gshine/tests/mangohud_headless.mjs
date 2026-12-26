// Client Playwright de la preuve TK-16 : MangoHud préchargé masqué par défaut
// (no_display=1), visible à chaud pendant la partie via Shift_R+F12 (XTest)
// sans relancer le jeu, puis masqué de nouveau.
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.MANGOHUD_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function status() {
  const r = await fetch(base + '/api/status');
  return r.json();
}

async function captureVideoFrame(page, file) {
  const dataUrl = await page.evaluate(() => {
    const c = document.getElementById('wsCanvas');
    return c.toDataURL('image/png');
  });
  fs.writeFileSync(file, Buffer.from(dataUrl.split(',')[1], 'base64'));
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));
await page.addInitScript(() => {
  window.__launchLog = [];
  const OrigWS = window.WebSocket;
  window.WebSocket = class extends OrigWS {
    send(data) {
      try {
        const m = JSON.parse(data);
        if (m && m.t === 'launch') window.__launchLog.push(m);
      } catch (_) {}
      return super.send(data);
    }
  };
});

const out = { pageErrors, shots: {}, steps: {} };
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshineGames && window.__gshineSettings && window.__gshineVideoUi,
    null,
    { timeout: 15000 }
  );
  await page.waitForFunction(
    () => window.__gshineGames().total === 1 && document.querySelectorAll('.game-row').length === 1,
    null,
    { timeout: 15000 }
  );
  await sleep(200);
  out.steps.initial = await page.evaluate(() => ({
    checked: document.getElementById('mangoHudToggle').checked,
    settings: window.__gshineSettings(),
  }));
  out.status0 = await status();

  await page.locator('.game-row').first().click();
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  await page.waitForFunction(
    () => {
      const v = window.__gshineVideoUi();
      return v.state === 'playing' && v.overlayHidden === true && (v.frames || 0) > 5;
    },
    null,
    { timeout: 30000 }
  );
  await sleep(700);
  out.steps.off = await page.evaluate(() => window.__gshineVideoUi());
  out.statusOff = await status();
  out.shots.off = path.join(shotDir, 'tk16-off.png');
  await captureVideoFrame(page, out.shots.off);

  // Activer MangoHud PENDANT la partie : bascule à chaud sans relance.
  await page.evaluate(() => { const b = document.getElementById('settingsSubmenuBtn'); if (b && b.getAttribute('aria-expanded') === 'false') b.click(); });
  await sleep(120);
  await page.click('#mangoHudToggle');
  out.steps.toggled = await page.evaluate(() => ({
    checked: document.getElementById('mangoHudToggle').checked,
    settings: window.__gshineSettings(),
  }));
  await page.waitForFunction(
    async () => {
      const r = await fetch('/api/status', { cache: 'no-store' });
      const s = await r.json();
      return s.active_settings && s.active_settings.mangohud === true && s.pending_restart === false;
    },
    null,
    { timeout: 8000 }
  );
  await sleep(900);
  out.steps.on = await page.evaluate(() => window.__gshineVideoUi());
  out.statusOn = await status();
  out.shots.on = path.join(shotDir, 'tk16-on.png');
  await captureVideoFrame(page, out.shots.on);

  // Masquer de nouveau à chaud.
  await page.click('#mangoHudToggle');
  await page.waitForFunction(
    async () => {
      const r = await fetch('/api/status', { cache: 'no-store' });
      const s = await r.json();
      return s.active_settings && s.active_settings.mangohud === false && s.pending_restart === false;
    },
    null,
    { timeout: 8000 }
  );
  await sleep(900);
  out.steps.off2 = await page.evaluate(() => window.__gshineVideoUi());
  out.statusOff2 = await status();
  out.shots.off2 = path.join(shotDir, 'tk16-off2.png');
  await captureVideoFrame(page, out.shots.off2);

  out.launchLog = await page.evaluate(() => window.__launchLog);
  await page.click('#stopBtn');
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      return l.currentGame === null && l.launchDisabled === false;
    },
    null,
    { timeout: 15000 }
  );
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { await browser.close(); } catch (_) {}
}
console.log('MANGOHUD_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
