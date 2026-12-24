// Preuve headless TK-34 : remplacement Alpha -> Beta en WS+WebCodecs.
// Vérifie que le canvas est immédiatement noirci + overlay opaque pendant la
// bascule (aucune image figée d'Alpha), que Beta n'apparaît qu'à sa première
// frame, et que l'échec d'un remplacement (chemin invalide) reprend Beta.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.REPLACE_WS_SHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function status() {
  const r = await fetch(base + '/api/status');
  return r.json();
}

async function waitStatus(pred, timeout = 30000) {
  const deadline = Date.now() + timeout;
  let last = null;
  while (Date.now() < deadline) {
    last = await status();
    if (pred(last)) return last;
    await sleep(100);
  }
  return last;
}

async function snap(page) {
  return page.evaluate(() => {
    const v = window.__gshineVideoUi();
    const l = window.__gshineLaunchUi();
    const t = window.__gshineTransport();
    const overlay = document.getElementById('videoOverlay');
    const cs = overlay ? getComputedStyle(overlay) : null;
    return {
      video: v,
      launch: l,
      transport: {
        mode: t.mode,
        frames: t.frames,
        inits: t.inits,
        audioFrames: t.audioFrames,
        errors: (t.errors || []).slice(0, 5),
      },
      overlay: overlay
        ? {
            hidden: overlay.hidden,
            state: overlay.dataset.state || '',
            background: cs ? cs.backgroundColor : null,
            title: document.getElementById('videoOverlayTitle').textContent,
            detail: document.getElementById('videoOverlayDetail').textContent,
          }
        : null,
      statusText: document.getElementById('status').textContent,
    };
  });
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const pageErrors = [];
const out = { pageErrors, shots: {}, steps: {} };
const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
const page = await ctx.newPage();
page.on('pageerror', (e) => pageErrors.push(e.message));
await page.addInitScript(() => {
  window.__wsCount = 0;
  window.__wsGame = [];
  window.__wsLaunch = [];
  const OrigWS = window.WebSocket;
  window.WebSocket = class extends OrigWS {
    constructor(...args) {
      super(...args);
      if (!/[?&]audio=1(?:&|$)/.test(String(args[0] || ''))) window.__wsCount += 1;
    }
    set onmessage(fn) {
      this.__onmessage = fn;
      super.onmessage = fn
        ? (ev) => {
            try {
              const m = JSON.parse(ev.data);
              if (m && m.t === 'game') window.__wsGame.push(m);
            } catch (_) {}
            return fn.call(this, ev);
          }
        : fn;
    }
    get onmessage() {
      return this.__onmessage;
    }
    send(data) {
      try {
        const m = JSON.parse(data);
        if (m && m.t === 'launch') window.__wsLaunch.push(m);
      } catch (_) {}
      return super.send(data);
    }
  };
});

try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshineGames && window.__gshineGames().total === 2 && window.__gshineState,
    null,
    { timeout: 15000 }
  );
  const games = await page.evaluate(() => window.__gshineGames().games);
  const alpha = games.find((g) => g.name === 'Alpha');
  const beta = games.find((g) => g.name === 'Beta');
  if (!alpha || !beta) throw new Error('jeux Alpha/Beta absents');

  await page.evaluate((p) => window.__gshineSelectGame(p), alpha.path);
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  await page.waitForFunction(
    () => {
      const v = window.__gshineVideoUi();
      return v.state === 'playing' && v.overlayHidden === true && v.frames > 5 && v.canvasNonBlack > 50;
    },
    null,
    { timeout: 30000 }
  );
  const stA = await waitStatus((s) => s.running === true && s.game && s.game.name === 'Alpha');
  const pidA = stA.pid;
  await sleep(200);
  out.steps.alpha = {
    snap: await snap(page),
    status: stA,
    wsCount: await page.evaluate(() => window.__wsCount),
    selected: await page.evaluate(() => window.__gshineSelectedGame()),
  };
  out.shots.alpha = path.join(shotDir, 'tk34-alpha.png');
  await page.screenshot({ path: out.shots.alpha });

  // Sélection Beta puis clic Remplacer : la surface doit être vidée tout de suite.
  await page.evaluate((p) => window.__gshineSelectGame(p), beta.path);
  await page.waitForFunction(
    () => window.__gshineLaunchUi().launchLabel === 'Remplacer',
    null,
    { timeout: 5000 }
  );
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  const rightAfterClick = await snap(page);
  out.shots.transition = path.join(shotDir, 'tk34-bascule-ws.png');
  await page.screenshot({ path: out.shots.transition });

  // Attendre l'événement serveur starting/replace et figer l'état de bascule.
  await page.waitForFunction(
    () =>
      window.__wsGame.some((m) => m.state === 'starting' && m.replace) &&
      window.__gshineVideoUi().canvasNonBlack === 0 &&
      window.__gshineVideoUi().overlayHidden === false,
    null,
    { timeout: 8000 }
  );
  const during = await snap(page);
  out.steps.transition = {
    rightAfterClick,
    during,
    wsGame: await page.evaluate(() => window.__wsGame.slice()),
  };

  const stB = await waitStatus(
    (s) => s.running === true && s.pid != null && s.pid !== pidA && s.game && s.game.name === 'Beta'
  );
  await page.waitForFunction(
    () => {
      const v = window.__gshineVideoUi();
      return v.state === 'playing' && v.overlayHidden === true && v.frames > 3 && v.canvasNonBlack > 50;
    },
    null,
    { timeout: 30000 }
  );
  await sleep(350);
  out.steps.beta = {
    snap: await snap(page),
    status: stB,
    oldPidAlive: (() => {
      try { process.kill(pidA, 0); return true; } catch (_) { return false; }
    })(),
    wsCount: await page.evaluate(() => window.__wsCount),
    wsGame: await page.evaluate(() => window.__wsGame.slice()),
    wsLaunch: await page.evaluate(() => window.__wsLaunch.slice()),
  };
  out.shots.beta = path.join(shotDir, 'tk34-beta.png');
  await page.screenshot({ path: out.shots.beta });

  // Échec de remplacement (chemin invalide) : Beta continue et sa vidéo revient.
  const pidBeforeFail = stB.pid;
  await page.evaluate(() => window.__gshineLaunch('/chemin/invalide-tk34.lgp'));
  const failureStart = await snap(page);
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      const v = window.__gshineVideoUi();
      return (
        l.launchInProgress === false &&
        l.currentGame === 'Beta' &&
        v.state === 'playing' &&
        v.overlayHidden === true &&
        v.frames > 0 &&
        v.canvasNonBlack > 50
      );
    },
    null,
    { timeout: 15000 }
  );
  const f0 = await page.evaluate(() => window.__gshineTransport().frames);
  await sleep(400);
  const failureRecovered = await snap(page);
  const stFail = await waitStatus((s) => s.running === true && s.game && s.game.name === 'Beta');
  out.steps.failure = {
    failureStart,
    failureRecovered,
    frames0: f0,
    status: stFail,
    samePid: stFail.pid === pidBeforeFail,
    wsCount: await page.evaluate(() => window.__wsCount),
    wsGame: await page.evaluate(() => window.__wsGame.slice()),
    toasts: await page.evaluate(() =>
      window.__gshineToastsState ? window.__gshineToastsState().items.map((t) => t.title + ':' + t.text) : []
    ),
  };

  await page.click('#stopBtn');
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      return l.currentGame === null && l.launchDisabled === false;
    },
    null,
    { timeout: 15000 }
  );
  out.steps.stopped = {
    status: await status(),
    wsCount: await page.evaluate(() => window.__wsCount),
  };
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { await ctx.close(); } catch (_) {}
  try { await browser.close(); } catch (_) {}
}
console.log('REPLACE_WS_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
