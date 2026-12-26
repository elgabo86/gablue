// Client Playwright de la preuve TK-14 : indicateur de manette + manette
// tactile (souris, multi-touch synthétique, masquage, détection manette).
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.TOUCHPAD_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function status() {
  const r = await fetch(base + '/api/status');
  return r.json();
}

async function waitStatus(pred, timeout = 5000) {
  const deadline = Date.now() + timeout;
  let last = null;
  while (Date.now() < deadline) {
    last = await status();
    if (pred(last)) return last;
    await sleep(50);
  }
  return last;
}

async function padLog(page) {
  return page.evaluate(() => (window.__padSendLog || []).slice());
}

async function snap(page) {
  return page.evaluate(() => {
    const s = window.__gshineTouchPadState();
    const tp = document.getElementById('touchPad');
    const rect = tp ? tp.getBoundingClientRect() : null;
    return {
      ...s,
      padsText: (document.getElementById('padsList') || {}).textContent || '',
      pressedButtons: document.querySelectorAll('#touchPad .tpBtn.pressed').length,
      activeSticks: document.querySelectorAll('#touchPad .tpStick.active').length,
      touchRect: rect
        ? { x: Math.round(rect.x), y: Math.round(rect.y), w: Math.round(rect.width), h: Math.round(rect.height) }
        : null,
    };
  });
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));
await page.addInitScript(() => {
  window.__padSendLog = [];
  window.__fakeGamepads = [];
  navigator.getGamepads = () => window.__fakeGamepads;
  const OrigWS = window.WebSocket;
  window.WebSocket = class extends OrigWS {
    send(data) {
      try {
        const m = JSON.parse(data);
        if (m && (m.t === 'pad' || m.t === 'pad_reset')) window.__padSendLog.push(m);
      } catch (_) {}
      return super.send(data);
    }
  };
});

