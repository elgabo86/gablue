// Client Playwright de la preuve TK-22 : résolution unique (jeu + sortie
// gamescope), réglage en attente puis bouton Relancer, plafond côté serveur.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.MAX_SIZE_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function pidAlive(pid) {
  if (!Number.isFinite(pid)) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (_) {
    return false;
  }
}

async function status() {
  const r = await fetch(base + '/api/status');
  return r.json();
}

async function waitStatus(pred, timeout = 25000) {
  const deadline = Date.now() + timeout;
  let last = null;
  while (Date.now() < deadline) {
    last = await status();
    if (pred(last)) return last;
    await sleep(120);
  }
  return last;
}

async function waitPlayingSize(page, minFrames, width, height) {
  await page.waitForFunction(
    ({ minFrames, width, height }) => {
      const v = window.__gshineVideoUi();
      return (
        v.state === 'playing' &&
        v.overlayHidden === true &&
        (v.frames || 0) > minFrames &&
        v.videoWidth === width &&
        v.videoHeight === height
      );
    },
    { minFrames, width, height },
    { timeout: 30000 }
  );
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const pageErrors = [];
const out = { pageErrors, shots: {}, steps: {} };
const ctx = await browser.newContext({ viewport: { width: 1360, height: 820 } });
const page = await ctx.newPage();
page.on('pageerror', (e) => pageErrors.push(e.message));
await page.addInitScript(() => {
  window.__wsCount = 0;
  window.__settingsSent = [];
  const OrigWS = window.WebSocket;
  window.WebSocket = class extends OrigWS {
    constructor(...args) {
      super(...args);
      if (!/[?&]audio=1(?:&|$)/.test(String(args[0] || ''))) window.__wsCount += 1;
    }
    send(data) {
      try {
        const m = JSON.parse(data);
        if (m && m.t === 'settings') window.__settingsSent.push(m);
      } catch (_) {}
      return super.send(data);
    }
  };
});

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
  out.steps.initial = {
    status: await status(),
    ui: await page.evaluate(() => window.__gshineSettings()),
    selectValue: await page.evaluate(() => document.getElementById('sizeSelect').value),
    hasMaxSelect: await page.evaluate(() => !!document.getElementById('maxSizeSelect')),
    optionValues: await page.evaluate(() =>
      Array.from(document.getElementById('sizeSelect').options).map((o) => o.value)
    ),
  };

  await page.locator('.game-row').first().click();
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  await waitPlayingSize(page, 4, 1280, 720);
  const st0 = await waitStatus((s) => s.running === true && s.pid != null);
  const pid0 = st0.pid;
  await sleep(250);
  out.steps.launched = {
    status: st0,
    video: await page.evaluate(() => window.__gshineVideoUi()),
    wsCount: await page.evaluate(() => window.__wsCount),
    settingsSent: await page.evaluate(() => window.__settingsSent),
  };

  // 1. Résolution 480p : en attente sans relance, puis Relancer -> 854x480.
  await page.evaluate(() => { const b = document.getElementById('settingsSubmenuBtn'); if (b && b.getAttribute('aria-expanded') === 'false') b.click(); });
  await sleep(120);
  const framesBeforePending = await page.evaluate(() => window.__gshineVideoUi().frames || 0);
  await page.selectOption('#sizeSelect', '854x480');
  await page.waitForFunction(
    () => {
      const p = window.__gshinePendingSettings();
      return p.pending === true && p.buttonHidden === false;
    },
    null,
    { timeout: 8000 }
  );
  const st480Pending = await waitStatus(
    (s) =>
      s.running === true &&
      s.pid === pid0 &&
      s.pending_restart === true &&
      s.settings &&
      s.settings.size === '854x480' &&
      s.settings.max_size === '854x480' &&
      s.active_settings &&
      s.active_settings.size === '1280x720'
  );
  await sleep(350);
  out.steps.cap480Pending = {
    oldPid: pid0,
    pidAlive: pidAlive(pid0),
    status: st480Pending,
    pendingUi: await page.evaluate(() => window.__gshinePendingSettings()),
    video: await page.evaluate(() => window.__gshineVideoUi()),
    framesBefore: framesBeforePending,
    framesAfter: await page.evaluate(() => window.__gshineVideoUi().frames || 0),
    wsCount: await page.evaluate(() => window.__wsCount),
    settingsSent: await page.evaluate(() => window.__settingsSent),
  };
  await page.screenshot({ path: path.join(shotDir, 'tk22-pending480.png') });
  out.shots.pending480 = path.join(shotDir, 'tk22-pending480.png');
  const overlayPromise = page
    .waitForFunction(
      () => {
        const v = window.__gshineVideoUi();
        if (v.state !== 'playing') {
          return {
            state: v.state,
            title: v.title,
            detail: v.detail,
            overlayHidden: v.overlayHidden,
          };
        }
        return false;
      },
      null,
      { timeout: 12000, polling: 30 }
    )
    .then((h) => h.jsonValue())
    .catch(() => null);
  await page.click('#applyRestartBtn');
  const overlay = await overlayPromise;
  const st480 = await waitStatus(
    (s) =>
      s.running === true &&
      s.pid != null &&
      s.pid !== pid0 &&
      s.pending_restart === false &&
      s.settings &&
      s.settings.size === '854x480' &&
      s.settings.max_size === '854x480'
  );
  out.steps.cap480 = {
    overlay,
    oldPid: pid0,
    oldPidAlive: pidAlive(pid0),
    newPid: st480.pid,
    newPidAlive: pidAlive(st480.pid),
    status: st480,
    wsCount: await page.evaluate(() => window.__wsCount),
    settingsSent: await page.evaluate(() => window.__settingsSent),
  };
  await waitPlayingSize(page, 2, 854, 480);
  await sleep(250);
  out.steps.cap480After = {
    video: await page.evaluate(() => window.__gshineVideoUi()),
    settingsUi: await page.evaluate(() => window.__gshineSettings()),
    selectedPath: await page.evaluate(() => window.__gshineSelectedGame()),
    launchUi: await page.evaluate(() => window.__gshineLaunchUi()),
  };
  await page.screenshot({ path: path.join(shotDir, 'tk22-max480.png') });
  out.shots.cap480 = path.join(shotDir, 'tk22-max480.png');

  // 2. Retour 720p : en attente, puis Relancer -> flux 1280x720.
  const pid480 = st480.pid;
  await page.selectOption('#sizeSelect', '1280x720');
  await page.waitForFunction(
    () => {
      const p = window.__gshinePendingSettings();
      return p.pending === true && p.buttonHidden === false;
    },
    null,
    { timeout: 8000 }
  );
  const st720Pending = await waitStatus(
    (s) =>
      s.running === true &&
      s.pid === pid480 &&
      s.pending_restart === true &&
      s.settings &&
      s.settings.size === '1280x720' &&
      s.active_settings &&
      s.active_settings.size === '854x480'
  );
  await page.click('#applyRestartBtn');
  const st720 = await waitStatus(
    (s) =>
      s.running === true &&
      s.pid != null &&
      s.pid !== pid480 &&
      s.pending_restart === false &&
      s.settings &&
      s.settings.size === '1280x720' &&
      s.settings.max_size === '1280x720'
  );
  out.steps.raise720 = {
    pending: st720Pending,
    oldPid: pid480,
    oldPidAlive: pidAlive(pid480),
    newPid: st720.pid,
    newPidAlive: pidAlive(st720.pid),
    status: st720,
    wsCount: await page.evaluate(() => window.__wsCount),
  };
  await waitPlayingSize(page, 2, 1280, 720);
  await sleep(200);
  out.steps.raise720After = {
    video: await page.evaluate(() => window.__gshineVideoUi()),
    settingsUi: await page.evaluate(() => window.__gshineSettings()),
    launchUi: await page.evaluate(() => window.__gshineLaunchUi()),
    selectedPath: await page.evaluate(() => window.__gshineSelectedGame()),
  };
  await page.screenshot({ path: path.join(shotDir, 'tk22-after-raise.png') });
  out.shots.raise720 = path.join(shotDir, 'tk22-after-raise.png');

  // Arrêt propre.
  await page.click('#stopBtn');
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      return l.currentGame === null && l.launchDisabled === false;
    },
    null,
    { timeout: 15000 }
  );
  await sleep(200);
  out.steps.stopped = {
    status: await status(),
    launchUi: await page.evaluate(() => window.__gshineLaunchUi()),
    wsCount: await page.evaluate(() => window.__wsCount),
  };
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { await ctx.close(); } catch (_) {}
  try { await browser.close(); } catch (_) {}
}
console.log('MAXSIZE_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
