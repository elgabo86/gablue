// Client Playwright de la preuve TK-19 : notifications toast animées,
// empilement max 3, échappement, auto-effacement, clic, reduced-motion et
// événements réels (lancement, refus jeu déjà en cours, manettes, vibration,
// arrêt).
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.NOTIFY_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function status() {
  const r = await fetch(base + '/api/status');
  return r.json();
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));
await page.addInitScript(() => {
  window.__fakeGamepads = [];
  navigator.getGamepads = () => window.__fakeGamepads;
  window.__lastWs = null;
  const OrigWS = window.WebSocket;
  window.WebSocket = class extends OrigWS {
    constructor(...args) {
      super(...args);
      if (!/[?&]audio=1(?:&|$)/.test(String(args[0] || ''))) window.__lastWs = this;
    }
  };
});

const out = { pageErrors, shots: {}, steps: {} };
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshineNotify && window.__gshineToastsState && window.__gshineGames,
    null,
    { timeout: 15000 }
  );
  await page.waitForFunction(
    () => window.__gshineGames().total === 1 && document.querySelectorAll('.game-row').length === 1,
    null,
    { timeout: 15000 }
  );
  await sleep(200);

  out.steps.container = await page.evaluate(() => {
    const el = document.getElementById('toasts');
    const cs = el ? getComputedStyle(el) : null;
    return {
      exists: !!el,
      ariaLive: el ? el.getAttribute('aria-live') : null,
      position: cs ? cs.position : null,
      pointerEvents: cs ? cs.pointerEvents : null,
      state: window.__gshineToastsState(),
    };
  });

  // 1. Échappement strict + animation d'entrée.
  out.steps.escaped = await page.evaluate(() => {
    const id = window.__gshineNotify('<b>inject</b> & "x"', {
      title: 'Essai <i>titre</i>',
      kind: 'info',
      duration: 600,
    });
    const el = document.querySelector('#toasts .toast');
    const cs = el ? getComputedStyle(el) : null;
    return {
      id,
      state: window.__gshineToastsState(),
      domText: el ? el.querySelector('.toast-text').textContent : null,
      domTitle: el ? el.querySelector('.toast-title').textContent : null,
      hasBoldElement: !!(el && el.querySelector('b')),
      hasItalicElement: !!(el && el.querySelector('i')),
      role: el ? el.getAttribute('role') : null,
      animationName: cs ? cs.animationName : null,
      animationDuration: cs ? cs.animationDuration : null,
    };
  });
  // Auto-effacement (600 ms + 220 ms de sortie).
  await sleep(1100);
  out.steps.afterAutoDismiss = await page.evaluate(() => ({
    state: window.__gshineToastsState(),
    domCount: document.querySelectorAll('#toasts .toast').length,
  }));

  // 2. Effacement au clic avec animation de sortie.
  await page.evaluate(() => {
    window.__gshineNotify('Cliquer pour fermer', { title: 'Clic', kind: 'warning', duration: 5000 });
  });
  await sleep(80);
  await page.locator('#toasts .toast').click();
  out.steps.leaving = await page.evaluate(() => {
    const el = document.querySelector('#toasts .toast');
    const cs = el ? getComputedStyle(el) : null;
    return {
      state: window.__gshineToastsState(),
      hasLeavingClass: !!(el && el.classList.contains('toast-leaving')),
      animationName: cs ? cs.animationName : null,
    };
  });
  await sleep(320);
  out.steps.afterClickDismiss = await page.evaluate(() => ({
    state: window.__gshineToastsState(),
    domCount: document.querySelectorAll('#toasts .toast').length,
  }));

  // 3. Empilement : 3 maximum, la plus ancienne est évincée.
  out.steps.stack = await page.evaluate(() => {
    window.__gshineClearToasts(true);
    const kinds = ['success', 'warning', 'error', 'info'];
    kinds.forEach((kind, i) => {
      window.__gshineNotify('Message ' + i, { title: 'Titre ' + i, kind, duration: 5000 });
    });
    return {
      state: window.__gshineToastsState(),
      domCount: document.querySelectorAll('#toasts .toast').length,
    };
  });

  // 4. prefers-reduced-motion : aucune animation.
  await page.evaluate(() => window.__gshineClearToasts(true));
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.evaluate(() => {
    window.__gshineNotify('Mouvement réduit', { title: 'Calme', kind: 'info', duration: 5000 });
  });
  out.steps.reducedMotion = await page.evaluate(() => {
    const el = document.querySelector('#toasts .toast');
    const cs = el ? getComputedStyle(el) : null;
    return {
      animationName: cs ? cs.animationName : null,
      animationDuration: cs ? cs.animationDuration : null,
    };
  });
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.evaluate(() => window.__gshineClearToasts(true));

  // 5. Événement réel : lancement du jeu.
  await page.locator('.game-row').first().click();
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  await page.waitForFunction(
    () => {
      const v = window.__gshineVideoUi();
      return v.state === 'playing' && (v.frames || 0) > 5;
    },
    null,
    { timeout: 30000 }
  );
  await page.waitForFunction(
    () => window.__gshineToastsState().items.some((t) => t.title === 'Jeu lancé'),
    null,
    { timeout: 10000 }
  );
  out.steps.launchToast = await page.evaluate(() => {
    const state = window.__gshineToastsState();
    const item = state.items.find((t) => t.title === 'Jeu lancé');
    const els = Array.from(document.querySelectorAll('#toasts .toast'));
    const titleEls = els.map((el) => (el.querySelector('.toast-title') || {}).textContent || '');
    const idx = titleEls.indexOf('Jeu lancé');
    const el = idx >= 0 ? els[idx] : null;
    const cs = el ? getComputedStyle(el) : null;
    return {
      item,
      animationName: cs ? cs.animationName : null,
      role: el ? el.getAttribute('role') : null,
      state,
    };
  });
  await page.screenshot({ path: path.join(shotDir, 'tk19-toast-launch.png') });
  out.shots.launch = path.join(shotDir, 'tk19-toast-launch.png');

  // 6. Erreur de lancement côté serveur : on envoie un launch vers un jeu
  // inexistant sur le WebSocket de la page (le serveur répond error).
  await page.evaluate(() => window.__gshineClearToasts(true));
  out.steps.refusal = await page.evaluate(async () => {
    window.__lastWs.send(
      JSON.stringify({
        t: 'launch',
        path: '/tmp/jeu-inexistant.lgp',
        fps: 30,
        size: '640x360',
        quality: 'medium',
        mangohud: false,
      })
    );
    const deadline = Date.now() + 5000;
    while (Date.now() < deadline) {
      const s = window.__gshineToastsState();
      if (s.items.some((t) => t.title === 'Erreur de lancement')) break;
      await new Promise((r) => setTimeout(r, 50));
    }
    const state = window.__gshineToastsState();
    return { item: state.items.find((t) => t.title === 'Erreur de lancement') || null, state };
  });

  // 7. Manettes : permutation → notification.
  await page.evaluate(() => window.__gshineClearToasts(true));
  await page.evaluate(() => {
    const fakePad = (index, id) => ({
      index,
      id,
      connected: true,
      mapping: 'standard',
      axes: [0, 0, 0, 0],
      buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })),
      vibrationActuator: {
        playEffect: () => Promise.resolve('complete'),
        reset: () => Promise.resolve('complete'),
      },
    });
    window.__fakeGamepads = [
      fakePad(0, '054c-09cc-Manette A'),
      fakePad(1, '054c-09cc-Manette B'),
    ];
  });
  await sleep(300);
  await page.evaluate(() => window.__gshineReorderPad(0, 1));
  await sleep(100);
  out.steps.reorder = await page.evaluate(() => ({
    order: window.__gshinePadOrder(),
    state: window.__gshineToastsState(),
  }));
  await page.evaluate(() => {
    window.__fakeGamepads = [];
  });
  await sleep(250);

  // 8. Vibration désactivée → notification.
  await page.evaluate(() => window.__gshineClearToasts(true));
  await page.evaluate(() => window.__gshineSetRumble(false));
  await sleep(80);
  out.steps.rumbleOff = await page.evaluate(() => window.__gshineToastsState());
  await page.evaluate(() => window.__gshineSetRumble(true));

  // 9. Arrêt manuel → notification.
  await page.evaluate(() => window.__gshineClearToasts(true));
  await page.click('#stopBtn');
  await page.waitForFunction(
    () => window.__gshineToastsState().items.some((t) => t.title === 'Jeu arrêté'),
    null,
    { timeout: 10000 }
  );
  out.steps.stopToast = await page.evaluate(() => window.__gshineToastsState());
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      return l.currentGame === null && l.launchDisabled === false;
    },
    null,
    { timeout: 15000 }
  );
  out.statusStopped = await status();
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { await browser.close(); } catch (_) {}
}
console.log('NOTIFY_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
