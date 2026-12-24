// Preuve headless TK-27 : accès extérieur via tunnel HTTPS/WSS Cloudflare,
// transport WS+WebCodecs, auth par mot de passe, manette et relance de jeu.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const password = process.env.TUNNEL_PASSWORD || 'tunnel-secret';
const hostMap = process.env.TUNNEL_HOST_MAP || '';
const shotDir = process.env.TUNNEL_SHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(cond, label) {
  console.log((cond ? 'OK   ' : 'FAIL ') + label);
  if (!cond) failures.push(label);
}

const launchArgs = [
  '--no-sandbox',
  '--disable-dev-shm-usage',
  '--autoplay-policy=no-user-gesture-required',
];
if (hostMap) {
  const [host, ip] = hostMap.split('=');
  launchArgs.push(`--host-resolver-rules=MAP ${host} ${ip}`);
}
const browser = await chromium.launch({ headless: true, args: launchArgs });
const page = await browser.newPage({ viewport: { width: 1100, height: 720 } });
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));

await page.addInitScript(() => {
  window.__fakeGamepads = [
    {
      index: 0,
      id: '054c-09cc-Wireless Controller',
      connected: true,
      mapping: 'standard',
      axes: [0, 0, 0, 0],
      buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })),
      vibrationActuator: {
        playEffect: () => Promise.resolve('complete'),
        reset: () => Promise.resolve('complete'),
      },
    },
  ];
  navigator.getGamepads = () => window.__fakeGamepads;
});

async function launchFromList(p) {
  await p.waitForFunction(
    () => window.__gshineGames && window.__gshineGames().total === 1,
    null,
    { timeout: 15000 }
  );
  await p.locator('.game-row').first().click();
  await p.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
}

async function canvasState(p) {
  return p.evaluate(async () => {
    const c = document.getElementById('wsCanvas');
    if (!c) return null;
    const ctx = c.getContext('2d');
    const data = ctx.getImageData(0, 0, c.width, c.height).data;
    let nonBlack = 0;
    for (let i = 0; i < data.length; i += 4 * 37) {
      if (data[i] + data[i + 1] + data[i + 2] > 30) nonBlack++;
    }
    const d1 = c.toDataURL();
    await new Promise((r) => setTimeout(r, 350));
    const d2 = c.toDataURL();
    return { width: c.width, height: c.height, nonBlack, changed: d1 !== d2 };
  });
}

