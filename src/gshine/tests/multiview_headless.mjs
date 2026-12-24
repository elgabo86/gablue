// Client Playwright : un spectateur resté sur la page sans jeu doit
// auto-connecter le stream quand un autre PC lance un jeu, et la lecture doit
// démarrer même si l'autoplay avec son est refusé (repli muet puis clic).
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const browser = await chromium.launch({
  headless: true,
  args: [
    '--no-sandbox',
    '--disable-dev-shm-usage',
    // Simule un navigateur réel : pas de lecture avec son sans interaction.
    '--autoplay-policy=document-user-activation-required',
  ],
});
const errors = [];
const out = { pageErrors: errors, steps: {} };
try {
  const ctxViewer = await browser.newContext({ viewport: { width: 1000, height: 650 } });
  const viewer = await ctxViewer.newPage();
  viewer.on('pageerror', (e) => errors.push('viewer: ' + e.message));
  await viewer.addInitScript(() => {
    window.__wsCount = 0;
    const OrigWS = window.WebSocket;
    window.WebSocket = class extends OrigWS {
      constructor(...args) {
        super(...args);
        if (!/[?&]audio=1(?:&|$)/.test(String(args[0] || ''))) window.__wsCount += 1;
      }
    };
    // Simule le refus d'autoplay avec son sans interaction utilisateur.
    window.__allowUnmutedPlay = false;
    window.__unmutedPlayBlocked = 0;
    const origPlay = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function () {
      if (!this.muted && !window.__allowUnmutedPlay) {
        window.__unmutedPlayBlocked += 1;
        return Promise.reject(
          new DOMException(
            "play() failed because the user didn't interact with the document first.",
            "NotAllowedError"
          )
        );
      }
      return origPlay.apply(this, arguments);
    };
    document.addEventListener(
      "pointerdown",
      () => { window.__allowUnmutedPlay = true; },
      { capture: true, passive: true }
    );
    document.addEventListener(
      "keydown",
      () => { window.__allowUnmutedPlay = true; },
      { capture: true }
    );
    // Simule le blocage autoplay WebAudio : AudioContext suspendu et
    // resume() rejeté tant qu'aucun geste utilisateur n'a eu lieu.
    window.__audioAutoplayMock = { gestureSeen: false, blockedCount: 0 };
    const OrigAC = window.AudioContext;
    if (OrigAC) {
      const WrappedAC = function (...args) {
        const ac = new OrigAC(...args);
        let fakeState = 'suspended';
        const origResume = ac.resume ? ac.resume.bind(ac) : () => Promise.resolve();
        const origSuspend = ac.suspend ? ac.suspend.bind(ac) : () => Promise.resolve();
        const origClose = ac.close ? ac.close.bind(ac) : () => Promise.resolve();
        Object.defineProperty(ac, 'state', { configurable: true, get: () => fakeState });
        ac.resume = function () {
          if (!window.__audioAutoplayMock.gestureSeen) {
            window.__audioAutoplayMock.blockedCount += 1;
            return Promise.reject(new DOMException('blocked by autoplay policy', 'NotAllowedError'));
          }
          fakeState = 'running';
          return origResume().catch(() => {}).then(() => {
            fakeState = 'running';
            try { ac.dispatchEvent(new Event('statechange')); } catch (_) {}
          });
        };
        ac.suspend = function () {
          fakeState = 'suspended';
          return origSuspend().catch(() => {});
        };
        ac.close = function () {
          fakeState = 'closed';
          return origClose().catch(() => {});
        };
        return ac;
      };
      WrappedAC.prototype = OrigAC.prototype;
      window.AudioContext = WrappedAC;
    }
    document.addEventListener(
      "pointerdown",
      () => { window.__audioAutoplayMock.gestureSeen = true; },
      { capture: true, passive: true }
    );
    document.addEventListener(
      "keydown",
      () => { window.__audioAutoplayMock.gestureSeen = true; },
      { capture: true }
    );
  });
  await viewer.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await viewer.waitForFunction(
    () => window.__gshineGames && window.__gshineGames().total === 1,
    null,
    { timeout: 15000 }
  );
  out.steps.viewerIdle = await viewer.evaluate(() => ({
    state: window.__gshineState(),
    video: window.__gshineVideoUi(),
    wsCount: window.__wsCount,
  }));

  const ctxLauncher = await browser.newContext({ viewport: { width: 1000, height: 650 } });
  const launcher = await ctxLauncher.newPage();
  launcher.on('pageerror', (e) => errors.push('launcher: ' + e.message));
  await launcher.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await launcher.waitForFunction(
    () => window.__gshineGames && window.__gshineGames().total === 1 &&
      document.querySelectorAll('.game-row').length === 1,
    null,
    { timeout: 15000 }
  );
  await launcher.locator('.game-row').first().click();
  await launcher.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  await launcher.waitForFunction(
    () => window.__gshineLaunchUi().currentGame !== null,
    null,
    { timeout: 30000 }
  );

  // Le spectateur oisif doit découvrir le jeu par polling et se connecter.
  await viewer.waitForFunction(
    () => {
      const ui = window.__gshineVideoUi();
      return ui.state === 'playing' && (ui.frames || 0) > 3;
    },
    null,
    { timeout: 15000 }
  );
  await sleep(350);
  const first = await viewer.evaluate(() => ({
    state: window.__gshineState(),
    video: window.__gshineVideoUi(),
    audio: window.__gshineAudioState(),
    launch: window.__gshineLaunchUi(),
    wsCount: window.__wsCount,
    connectDisabled: document.getElementById('connectBtn')?.disabled,
  }));
  await viewer.waitForFunction(
    (n) => (window.__gshineVideoUi().frames || 0) > n + 5,
    first.video.frames,
    { timeout: 10000 }
  );
  const later = await viewer.evaluate(() => ({
    video: window.__gshineVideoUi(),
    audio: window.__gshineAudioState(),
    statusText: document.getElementById('status')?.textContent || '',
    unmutedPlayBlocked: window.__unmutedPlayBlocked,
  }));
  first.unmutedPlayBlocked = await viewer.evaluate(() => window.__unmutedPlayBlocked);
  out.steps.viewerAuto = first;
  out.steps.viewerLater = later;

  // Un clic sur 🔊 pendant le blocage autoplay débloque le son sans le couper.
  await viewer.click('#audioBtn');
  await viewer.waitForFunction(
    () => window.__gshineAudioState().wsAudioCtxState === 'running',
    null,
    { timeout: 5000 }
  );
  await sleep(250);
  out.steps.afterGesture = await viewer.evaluate(() => ({
    ...window.__gshineVideoUi(),
    audio: window.__gshineAudioState(),
    mock: window.__audioAutoplayMock,
    transport: window.__gshineTransport(),
  }));

  // Un seul jeu lancé, malgré le second spectateur.
  out.steps.launcher = await launcher.evaluate(() => ({
    launch: window.__gshineLaunchUi(),
    video: window.__gshineVideoUi(),
  }));
  await launcher.click('#stopBtn');
  await viewer.waitForFunction(
    () => {
      const ui = window.__gshineVideoUi();
      return ui.state === 'stopped';
    },
    null,
    { timeout: 15000 }
  );
  out.steps.afterStop = await viewer.evaluate(() => ({
    state: window.__gshineState(),
    video: window.__gshineVideoUi(),
  }));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { await browser.close(); } catch (_) {}
}
console.log('MULTIVIEW_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
