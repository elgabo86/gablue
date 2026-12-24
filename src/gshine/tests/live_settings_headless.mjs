// Client Playwright de la preuve TK-21 : réglages en temps réel — qualité à
// chaud, FPS/résolution/mangohud en attente avec bouton Relancer explicite.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.LIVE_SETTINGS_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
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

async function makePage(browser, pageErrors) {
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => pageErrors.push(e.message));
  await page.addInitScript(() => {
    window.__wsLog = [];
    window.__wsCount = 0;
    window.__lastWs = null;
    const OrigWS = window.WebSocket;
    window.WebSocket = class extends OrigWS {
      constructor(...args) {
        super(...args);
        // Ignorer la WS audio dédiée (?audio=1) : session = WS principale.
        if (!/[?&]audio=1(?:&|$)/.test(String(args[0] || ''))) {
          window.__wsCount += 1;
          window.__lastWs = this;
        }
      }
      send(data) {
        try {
          window.__wsLog.push(JSON.parse(data));
          if (window.__wsLog.length > 500) window.__wsLog.splice(0, 250);
        } catch (_) {}
        return super.send(data);
      }
    };
  });
  return { ctx, page };
}

async function waitPlayingFrames(page, minFrames = 5) {
  await page.waitForFunction(
    (minFrames) => {
      const v = window.__gshineVideoUi();
      return v.state === 'playing' && v.overlayHidden === true && (v.frames || 0) > minFrames;
    },
    minFrames,
    { timeout: 30000 }
  );
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const pageErrors = [];
const out = { pageErrors, shots: {}, steps: {} };
let ctxMain = null;
let ctxSpec = null;
try {
  const main = await makePage(browser, pageErrors);
  ctxMain = main.ctx;
  const page = main.page;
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
  const gamePath = await page.evaluate(() => window.__gshineGames().games[0].path);
  out.steps.initialUi = await page.evaluate(() => window.__gshineSettings());

  await page.locator('.game-row').first().click();
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  await waitPlayingFrames(page, 5);
  const stLaunch = await waitStatus((s) => s.running === true && s.pid != null);
  const pid0 = stLaunch.pid;
  await sleep(250);
  out.steps.launched = {
    status: stLaunch,
    ui: await page.evaluate(() => window.__gshineSettings()),
    frames: await page.evaluate(() => window.__gshineVideoUi().frames || 0),
    wsCount: await page.evaluate(() => window.__wsCount),
  };

  // 1. Qualité à chaud : low, sans interruption.
  await page.evaluate(() => { const b = document.getElementById('settingsSubmenuBtn'); if (b && b.getAttribute('aria-expanded') === 'false') b.click(); });
  await sleep(120);
  const framesBeforeQuality = await page.evaluate(() => window.__gshineVideoUi().frames || 0);
  await page.selectOption('#qualitySelect', 'low');
  const stQuality = await waitStatus(
    (s) => s.running === true && s.settings && s.settings.quality === 'low'
  );
  await page.waitForFunction(
    () => {
      const a = window.__gshineAdaptiveState();
      const q = a.serverQuality;
      return !!q && q.mode === 'low' && q.effective === 'low' && q.bitrate === 800000 && q.scale === 0.5;
    },
    null,
    { timeout: 8000 }
  );
  await sleep(800);
  const framesAfterQuality = await page.evaluate(() => window.__gshineVideoUi().frames || 0);
  out.steps.qualityLive = {
    status: stQuality,
    adaptive: await page.evaluate(() => window.__gshineAdaptiveState()),
    settingsUi: await page.evaluate(() => window.__gshineSettings()),
    video: await page.evaluate(() => window.__gshineVideoUi()),
    framesBefore: framesBeforeQuality,
    framesAfter: framesAfterQuality,
    pidBefore: pid0,
    pidAliveOld: pidAlive(pid0),
    wsCount: await page.evaluate(() => window.__wsCount),
    toasts: await page.evaluate(() => window.__gshineToastsState().items),
  };

  // 2. Même réglage renvoyé explicitement : aucun redémarrage.
  await page.evaluate(() => {
    window.__lastWs.send(
      JSON.stringify({
        t: 'settings',
        fps: 30,
        size: '854x480',
        quality: 'low',
        mangohud: false,
      })
    );
  });
  await sleep(450);
  out.steps.sameValue = await waitStatus((s) => s.running === true);

  // 3. Résolution -> en attente, PAS de relance automatique ; puis Relancer.
  const pidBeforeSize = (await status()).pid;
  const framesBeforePending = await page.evaluate(() => window.__gshineVideoUi().frames || 0);
  await page.selectOption('#sizeSelect', '1280x720');
  await page.waitForFunction(
    () => {
      const p = window.__gshinePendingSettings();
      return p.pending === true && p.textHidden === false && p.buttonHidden === false && p.buttonDisabled === false;
    },
    null,
    { timeout: 8000 }
  );
  const stSizePending = await waitStatus(
    (s) =>
      s.running === true &&
      s.pid === pidBeforeSize &&
      s.pending_restart === true &&
      s.settings &&
      s.settings.size === '1280x720' &&
      s.active_settings &&
      s.active_settings.size === '854x480'
  );
  await sleep(500);
  out.steps.pendingSize = {
    oldPid: pidBeforeSize,
    pidAliveOld: pidAlive(pidBeforeSize),
    status: stSizePending,
    pendingUi: await page.evaluate(() => window.__gshinePendingSettings()),
    video: await page.evaluate(() => window.__gshineVideoUi()),
    framesBefore: framesBeforePending,
    framesAfter: await page.evaluate(() => window.__gshineVideoUi().frames || 0),
    toasts: await page.evaluate(() => window.__gshineToastsState().items),
    wsCount: await page.evaluate(() => window.__wsCount),
  };
  await page.screenshot({ path: path.join(shotDir, 'tk21-pending.png') });
  out.shots.pending = path.join(shotDir, 'tk21-pending.png');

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
            paused: v.paused,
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
  const overlaySize = await overlayPromise;
  const stSize = await waitStatus(
    (s) =>
      s.running === true &&
      s.pid != null &&
      s.pid !== pidBeforeSize &&
      s.pending_restart === false &&
      s.settings &&
      s.settings.size === '1280x720'
  );
  out.steps.restartSize = {
    overlay: overlaySize,
    oldPid: pidBeforeSize,
    oldPidAlive: pidAlive(pidBeforeSize),
    newPid: stSize.pid,
    newPidAlive: pidAlive(stSize.pid),
    status: stSize,
    wsCount: await page.evaluate(() => window.__wsCount),
  };
  await waitPlayingFrames(page, 3);
  const framesSize = await page.evaluate(() => window.__gshineVideoUi().frames || 0);
  await sleep(250);
  out.steps.restartSizeAfter = {
    video: await page.evaluate(() => window.__gshineVideoUi()),
    launchUi: await page.evaluate(() => window.__gshineLaunchUi()),
    pendingUi: await page.evaluate(() => window.__gshinePendingSettings()),
    settingsUi: await page.evaluate(() => window.__gshineSettings()),
    selectedPath: await page.evaluate(() => window.__gshineSelectedGame()),
    gamePath,
    frames: framesSize,
    framesLater: await page.evaluate(() => window.__gshineVideoUi().frames || 0),
  };
  await page.screenshot({ path: path.join(shotDir, 'tk21-after-size.png') });
  out.shots.afterSize = path.join(shotDir, 'tk21-after-size.png');

  // 4. FPS -> en attente puis Relancer.
  const pidBeforeFps = stSize.pid;
  await page.selectOption('#fpsSelect', '60');
  await page.waitForFunction(
    () => {
      const p = window.__gshinePendingSettings();
      return p.pending === true && p.buttonHidden === false;
    },
    null,
    { timeout: 8000 }
  );
  const stFpsPending = await waitStatus(
    (s) =>
      s.running === true &&
      s.pid === pidBeforeFps &&
      s.pending_restart === true &&
      s.settings &&
      s.settings.fps === 60 &&
      s.active_settings &&
      s.active_settings.fps === 30
  );
  out.steps.pendingFps = {
    oldPid: pidBeforeFps,
    pidAliveOld: pidAlive(pidBeforeFps),
    status: stFpsPending,
    pendingUi: await page.evaluate(() => window.__gshinePendingSettings()),
    wsCount: await page.evaluate(() => window.__wsCount),
  };
  await page.click('#applyRestartBtn');
  const stFps = await waitStatus(
    (s) =>
      s.running === true &&
      s.pid != null &&
      s.pid !== pidBeforeFps &&
      s.pending_restart === false &&
      s.settings &&
      s.settings.fps === 60
  );
  out.steps.restartFps = {
    oldPid: pidBeforeFps,
    oldPidAlive: pidAlive(pidBeforeFps),
    newPid: stFps.pid,
    newPidAlive: pidAlive(stFps.pid),
    status: stFps,
    wsCount: await page.evaluate(() => window.__wsCount),
  };
  await waitPlayingFrames(page, 3);
  await sleep(200);
  out.steps.restartFpsAfter = {
    video: await page.evaluate(() => window.__gshineVideoUi()),
    launchUi: await page.evaluate(() => window.__gshineLaunchUi()),
    pendingUi: await page.evaluate(() => window.__gshinePendingSettings()),
    settingsUi: await page.evaluate(() => window.__gshineSettings()),
    selectedPath: await page.evaluate(() => window.__gshineSelectedGame()),
    gamePath,
  };

  // 4 bis. MangoHud (TK-46) : option « à relancer » comme FPS/résolution.
  const pidBeforeMango = stFps.pid;
  const framesBeforeMango = await page.evaluate(() => window.__gshineVideoUi().frames || 0);
  await page.click('#mangoHudToggle');
  await page.waitForFunction(
    () => {
      const p = window.__gshinePendingSettings();
      return p.pending === true && p.buttonHidden === false && /stats/i.test(p.text || '');
    },
    null,
    { timeout: 8000 }
  );
  const stMangoPending = await waitStatus(
    (s) =>
      s.running === true &&
      s.pid === pidBeforeMango &&
      s.pending_restart === true &&
      s.settings &&
      s.settings.mangohud === true &&
      s.active_settings &&
      s.active_settings.mangohud === false
  );
  await sleep(400);
  out.steps.pendingMango = {
    oldPid: pidBeforeMango,
    pidAliveOld: pidAlive(pidBeforeMango),
    status: stMangoPending,
    pendingUi: await page.evaluate(() => window.__gshinePendingSettings()),
    framesBefore: framesBeforeMango,
    framesAfter: await page.evaluate(() => window.__gshineVideoUi().frames || 0),
    toasts: await page.evaluate(() => window.__gshineToastsState().items),
    wsCount: await page.evaluate(() => window.__wsCount),
  };
  await page.screenshot({ path: path.join(shotDir, 'tk46-mango-pending.png') });
  out.shots.pendingMango = path.join(shotDir, 'tk46-mango-pending.png');
  await page.click('#applyRestartBtn');
  const stMango = await waitStatus(
    (s) =>
      s.running === true &&
      s.pid != null &&
      s.pid !== pidBeforeMango &&
      s.pending_restart === false &&
      s.settings &&
      s.settings.mangohud === true &&
      s.active_settings &&
      s.active_settings.mangohud === true
  );
  out.steps.restartMango = {
    oldPid: pidBeforeMango,
    oldPidAlive: pidAlive(pidBeforeMango),
    newPid: stMango.pid,
    newPidAlive: pidAlive(stMango.pid),
    status: stMango,
    wsCount: await page.evaluate(() => window.__wsCount),
  };
  await waitPlayingFrames(page, 3);
  await sleep(200);
  out.steps.restartMangoAfter = {
    video: await page.evaluate(() => window.__gshineVideoUi()),
    launchUi: await page.evaluate(() => window.__gshineLaunchUi()),
    pendingUi: await page.evaluate(() => window.__gshinePendingSettings()),
    settingsUi: await page.evaluate(() => window.__gshineSettings()),
    selectedPath: await page.evaluate(() => window.__gshineSelectedGame()),
    gamePath,
  };

  // Manette toujours fonctionnelle après les relances.
  await page.evaluate(() => {
    window.__gshineSendPad({
      slot: 1,
      a: [0, 0, 0, 0],
      b: [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
      tr: [0, 0],
    });
  });
  await sleep(250);
  out.steps.padAfterRestart = await status();
  await page.evaluate(() => {
    window.__gshineSendPad({
      slot: 1,
      a: [0, 0, 0, 0],
      b: new Array(17).fill(0),
      tr: [0, 0],
    });
  });

  // 5. Spectateur qui rejoint puis recharge : voit les réglages courants.
  const spec = await makePage(browser, pageErrors);
  ctxSpec = spec.ctx;
  const viewer = spec.page;
  await viewer.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await viewer.waitForFunction(
    () =>
      window.__gshineSettings &&
      window.__gshineLaunchUi &&
      window.__gshineSettings().fps === 60 &&
      window.__gshineSettings().size === '1280x720' &&
      window.__gshineSettings().quality === 'low' &&
      window.__gshineSettings().mangohud === true,
    null,
    { timeout: 10000 }
  );
  await viewer.waitForFunction(
    () =>
      window.__gshineVideoUi &&
      window.__gshineVideoUi().state === 'playing' &&
      (window.__gshineVideoUi().frames || 0) > 2,
    null,
    { timeout: 30000 }
  );
  const specJoin = await viewer.evaluate(() => ({
    settings: window.__gshineSettings(),
    launch: window.__gshineLaunchUi(),
    video: window.__gshineVideoUi(),
    currentText: document.getElementById('currentGame').textContent,
  }));
  await viewer.reload({ waitUntil: 'domcontentloaded' });
  await viewer.waitForFunction(
    () =>
      window.__gshineSettings &&
      window.__gshineSettings().fps === 60 &&
      window.__gshineSettings().size === '1280x720' &&
      window.__gshineSettings().quality === 'low' &&
      window.__gshineSettings().mangohud === true &&
      window.__gshineLaunchUi().currentGame != null &&
      window.__gshineVideoUi().state === 'playing' &&
      (window.__gshineVideoUi().frames || 0) > 2,
    null,
    { timeout: 30000 }
  );
  await viewer.waitForFunction(
    () => window.__gshineVideoUi().state === 'playing' && (window.__gshineVideoUi().frames || 0) > 2,
    null,
    { timeout: 30000 }
  );
  const specReload = await viewer.evaluate(() => ({
    settings: window.__gshineSettings(),
    launch: window.__gshineLaunchUi(),
    video: window.__gshineVideoUi(),
    currentText: document.getElementById('currentGame').textContent,
  }));
  out.steps.spectator = { join: specJoin, reload: specReload };
  await ctxSpec.close();
  ctxSpec = null;

  // 6. Arrêt propre depuis la page principale.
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
  for (const c of [ctxMain, ctxSpec]) {
    try {
      if (c) await c.close();
    } catch (_) {}
  }
  try { await browser.close(); } catch (_) {}
}
console.log('LIVE_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