try {
  // 1) Sans session : page de connexion servie via HTTPS tunnel.
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#loginPassword', { timeout: 15000 });
  const preLogin = await page.evaluate(() => ({
    secure: window.isSecureContext,
    protocol: location.protocol,
    hasStreamUi: !!document.getElementById('wsCanvas'),
  }));
  check(preLogin.secure === true, 'contexte sécurisé HTTPS (isSecureContext)');
  check(preLogin.protocol === 'https:', 'URL https:// du tunnel');
  check(preLogin.hasStreamUi === false, 'index protégé avant mot de passe');

  // Mauvais mot de passe refusé.
  await page.fill('#loginPassword', 'mauvais');
  await page.click('#loginBtn');
  await page.waitForFunction(
    () => document.getElementById('loginError').textContent.length > 0,
    null,
    { timeout: 10000 }
  );
  const badErr = await page.textContent('#loginError');
  check(/incorrect|requis/i.test(badErr), 'mauvais mot de passe refusé: ' + badErr);

  // 2) Connexion correcte, contexte sécurisé conservé.
  await page.fill('#loginPassword', password);
  await page.click('#loginBtn');
  await page.waitForFunction(
    () => window.__gshineGames && window.__gshineState && window.__gshineTransport,
    null,
    { timeout: 15000 }
  );
  // Attendre que loadStatus ait chargé /api/transport et appliqué les réglages
  // serveur (sinon un clic immédiat partirait sur les défauts UI).
  await page.waitForFunction(
    () => {
      const t = window.__gshineTransport();
      const s = window.__gshineSettings();
      return t.serverDefault === "ws" && s.quality === "low" && s.fps === 30;
    },
    null,
    { timeout: 15000 }
  );
  const postLogin = await page.evaluate(() => ({
    secure: window.isSecureContext,
    protocol: location.protocol,
    transportDefault: window.__gshineTransport().serverDefault,
    hasGetGamepads: typeof navigator.getGamepads === 'function',
  }));
  check(postLogin.secure === true, 'contexte sécurisé après connexion');
  check(postLogin.transportDefault === 'ws', 'serveur en transport ws par défaut');
  check(postLogin.hasGetGamepads === true, 'Gamepad API disponible');

  // 3) Lancement du jeu depuis le navigateur, flux WS+WebCodecs à travers le tunnel.
  await launchFromList(page);
  await page.waitForFunction(
    () => {
      const s = window.__gshineState();
      const t = window.__gshineTransport();
      return s.ws === 1 && s.transport === 'ws' && t.frames > 10 && t.audioFrames > 5;
    },
    null,
    { timeout: 30000 }
  );
  await page.waitForFunction(
    () => {
      const v = window.__gshineVideoUi();
      return v.state === 'playing' && v.overlayHidden === true;
    },
    null,
    { timeout: 10000 }
  );
  const first = await page.evaluate(() => ({
    state: window.__gshineState(),
    transport: window.__gshineTransport(),
    path: location.pathname,
  }));
  const cs1 = await canvasState(page);
  check(first.transport.mode === 'ws', 'transport WS+WebCodecs actif via tunnel');
  check(first.transport.fallback === false, 'pas de repli WebRTC');
  check(/^avc1\./.test(first.transport.videoCodec || '') || first.transport.videoCodec === 'vp8', 'codec vidéo: ' + first.transport.videoCodec);
  check(cs1 && cs1.width > 0 && cs1.height > 0, 'canvas dimensionné ' + (cs1 && cs1.width) + 'x' + (cs1 && cs1.height));
  check(cs1 && cs1.nonBlack > 50, 'canvas non noir');
  check(cs1 && cs1.changed === true, 'vidéo animée via tunnel');
  check(first.transport.frames > 10, 'frames WS décodées: ' + first.transport.frames);
  check(first.transport.audioFrames > 5, 'audio Opus décodé: ' + first.transport.audioFrames);
  check((first.transport.errors || []).length === 0, 'aucune erreur WebCodecs');
  check(first.path === '/', 'redirection connexion sans perte de transport');
  await page.screenshot({ path: path.join(shotDir, 'tk27-tunnel.png') });

  // 4) Manette : pad simulé -> WS tunnel -> uinput -> fake_game -> capture -> canvas.
  await page.waitForFunction(() => window.__gshinePads().length >= 1, null, { timeout: 10000 });
  const padInfo = await page.evaluate(() => {
    window.__fakeGamepads[0].buttons[0].pressed = true;
    window.__fakeGamepads[0].buttons[0].value = 1;
    return { pads: window.__gshinePads(), ui: window.__gshinePadUiState() };
  });
  check(padInfo.pads.length >= 1, 'manette détectée par la page: ' + padInfo.pads.length);
  let green = false;
  let greenPixel = null;
  for (let i = 0; i < 40; i++) {
    await sleep(150);
    const sample = await page.evaluate(() => {
      const c = document.getElementById('wsCanvas');
      const ctx = c.getContext('2d');
      // Bouton A de fake_game (640x360) -> canvas encodé 320x180 (qualité low).
      const x = Math.round(520 * c.width / 640);
      const y = Math.round(250 * c.height / 360);
      const data = ctx.getImageData(x - 2, y - 2, 5, 5).data;
      let r = 0, g = 0, b = 0, n = 0;
      for (let k = 0; k < data.length; k += 4) {
        r += data[k]; g += data[k + 1]; b += data[k + 2]; n++;
      }
      return [r / n, g / n, b / n].map((v) => Math.round(v));
    });
    greenPixel = sample;
    if (sample[1] > 110 && sample[1] > sample[0] + 20 && sample[1] > sample[2] + 10) {
      green = true;
      break;
    }
  }
  await page.evaluate(() => {
    window.__fakeGamepads[0].buttons[0].pressed = false;
    window.__fakeGamepads[0].buttons[0].value = 0;
  });
  check(green, 'bouton A visible vert (manette tunnel→uinput→jeu→canvas), pixel=' + JSON.stringify(greenPixel));

  // 5) Arrêt puis relance du jeu via le tunnel.
  await page.click('#stopBtn');
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      const v = window.__gshineVideoUi();
      return l.currentGame === null && v.state === 'stopped';
    },
    null,
    { timeout: 15000 }
  );
  const stopped = await page.evaluate(() => ({
    frames: window.__gshineState().frames,
    transport: window.__gshineTransport(),
  }));
  check(stopped.frames === 0, 'flux vidé après Arrêter');
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  await page.waitForFunction(
    () => {
      const s = window.__gshineState();
      const t = window.__gshineTransport();
      const v = window.__gshineVideoUi();
      return s.ws === 1 && s.transport === 'ws' && t.frames > 10 && t.audioFrames > 5 && v.state === 'playing';
    },
    null,
    { timeout: 30000 }
  );
  const relaunch = await page.evaluate(() => ({
    transport: window.__gshineTransport(),
    state: window.__gshineState(),
  }));
  check(relaunch.transport.frames > 10, 'relance via tunnel: frames WS: ' + relaunch.transport.frames);
  check(relaunch.transport.inits >= 2, 'relance via tunnel: nouveau video_init (' + relaunch.transport.inits + ')');
  check((relaunch.transport.errors || []).length === 0, 'relance via tunnel: aucune erreur WebCodecs');
  await page.click('#stopBtn');
  await sleep(500);
  check(pageErrors.length === 0, 'aucune pageerror (' + pageErrors.length + ')');
  if (pageErrors.length) console.error('PAGE_ERRORS', pageErrors);

  const summary = {
    secure: preLogin.secure && postLogin.secure,
    transportDefault: postLogin.transportDefault,
    codec: first.transport.videoCodec,
    canvas: cs1,
    frames: first.transport.frames,
    audioFrames: first.transport.audioFrames,
    pad: { count: padInfo.pads.length, green, pixel: greenPixel },
    relaunch: { frames: relaunch.transport.frames, inits: relaunch.transport.inits },
    pageErrors,
    failures,
  };
  console.log('TUNNEL_JSON ' + JSON.stringify(summary));
  await browser.close();
  if (failures.length) process.exit(2);
} catch (e) {
  console.error('TUNNEL_ERROR', e);
  if (pageErrors.length) console.error('PAGE_ERRORS', pageErrors);
  await browser.close();
  process.exit(1);
}
