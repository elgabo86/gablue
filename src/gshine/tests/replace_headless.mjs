// Client Playwright : lancer un autre jeu remplace directement le jeu en cours
// (bouton « Remplacer »), sans cliquer sur Arrêter ni couper la session WS.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.REPLACE_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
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

async function waitStatus(pred, timeout = 30000) {
  const deadline = Date.now() + timeout;
  let last = null;
  while (Date.now() < deadline) {
    last = await status();
    if (pred(last)) return last;
    await sleep(120);
  }
  return last;
}

async function waitPlaying(page, minFrames) {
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
    () => window.__gshineGames && window.__gshineGames().total === 2,
    null,
    { timeout: 15000 }
  );
  const games = await page.evaluate(() => window.__gshineGames().games);
  const alpha = games.find((g) => g.name === 'Alpha');
  const beta = games.find((g) => g.name === 'Beta');
  out.steps.games = { games, alpha, beta };
  if (!alpha || !beta) throw new Error('jeux Alpha/Beta absents');

  await page.evaluate((p) => window.__gshineSelectGame(p), alpha.path);
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  await waitPlaying(page, 4);
  const stA = await waitStatus((s) => s.running === true && s.pid != null && s.game && s.game.name === 'Alpha');
  const pidA = stA.pid;
  await sleep(250);
  out.steps.launchedAlpha = {
    status: stA,
    video: await page.evaluate(() => window.__gshineVideoUi()),
    launchUi: await page.evaluate(() => window.__gshineLaunchUi()),
    wsCount: await page.evaluate(() => window.__wsCount),
  };

  // Sélectionner Beta pendant que Alpha tourne : bouton « Remplacer » actif.
  await page.evaluate((p) => window.__gshineSelectGame(p), beta.path);
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      return l.launchLabel === 'Remplacer' && l.launchDisabled === false;
    },
    null,
    { timeout: 5000 }
  );
  out.steps.betaSelected = await page.evaluate(() => window.__gshineLaunchUi());

  const framesBefore = await page.evaluate(() => window.__gshineVideoUi().frames || 0);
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
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  const rightAfterClick = await page.evaluate(() => ({
    video: window.__gshineVideoUi(),
    launch: window.__gshineLaunchUi(),
  }));
  out.shots.transition = path.join(shotDir, 'tk34-bascule-ws-replace.png');
  await page.screenshot({ path: out.shots.transition });
  const overlay = await overlayPromise;
  const stB = await waitStatus(
    (s) =>
      s.running === true &&
      s.pid != null &&
      s.pid !== pidA &&
      s.game &&
      s.game.name === 'Beta'
  );
  out.steps.replacedBeta = {
    overlay,
    rightAfterClick,
    oldPid: pidA,
    oldPidAlive: pidAlive(pidA),
    newPid: stB.pid,
    newPidAlive: pidAlive(stB.pid),
    status: stB,
    launchUi: await page.evaluate(() => window.__gshineLaunchUi()),
    wsCount: await page.evaluate(() => window.__wsCount),
    framesBefore,
  };
  await waitPlaying(page, 2);
  const framesBeta0 = await page.evaluate(() => window.__gshineVideoUi().frames || 0);
  await sleep(350);
  out.steps.betaAfter = {
    framesBeta0,
    video: await page.evaluate(() => window.__gshineVideoUi()),
    launchUi: await page.evaluate(() => window.__gshineLaunchUi()),
    selectedPath: await page.evaluate(() => window.__gshineSelectedGame()),
    wsGame: await page.evaluate(() => window.__wsGame),
    wsLaunch: await page.evaluate(() => window.__wsLaunch),
    wsCount: await page.evaluate(() => window.__wsCount),
  };
  await page.screenshot({ path: path.join(shotDir, 'replace-beta.png') });
  out.shots.beta = path.join(shotDir, 'replace-beta.png');

  // Bascule de sélection pendant Beta : Alpha -> Remplacer, Beta -> Arrêter.
  await page.evaluate((p) => window.__gshineSelectGame(p), alpha.path);
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      return l.launchLabel === 'Remplacer' && l.launchAction === 'replace';
    },
    null,
    { timeout: 5000 }
  );
  const otherSelected = await page.evaluate(() => window.__gshineLaunchUi());
  await page.evaluate((p) => window.__gshineSelectGame(p), beta.path);
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      return l.launchLabel === 'Arrêter' && l.launchAction === 'stop';
    },
    null,
    { timeout: 5000 }
  );
  out.steps.selectionSwitch = {
    otherSelected,
    currentSelected: await page.evaluate(() => window.__gshineLaunchUi()),
  };

  // Échec de remplacement (chemin invalide) : Beta continue et la vidéo revient.
  const pidBeforeFail = stB.pid;
  await page.evaluate(() => window.__gshineLaunch('/chemin/invalide-tk34-ws.lgp'));
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      const v = window.__gshineVideoUi();
      return (
        l.launchInProgress === false &&
        l.currentGame === 'Beta' &&
        v.state === 'playing' &&
        v.overlayHidden === true &&
        v.frames > 0
      );
    },
    null,
    { timeout: 15000 }
  );
  const failFrames0 = await page.evaluate(() => window.__gshineVideoUi().frames || 0);
  await sleep(350);
  const failVideo = await page.evaluate(() => window.__gshineVideoUi());
  const stFail = await waitStatus(
    (s) => s.running === true && s.pid === pidBeforeFail && s.game && s.game.name === 'Beta'
  );
  out.steps.failure = {
    samePid: stFail.pid === pidBeforeFail,
    status: stFail,
    frames0: failFrames0,
    video: failVideo,
    launchUi: await page.evaluate(() => window.__gshineLaunchUi()),
    wsCount: await page.evaluate(() => window.__wsCount),
  };
  await page.evaluate((p) => window.__gshineSelectGame(p), beta.path);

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
console.log('REPLACE_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
