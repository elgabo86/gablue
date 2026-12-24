// Preuve headless TK-26 : transport WS binaire + WebCodecs (vidéo + audio),
// relance de jeu, demande d'image clé, et second spectateur WS simultané.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.WS_TRANSPORT_SHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const wsPath = process.env.WS_TEST_WS_PATH || '/';
const secondPath = process.env.WS_TEST_SECOND_PATH || '/?transport=ws';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(cond, label) {
  console.log((cond ? 'OK   ' : 'FAIL ') + label);
  if (!cond) failures.push(label);
}

const browser = await chromium.launch({
  headless: true,
  args: [
    '--no-sandbox',
    '--disable-dev-shm-usage',
    '--autoplay-policy=no-user-gesture-required',
  ],
});
const pageWs = await browser.newPage({ viewport: { width: 1100, height: 720 } });
const page2 = await browser.newPage({ viewport: { width: 1100, height: 720 } });
const pageErrors = [];
for (const [name, page] of [['ws', pageWs], ['second', page2]]) {
  page.on('pageerror', (e) => pageErrors.push(name + ': ' + e.message));
}

async function launchFromList(page) {
  await page.waitForFunction(
    () => window.__gshineGames && window.__gshineGames().total === 1,
    null,
    { timeout: 15000 }
  );
  await page.locator('.game-row').first().click();
  await page.locator('.game-row .game-launch-btn').first().click();
}

