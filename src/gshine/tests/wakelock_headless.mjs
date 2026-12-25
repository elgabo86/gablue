// Preuve headless : maintien de l'écran allumé pendant une partie
// (Screen Wake Lock) — demande en jeu, libération à l'arrêt, reprise au
// retour visible, et absence d'erreur si l'API n'existe pas.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');
const base = process.env.TEST_BASE;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(cond, msg) {
  console.log((cond ? 'OK   ' : 'FAIL ') + msg);
  if (!cond) failures.push(msg);
}

const browser = await chromium.launch({ headless: true, args: ['--no-sandbox', '--disable-dev-shm-usage'] });
const pageErrors = [];
const out = { failures, pageErrors, steps: {} };
try {
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => pageErrors.push(e.message));
  await page.addInitScript(() => {
    window.__fakeGamepads = [];
    navigator.getGamepads = () => window.__fakeGamepads;
    window.__wakeLog = [];
    const fakeWakeLock = {
      request: async (type) => {
        window.__wakeLog.push('request:' + type);
        const sentinel = {
          released: false,
          listeners: [],
          release: async () => {
            if (sentinel.released) return;
            sentinel.released = true;
            window.__wakeLog.push('release');
            for (const fn of sentinel.listeners) fn();
          },
          addEventListener: (_name, fn) => sentinel.listeners.push(fn),
        };
        window.__wakeSentinel = sentinel;
        return sentinel;
      },
    };
    try {
      Object.defineProperty(navigator, 'wakeLock', { value: fakeWakeLock, configurable: true });
    } catch (_) {
      Object.defineProperty(Navigator.prototype, 'wakeLock', { get: () => fakeWakeLock, configurable: true });
    }
  });
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineWakeLockState && window.__gshineSetVideoUi, null, { timeout: 15000 });
  await sleep(150);

  out.steps.idle = await page.evaluate(() => window.__gshineWakeLockState());
  check(out.steps.idle.supported === true && out.steps.idle.wanted === false && out.steps.idle.active === false, 'au repos : aucune demande de maintien');

  await page.evaluate(() => window.__gshineSetVideoUi('waiting', 'Connexion', ''));
  await sleep(100);
  out.steps.waiting = await page.evaluate(() => ({ state: window.__gshineWakeLockState(), log: window.__wakeLog.slice() }));
  check(
    out.steps.waiting.state.wanted === true && out.steps.waiting.state.active === true && out.steps.waiting.log.includes('request:screen'),
    'lancement/attente : demande Screen Wake Lock : ' + JSON.stringify(out.steps.waiting)
  );

  await page.evaluate(() => window.__gshineSetVideoUi('playing', '', ''));
  await sleep(100);
  out.steps.playing = await page.evaluate(() => window.__gshineWakeLockState());
  check(out.steps.playing.active === true && out.steps.playing.acquiredCount === 1, 'en jeu : un seul verrou actif : ' + JSON.stringify(out.steps.playing));

  await page.evaluate(() => window.__gshineSetVideoUi('stopped', 'Arrêté', ''));
  await sleep(100);
  out.steps.stopped = await page.evaluate(() => ({
    state: window.__gshineWakeLockState(),
    released: window.__wakeSentinel ? window.__wakeSentinel.released : null,
  }));
  check(out.steps.stopped.state.active === false && out.steps.stopped.state.wanted === false && out.steps.stopped.released === true, 'arrêt du jeu : verrou libéré : ' + JSON.stringify(out.steps.stopped));

  await page.evaluate(() => window.__gshineSetVideoUi('playing', '', ''));
  await sleep(100);
  await page.evaluate(() => {
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
    document.dispatchEvent(new Event('visibilitychange'));
  });
  await sleep(80);
  out.steps.hidden = await page.evaluate(() => ({
    state: window.__gshineWakeLockState(),
    released: window.__wakeSentinel ? window.__wakeSentinel.released : null,
  }));
  check(out.steps.hidden.state.active === false && out.steps.hidden.released === true, 'onglet caché : verrou libéré : ' + JSON.stringify(out.steps.hidden));
  await page.evaluate(() => {
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => false });
    document.dispatchEvent(new Event('visibilitychange'));
  });
  await sleep(100);
  out.steps.visible = await page.evaluate(() => window.__gshineWakeLockState());
  check(out.steps.visible.active === true && out.steps.visible.acquiredCount === 3, 'retour visible en jeu : verrou redemandé : ' + JSON.stringify(out.steps.visible));
  await ctx.close();

  // Navigateur sans API Wake Lock : aucun crash, état supported=false.
  const ctx2 = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  const page2 = await ctx2.newPage();
  page2.on('pageerror', (e) => pageErrors.push('sans-api: ' + e.message));
  await page2.addInitScript(() => {
    try {
      Object.defineProperty(navigator, 'wakeLock', { value: undefined, configurable: true });
    } catch (_) {}
  });
  await page2.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page2.waitForFunction(() => window.__gshineWakeLockState && window.__gshineSetVideoUi, null, { timeout: 15000 });
  await page2.evaluate(() => window.__gshineSetVideoUi('playing', '', ''));
  await sleep(100);
  out.steps.unsupported = await page2.evaluate(() => window.__gshineWakeLockState());
  check(out.steps.unsupported.supported === false && out.steps.unsupported.active === false && !out.steps.unsupported.error, 'API absente : ignorée sans erreur : ' + JSON.stringify(out.steps.unsupported));
  await ctx2.close();
} catch (e) {
  pageErrors.push('script: ' + (e && e.stack ? e.stack : String(e)));
}
check(pageErrors.length === 0, 'aucune erreur JS page : ' + JSON.stringify(pageErrors));
await browser.close();
console.log('WAKELOCK_JSON ' + JSON.stringify(out));
process.exit(failures.length ? 1 : 0);