const out = { pageErrors, shots: {}, steps: {} };
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshineTouchPadState && window.__gshineState && window.__gshineGames,
    null,
    { timeout: 15000 }
  );
  await sleep(250);
  out.steps.initialHidden = await snap(page);
  await page.screenshot({ path: path.join(shotDir, 'tk14-touchpad.png') });
  out.shots.desktop = path.join(shotDir, 'tk14-touchpad.png');
  // PC : tactile masquée par défaut, affichage manuel via le bouton.
  await page.click('#touchPadBtn');
  await sleep(150);
  out.steps.initial = await snap(page);

  await page.click('#connectBtn');
  await page.waitForFunction(() => window.__gshineState().ws === 1, null, { timeout: 15000 });
  await sleep(300);
  // Tactile auto visible mais non utilisée : aucun slot global réservé.
  out.steps.beforeTouchStatus = await status();
  await page.evaluate(() => { window.__padSendLog = []; });

  // Bouton A à la souris.
  const boxA = await page.locator('#touchPad [data-tp-btn="0"]').boundingBox();
  await page.mouse.move(boxA.x + boxA.width / 2, boxA.y + boxA.height / 2);
  await page.mouse.down();
  await sleep(100);
  out.steps.buttonADown = { state: await snap(page), log: await padLog(page) };
  await page.mouse.up();
  await sleep(100);
  out.steps.buttonAUp = { state: await snap(page), log: await padLog(page) };
  out.steps.afterTouchStatus = await waitStatus((s) =>
    (s.pad_roster || []).some((e) => e.key === 'touchpad' && e.slot === 1)
  );

  // Stick gauche à la souris : drag vers haut-droite.
  const boxStick = await page.locator('#touchPad [data-tp-stick="left"]').boundingBox();
  const scx = boxStick.x + boxStick.width / 2;
  const scy = boxStick.y + boxStick.height / 2;
  await page.mouse.move(scx, scy);
  await page.mouse.down();
  await page.mouse.move(scx + boxStick.width * 0.36, scy - boxStick.height * 0.36, { steps: 4 });
  await sleep(100);
  out.steps.stickDrag = {
    state: await snap(page),
    log: await padLog(page),
    knob: await page.evaluate(() => {
      const k = document.querySelector('#touchPad [data-tp-stick="left"] .tpKnob');
      return k ? k.style.transform : null;
    }),
  };
  await page.mouse.up();
  await sleep(100);
  out.steps.stickUp = { state: await snap(page), log: await padLog(page) };

  // Multi-touch synthétique : A + B + LT simultanés, puis relâchements partiels.
  out.steps.multiDown = await page.evaluate(() => {
    const fire = (sel, type, pointerId) => {
      const el = document.querySelector(sel);
      const r = el.getBoundingClientRect();
      el.dispatchEvent(
        new PointerEvent(type, {
          bubbles: true,
          cancelable: true,
          pointerId,
          pointerType: 'touch',
          isPrimary: pointerId === 21,
          button: 0,
          buttons: type === 'pointerup' ? 0 : 1,
          clientX: r.left + r.width / 2,
          clientY: r.top + r.height / 2,
        })
      );
    };
    fire('#touchPad [data-tp-btn="0"]', 'pointerdown', 21);
    fire('#touchPad [data-tp-btn="1"]', 'pointerdown', 22);
    fire('#touchPad [data-tp-btn="6"]', 'pointerdown', 23);
    return { state: window.__gshineTouchPadState(), log: window.__padSendLog.slice(-5) };
  });
  out.steps.multiPartialUp = await page.evaluate(() => {
    const el = document.querySelector('#touchPad [data-tp-btn="0"]');
    const r = el.getBoundingClientRect();
    el.dispatchEvent(
      new PointerEvent('pointerup', {
        bubbles: true,
        cancelable: true,
        pointerId: 21,
        pointerType: 'touch',
        button: 0,
        buttons: 0,
        clientX: r.left + r.width / 2,
        clientY: r.top + r.height / 2,
      })
    );
    return { state: window.__gshineTouchPadState(), log: window.__padSendLog.slice(-3) };
  });
  out.steps.multiUp = await page.evaluate(() => {
    const fire = (sel, type, pointerId) => {
      const el = document.querySelector(sel);
      const r = el.getBoundingClientRect();
      el.dispatchEvent(
        new PointerEvent(type, {
          bubbles: true,
          cancelable: true,
          pointerId,
          pointerType: 'touch',
          button: 0,
          buttons: 0,
          clientX: r.left + r.width / 2,
          clientY: r.top + r.height / 2,
        })
      );
    };
    fire('#touchPad [data-tp-btn="1"]', 'pointerup', 22);
    fire('#touchPad [data-tp-btn="6"]', 'pointerup', 23);
    return { state: window.__gshineTouchPadState(), log: window.__padSendLog.slice(-4) };
  });

  // Croix directionnelle : zone unique 8 directions (coin haut-droit ->
  // up+right, glissement vers le bas -> down seul, relâchement -> zéro).
  out.steps.dpad = await page.evaluate(() => {
    const dpad = document.querySelector('#touchPad .tpDpad');
    const r = dpad.getBoundingClientRect();
    const fire = (type, x, y) =>
      dpad.dispatchEvent(
        new PointerEvent(type, {
          bubbles: true,
          cancelable: true,
          pointerId: 41,
          pointerType: 'touch',
          button: 0,
          buttons: type === 'pointerup' ? 0 : 1,
          clientX: x,
          clientY: y,
        })
      );
    fire('pointerdown', r.right - r.width * 0.12, r.top + r.height * 0.12);
    const diag = window.__gshineTouchPadState().buttons.slice(12, 16);
    fire('pointermove', r.left + r.width / 2, r.bottom - r.height * 0.06);
    const down = window.__gshineTouchPadState().buttons.slice(12, 16);
    fire('pointerup', r.left + r.width / 2, r.bottom - r.height * 0.06);
    const up = window.__gshineTouchPadState().buttons.slice(12, 16);
    return { diag, down, up };
  });

  // Joystick flottant : un appui hors de la base dans la moitié gauche fait
  // apparaître la base sous le doigt (origine relative) et pilote les axes.
  out.steps.floatingStick = await page.evaluate(() => {
    const side = document.querySelector('#touchPad [data-tp-zone="left"]');
    const stick = side.querySelector('[data-tp-stick="left"]');
    const r = side.getBoundingClientRect();
    let x = r.right - 30;
    let y = r.top + r.height * 0.45;
    for (const [fx, fy] of [[0.86, 0.45], [0.7, 0.55], [0.8, 0.3], [0.6, 0.4]]) {
      const tx = r.left + r.width * fx;
      const ty = r.top + r.height * fy;
      const el = document.elementFromPoint(tx, ty);
      if (el === side || (el && el.closest && el.closest('[data-tp-zone]') === side)) {
        x = tx;
        y = ty;
        break;
      }
    }
    const fire = (type, px, py) =>
      side.dispatchEvent(
        new PointerEvent(type, {
          bubbles: true,
          cancelable: true,
          pointerId: 42,
          pointerType: 'touch',
          button: 0,
          buttons: type === 'pointerup' ? 0 : 1,
          clientX: px,
          clientY: py,
        })
      );
    fire('pointerdown', x, y);
    const down = {
      active: stick.classList.contains('active'),
      transform: stick.style.transform,
      axes: window.__gshineTouchPadState().axes.slice(0, 2),
    };
    fire('pointermove', x + 38, y - 18);
    const moved = {
      axes: window.__gshineTouchPadState().axes.slice(0, 2),
      knob: (stick.querySelector('.tpKnob') || { style: {} }).style.transform || '',
    };
    fire('pointerup', x + 38, y - 18);
    const up = {
      active: stick.classList.contains('active'),
      transform: stick.style.transform,
      axes: window.__gshineTouchPadState().axes.slice(0, 2),
    };
    return { point: { x, y }, down, moved, up };
  });

  // Retour en mode auto (sans choix manuel) après rechargement : sur PC la
  // tactile reste masquée par défaut, même sans manette physique.
  await page.click('#touchPadBtn');
  await page.evaluate(() => localStorage.removeItem('gshine.touchPad'));
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshineTouchPadState && window.__gshineState,
    null,
    { timeout: 15000 }
  );
  await sleep(300);
  out.steps.afterReloadAuto = await snap(page);
  await page.click('#connectBtn');
  await page.waitForFunction(() => window.__gshineState().ws === 1, null, { timeout: 15000 });
  await sleep(200);

  // Manette physique simulée : la tactile doit rester masquée automatiquement.
  await page.evaluate(() => {
    window.__fakeGamepads = [
      {
        index: 0,
        id: '054c-09cc-Wireless Controller',
        connected: true,
        mapping: 'standard',
        axes: [0, 0, 0, 0],
        buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })),
        vibrationActuator: { playEffect: () => Promise.resolve('complete'), reset: () => Promise.resolve('complete') },
      },
    ];
    window.dispatchEvent(new Event('gamepadconnected'));
  });
  await page.waitForFunction(
    () => window.__gshineTouchPadState().physical === 1,
    null,
    { timeout: 3000 }
  ).catch(() => {});
  await sleep(150);
  out.steps.physical = await snap(page);

  // Activation manuelle malgré la manette physique (slot tactile = 2).
  await page.click('#touchPadBtn');
  await sleep(150);
  out.steps.manualWithPhysical = await snap(page);
  await page.evaluate(() => { window.__padSendLog = []; });
  const boxA2 = await page.locator('#touchPad [data-tp-btn="0"]').boundingBox();
  await page.mouse.move(boxA2.x + boxA2.width / 2, boxA2.y + boxA2.height / 2);
  await page.mouse.down();
  await sleep(100);
  out.steps.manualPhysicalPadMsg = await padLog(page);
  out.steps.manualPhysicalStatus = await waitStatus((s) => {
    const pads = s.pads || {};
    return '1' in pads && '2' in pads;
  });
  await page.mouse.up();
  await sleep(80);

  // Masquage manuel, puis déconnexion de la manette physique : reste masquée.
  await page.click('#touchPadBtn');
  await sleep(120);
  out.steps.manualHidden = await snap(page);
  await page.evaluate(() => {
    window.__fakeGamepads = [];
    window.dispatchEvent(new Event('gamepaddisconnected'));
  });
  await page.waitForFunction(
    () => window.__gshineTouchPadState().physical === 0,
    null,
    { timeout: 3000 }
  ).catch(() => {});
  await sleep(150);
  out.steps.physicalGone = await snap(page);

  // Masquée manuellement : la persistance off est conservée au rechargement,
  // puis réaffichage via le bouton.
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineTouchPadState, null, { timeout: 15000 });
  await sleep(300);
  out.steps.persisted = await snap(page);
  await page.click('#touchPadBtn');
  await sleep(150);
  out.steps.restored = await snap(page);
  await page.click('#connectBtn');
  await page.waitForFunction(() => window.__gshineState().ws === 1, null, { timeout: 15000 });
  await sleep(250);

  // Relâchement propre au blur.
  await page.evaluate(() => { window.__padSendLog = []; });
  out.steps.blur = await page.evaluate(() => {
    const el = document.querySelector('#touchPad [data-tp-btn="0"]');
    const r = el.getBoundingClientRect();
    const opts = {
      bubbles: true,
      cancelable: true,
      pointerId: 31,
      pointerType: 'touch',
      button: 0,
      buttons: 1,
      clientX: r.left + r.width / 2,
      clientY: r.top + r.height / 2,
    };
    el.dispatchEvent(new PointerEvent('pointerdown', opts));
    const before = window.__gshineTouchPadState();
    window.dispatchEvent(new Event('blur'));
    return { before, after: window.__gshineTouchPadState(), log: window.__padSendLog.slice(-4) };
  });

  // Vue mobile : contrôles lisibles et dans l'écran.
  await page.setViewportSize({ width: 390, height: 844 });
  await sleep(250);
  await page.evaluate(() => document.querySelector("main").scrollIntoView({ block: "end" }));
  await sleep(150);
  out.steps.mobile = await page.evaluate(() => {
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const controls = Array.from(document.querySelectorAll('#touchPad .tpBtn, #touchPad .tpStick'));
    const rects = controls.map((el) => {
      const r = el.getBoundingClientRect();
      return { w: r.width, h: r.height, left: r.left, top: r.top, right: r.right, bottom: r.bottom };
    });
    return {
      viewport: { vw, vh },
      state: window.__gshineTouchPadState(),
      count: controls.length,
      allVisible: rects.every((r) => r.w > 0 && r.h > 0),
      allInViewport: rects.every(
        (r) => r.left >= -1 && r.top >= -1 && r.right <= vw + 1 && r.bottom <= vh + 1
      ),
      noHorizontalOverflow: document.documentElement.scrollWidth <= vw + 1,
      rects,
    };
  });
  await page.screenshot({ path: path.join(shotDir, 'tk14-mobile.png') });
  out.shots.mobile = path.join(shotDir, 'tk14-mobile.png');

  out.serverStatus = await waitStatus((s) => {
    const pads = s.pads || {};
    return '1' in pads && '2' in pads;
  });
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { await browser.close(); } catch (_) {}
}
console.log('TOUCHPAD_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