try {
  await pageWs.goto(base + wsPath, { waitUntil: 'domcontentloaded' });
  await pageWs.waitForFunction(
    () => window.__gshineGames && window.__gshineGames().total === 1,
    null,
    { timeout: 15000 }
  );
  await pageWs.locator('.game-row .game-launch-btn').first().click();
  await pageWs.waitForFunction(
    () => {
      const s = window.__gshineState();
      const t = window.__gshineTransport();
      return s.ws === 1 && s.transport === 'ws' && t.frames > 10;
    },
    null,
    { timeout: 30000 }
  );
  await pageWs.waitForFunction(
    () => {
      const v = window.__gshineVideoUi();
      return v.state === 'playing' && v.overlayHidden === true;
    },
    null,
    { timeout: 10000 }
  );
  await pageWs.waitForFunction(
    () => window.__gshineTransport().audioFrames > 5,
    null,
    { timeout: 15000 }
  );
  const wsInfo1 = await pageWs.evaluate(() => ({
    state: window.__gshineState(),
    transport: window.__gshineTransport(),
    videoUi: window.__gshineVideoUi(),
    stats: null,
  }));
  wsInfo1.stats = await pageWs.evaluate(() => window.__gshineStats());
  const canvasInfo = await pageWs.evaluate(async () => {
    const c = document.getElementById('wsCanvas');
    const ctx = c.getContext('2d');
    const d1 = c.toDataURL();
    const data = ctx.getImageData(0, 0, c.width, c.height).data;
    let nonBlack = 0;
    for (let i = 0; i < data.length; i += 4 * 37) {
      if (data[i] + data[i + 1] + data[i + 2] > 30) nonBlack++;
    }
    await new Promise((r) => setTimeout(r, 350));
    const d2 = c.toDataURL();
    return { width: c.width, height: c.height, nonBlack, changed: d1 !== d2 };
  });
  const badge = await pageWs.evaluate(() => {
    const b = document.getElementById('transportBadge');
    return b ? { hidden: b.hidden, text: b.textContent } : null;
  });
  check(wsInfo1.transport.mode === 'ws', 'transport mode ws');
  check(wsInfo1.transport.videoCodec === 'avc1.42C01E' || wsInfo1.transport.videoCodec === 'vp8' || /^avc1\./.test(wsInfo1.transport.videoCodec || ''), 'codec vidéo initialisé: ' + wsInfo1.transport.videoCodec);
  check(canvasInfo.width > 0 && canvasInfo.height > 0, 'canvas dimensionné ' + canvasInfo.width + 'x' + canvasInfo.height);
  check(canvasInfo.nonBlack > 50, 'canvas non noir (' + canvasInfo.nonBlack + ')');
  check(canvasInfo.changed === true, 'canvas animé (frames qui avancent)');
  check(wsInfo1.transport.frames > 10, 'frames WS décodées: ' + wsInfo1.transport.frames);
  check(wsInfo1.transport.audioFrames > 5, 'audio Opus décodé: ' + wsInfo1.transport.audioFrames);
  check(wsInfo1.transport.videoBytes > 0 && wsInfo1.transport.audioBytes > 0, 'octets vidéo/audio reçus');
  check((wsInfo1.transport.errors || []).length === 0, 'aucune erreur WebCodecs');
  check(wsInfo1.transport.fallback === false, 'pas de repli WebRTC');
  check(badge && badge.hidden === true && badge.text === '', 'badge technique WS+WebCodecs masqué (mode ws conservé: ' + wsInfo1.transport.mode + ')');
  await pageWs.screenshot({ path: path.join(shotDir, 'tk26-ws.png') });

  // Demande d'image clé côté WS.
  const beforeKey = await pageWs.evaluate(() => {
    window.__gshineRequestKeyframe();
    return window.__gshineTransport().keyRequests;
  });
  await sleep(700);
  const afterKey = await pageWs.evaluate(() => ({
    keyRequests: window.__gshineTransport().keyRequests,
    frames: window.__gshineTransport().frames,
  }));
  check(beforeKey >= 1 && afterKey.keyRequests >= 1, 'demande d\'image clé envoyée');
  check(afterKey.frames > wsInfo1.transport.frames, 'flux toujours actif après clé');

  // Second spectateur WS simultané : même flux diffusé à plusieurs navigateurs.
  await page2.goto(base + secondPath, { waitUntil: 'domcontentloaded' });
  await page2.waitForFunction(
    () => {
      const s = window.__gshineState();
      const t = window.__gshineTransport();
      return s.transport === 'ws' && s.ws === 1 && t.frames > 5 && t.audioFrames > 0;
    },
    null,
    { timeout: 30000 }
  );
  const secondInfo = await page2.evaluate(() => ({
    state: window.__gshineState(),
    transport: window.__gshineTransport(),
  }));
  check(secondInfo.transport.mode === 'ws', 'spectateur 2 en WS+WebCodecs');
  check(secondInfo.state.transport === 'ws', 'état spectateur 2 cohérent');
  check(secondInfo.transport.frames > 5, 'spectateur 2 reçoit des frames: ' + secondInfo.transport.frames);
  check(secondInfo.state.pc === 'none', 'spectateur 2 sans WebRTC');

  // Arrêt depuis le spectateur WS : les deux vident le flux.
  await pageWs.click('#stopBtn');
  await pageWs.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      const v = window.__gshineVideoUi();
      return l.currentGame === null && v.state === 'stopped';
    },
    null,
    { timeout: 15000 }
  );
  await page2.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      return l.currentGame === null;
    },
    null,
    { timeout: 15000 }
  );
  const stopped = await pageWs.evaluate(() => ({
    state: window.__gshineState(),
    ui: window.__gshineVideoUi(),
  }));
  check(stopped.state.frames === 0, 'canvas/flux vidé après Arrêter');

  // Relance du jeu : nouveau flux WS+WebCodecs.
  await pageWs.locator('.game-row .game-launch-btn').first().click();
  await pageWs.waitForFunction(
    () => {
      const s = window.__gshineState();
      const t = window.__gshineTransport();
      const v = window.__gshineVideoUi();
      return s.ws === 1 && s.transport === 'ws' && t.frames > 10 && v.state === 'playing';
    },
    null,
    { timeout: 30000 }
  );
  const relaunch = await pageWs.evaluate(() => ({
    transport: window.__gshineTransport(),
    state: window.__gshineState(),
  }));
  check(relaunch.transport.frames > 10, 'relance: frames WS décodées: ' + relaunch.transport.frames);
  check(relaunch.transport.inits >= 2, 'relance: nouveau video_init (' + relaunch.transport.inits + ')');
  check((relaunch.transport.errors || []).length === 0, 'relance: aucune erreur WebCodecs');
  await pageWs.click('#stopBtn');
  await sleep(500);
  check(pageErrors.length === 0, 'aucune pageerror (' + pageErrors.length + ')');
  if (pageErrors.length) console.error('PAGE_ERRORS', pageErrors);

  const summary = {
    ws: {
      codec: wsInfo1.transport.videoCodec,
      width: canvasInfo.width,
      height: canvasInfo.height,
      frames: wsInfo1.transport.frames,
      audioFrames: wsInfo1.transport.audioFrames,
      videoBytes: wsInfo1.transport.videoBytes,
      audioBytes: wsInfo1.transport.audioBytes,
      inits: wsInfo1.transport.inits,
      badge,
    },
    second: { state: secondInfo.state, mode: secondInfo.transport.mode, frames: secondInfo.transport.frames },
    relaunch: { frames: relaunch.transport.frames, inits: relaunch.transport.inits },
    pageErrors,
    failures,
  };
  console.log('WS_JSON ' + JSON.stringify(summary));
  await browser.close();
  if (failures.length) process.exit(2);
} catch (e) {
  console.error('WS_ERROR', e);
  if (pageErrors.length) console.error('PAGE_ERRORS', pageErrors);
  await browser.close();
  process.exit(1);
}
