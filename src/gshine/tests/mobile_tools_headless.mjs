// Preuve headless TK-41 (sans jeu/gamescope) : boutons flottants mobile pour
// masquer la manette tactile et basculer portrait/paysage, plein écran mobile
// conservant manette + outils.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');
const base = process.env.TEST_BASE;
const shotDir = process.env.MOBILE_TOOLS_SHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(cond, msg) {
  console.log((cond ? 'OK   ' : 'FAIL ') + msg);
  if (!cond) failures.push(msg);
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const ctx = await browser.newContext({
  viewport: { width: 390, height: 844 },
  hasTouch: true,
  isMobile: true,
  deviceScaleFactor: 1,
});
const page = await ctx.newPage();
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));
await page.addInitScript(() => {
  window.__fakeGamepads = [];
  navigator.getGamepads = () => window.__fakeGamepads;
  window.__orientationLog = [];
  window.__orientationUnlocks = 0;
  window.__wsLog = [];
  const OrigWS = window.WebSocket;
  window.WebSocket = class extends OrigWS {
    send(data) {
      try { window.__wsLog.push(JSON.parse(data)); } catch (_) {}
      return super.send(data);
    }
  };
  try {
    const mockOrientation = {
      get type() {
        return window.innerWidth >= window.innerHeight ? 'landscape-primary' : 'portrait-primary';
      },
      lock: (target) => {
        window.__orientationLog.push(target);
        return Promise.resolve();
      },
      unlock: () => {
        window.__orientationUnlocks += 1;
        return Promise.resolve();
      },
      addEventListener: () => {},
      removeEventListener: () => {},
    };
    Object.defineProperty(screen, 'orientation', {
      configurable: true,
      get: () => mockOrientation,
    });
  } catch (_) {}
});

async function snap(p) {
  return p.evaluate(() => {
    const rect = (sel) => {
      const el = document.querySelector(sel);
      if (!el) return null;
      const r = el.getBoundingClientRect();
      const cs = getComputedStyle(el);
      return {
        x: Math.round(r.x),
        y: Math.round(r.y),
        w: Math.round(r.width),
        h: Math.round(r.height),
        visible: cs.display !== 'none' && cs.visibility !== 'hidden' && !el.hidden,
      };
    };
    const controls = Array.from(document.querySelectorAll('#touchPad .tpBtn, #touchPad .tpStick')).map((el) => {
      const r = el.getBoundingClientRect();
      return { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
    });
    return {
      vw: window.innerWidth,
      vh: window.innerHeight,
      overflowX: document.documentElement.scrollWidth > window.innerWidth + 1,
      overflowY: document.documentElement.scrollHeight > window.innerHeight + 1,
      header: rect('header'),
      main: rect('main'),
      touchPad: rect('#touchPad'),
      tools: rect('#mobileHeaderTools'),
      rotateBtn: rect('#rotateBtn'),
      touchPadFloatBtn: rect('#touchPadFloatBtn'),
      mobileGameBtn: rect('#mobileGameBtn'),
      keyboardBtn: rect('#keyboardBtn'),
      mobileKeyboard: rect('#mobileKeyboard'),
      keyboard: window.__gshineMobileKeyboardState ? window.__gshineMobileKeyboardState() : null,
      canvas: rect('#wsCanvas'),
      controlsAllInViewport: controls.every(
        (c) => c.left >= 0 && c.top >= 0 && c.right <= window.innerWidth + 1 && c.bottom <= window.innerHeight + 1
      ),
      orientationLog: window.__orientationLog.slice(),
      orientationUnlocks: window.__orientationUnlocks,
      touch: window.__gshineTouchPadState(),
      ui: window.__gshineMobileUiState(),
      panels: window.__gshinePanelsState(),
      padIndicatorRemoved: !document.getElementById('padIndicator') && !document.getElementById('padIndicatorToggle'),
      padStatusInPanel: (() => {
        const el = document.getElementById('padStatus');
        return el && !!el.closest('#padsPanel') ? { text: el.textContent, visible: el.getBoundingClientRect().height > 0 } : null;
      })(),
      transport: window.__gshineTransport ? window.__gshineTransport() : null,
      gamepadStyle: (() => {
        const faces = ['0', '1', '2', '3'].map((id) => {
          const el = document.querySelector(`#touchPad .tpFace [data-tp-btn="${id}"]`);
          if (!el) return null;
          const cs = getComputedStyle(el);
          return { id, bg: cs.backgroundImage, radius: cs.borderRadius, color: cs.color, w: Math.round(el.getBoundingClientRect().width) };
        });
        const stick = document.querySelector('#touchPad .tpStick');
        const knob = document.querySelector('#touchPad .tpKnob');
        const dpad = document.querySelector('#touchPad .tpDpad [data-tp-btn="12"]');
        const trig = document.querySelector('#touchPad .tpTriggers [data-tp-btn="6"]');
        return {
          faces,
          stickBg: stick ? getComputedStyle(stick).backgroundImage : null,
          stickRadius: stick ? getComputedStyle(stick).borderRadius : null,
          knobBg: knob ? getComputedStyle(knob).backgroundImage : null,
          dpadRadius: dpad ? getComputedStyle(dpad).borderRadius : null,
          trigRadius: trig ? getComputedStyle(trig).borderRadius : null,
        };
      })(),
      badge: (() => {
        const b = document.getElementById('transportBadge');
        if (!b) return null;
        const cs = getComputedStyle(b);
        return { hidden: b.hidden, text: b.textContent, display: cs.display, visible: cs.display !== 'none' && !b.hidden };
      })(),
    };
  });
}

const out = { failures, pageErrors, shots: {}, steps: {} };
try {
  await page.goto(base + '/?transport=ws', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshineMobileUiState && window.__gshineTouchPadState,
    null,
    { timeout: 15000 }
  );
  await sleep(300);
  out.steps.initial = await snap(page);
  check(out.steps.initial.ui.mobileLayout === true, 'layout mobile actif');
  check(out.steps.initial.ui.portrait === true, 'portrait initial');
  check(
    out.steps.initial.tools.visible &&
      out.steps.initial.rotateBtn.visible &&
      out.steps.initial.touchPadFloatBtn.visible &&
      out.steps.initial.mobileGameBtn.visible &&
      out.steps.initial.keyboardBtn.visible,
    'boutons flottants visibles (jeu + clavier + rotation + manette) : ' + JSON.stringify(out.steps.initial.tools)
  );
  check(
    out.steps.initial.padIndicatorRemoved === true &&
      out.steps.initial.padStatusInPanel &&
      out.steps.initial.padStatusInPanel.text.includes('manette : aucune'),
    'TK-51 : indicateur/bouton séparés supprimés, statut dans la section Manettes : ' + JSON.stringify(out.steps.initial.padStatusInPanel)
  );
  check(
    out.steps.initial.ui.mobileGameLabel === 'Jeux' &&
      out.steps.initial.ui.mobileGameExpanded === 'false',
    'bouton jeu flottant : libellé Jeux sans partie en cours : ' + JSON.stringify([out.steps.initial.ui.mobileGameLabel, out.steps.initial.ui.mobileGameExpanded])
  );
  check(
    out.steps.initial.touchPad.visible && out.steps.initial.touch.visible,
    'manette tactile visible au départ'
  );
  const gs = out.steps.initial.gamepadStyle;
  check(
    gs && gs.faces.every((f) => f && f.radius === '50%' && f.w >= 30) &&
      new Set(gs.faces.map((f) => f.bg)).size === 1,
    'manette : 4 boutons A/B/X/Y ronds, palette unie (pas d’arc-en-ciel) : ' + JSON.stringify(gs && gs.faces)
  );
  check(
    gs && /radial-gradient/.test(gs.stickBg || '') && gs.stickRadius === '50%' &&
      /radial-gradient/.test(gs.knobBg || '') &&
      gs.dpadRadius && gs.trigRadius,
    'manette : sticks/boutons stylés (dégradés sobres, coins arrondis)'
  );
  check(
    out.steps.initial.transport &&
      out.steps.initial.transport.requested === 'ws' &&
      out.steps.initial.badge &&
      out.steps.initial.badge.hidden === true &&
      out.steps.initial.badge.text === '' &&
      out.steps.initial.badge.visible === false,
    'badge technique WS+WebCodecs masqué (transport ws demandé) : ' + JSON.stringify(out.steps.initial.badge)
  );

  // Bouton flottant jeu : ouvre le panneau jeux en surimpression, refermable.
  await page.click('#mobileGameBtn');
  await sleep(150);
  out.steps.gamePanelOpen = await snap(page);
  check(
    out.steps.gamePanelOpen.panels.gamesOpen === true &&
      out.steps.gamePanelOpen.ui.mobileGameExpanded === 'true',
    'bouton flottant jeu ouvre le panneau jeux'
  );
  await page.click('#gamesCloseBtn');
  await sleep(150);
  out.steps.gamePanelClosed = await snap(page);
  check(
    out.steps.gamePanelClosed.panels.gamesOpen === false &&
      out.steps.gamePanelClosed.ui.mobileGameExpanded === 'false',
    'croix ferme le sous-menu jeux'
  );

  // TK-53 : clavier tactile mobile → WS key down/up, relâchement à la fermeture.
  await page.click('#connectBtn');
  await page.waitForFunction(() => window.__gshineChatState && window.__gshineChatState().id, null, { timeout: 10000 });
  await sleep(120);
  await page.evaluate(() => { window.__wsLog = []; });
  await page.click('#keyboardBtn');
  await sleep(150);
  out.steps.keyboardOpen = await snap(page);
  check(
    out.steps.keyboardOpen.keyboard.open === true &&
      out.steps.keyboardOpen.keyboard.visible === true &&
      out.steps.keyboardOpen.keyboard.keysCount >= 30 &&
      out.steps.keyboardOpen.mobileKeyboard.visible === true &&
      out.steps.keyboardOpen.keyboardBtn.visible === true &&
      !out.steps.keyboardOpen.overflowX && !out.steps.keyboardOpen.overflowY,
    'bouton clavier mobile ouvre le clavier virtuel (touches, sans débordement) : ' + JSON.stringify(out.steps.keyboardOpen.keyboard)
  );
  out.shots.keyboard = path.join(shotDir, 'tk53-mobile-keyboard.png');
  await page.screenshot({ path: out.shots.keyboard });
  await page.evaluate(() => {
    const fire = (sel, type, id) => {
      const el = document.querySelector(sel);
      const r = el.getBoundingClientRect();
      el.dispatchEvent(new PointerEvent(type, {
        bubbles: true, cancelable: true, pointerId: id, pointerType: 'touch',
        clientX: r.left + r.width / 2, clientY: r.top + r.height / 2,
      }));
    };
    fire('#mobileKeyboard [data-code="ArrowLeft"]', 'pointerdown', 41);
    fire('#mobileKeyboard [data-code="Space"]', 'pointerdown', 42);
    window.__kbHold = window.__gshineMobileKeyboardState();
    fire('#mobileKeyboard [data-code="ArrowLeft"]', 'pointerup', 41);
  });
  await sleep(100);
  out.steps.keyboardTyping = await page.evaluate(() => ({
    hold: window.__kbHold,
    after: window.__gshineMobileKeyboardState(),
    keys: window.__wsLog.filter((m) => m.t === 'key'),
  }));
  check(
    out.steps.keyboardTyping.hold.held.includes('ArrowLeft') &&
      out.steps.keyboardTyping.hold.held.includes('Space') &&
      out.steps.keyboardTyping.keys.some((k) => k.code === 'ArrowLeft' && k.down === true) &&
      out.steps.keyboardTyping.keys.some((k) => k.code === 'Space' && k.down === true),
    'clavier tactile envoie key down (multi-touches) : ' + JSON.stringify(out.steps.keyboardTyping.keys)
  );
  // Fermer le clavier relâche les touches encore tenues.
  await page.click('#keyboardBtn');
  await sleep(120);
  out.steps.keyboardClosed = await snap(page);
  const released = out.steps.keyboardClosed ? await page.evaluate(() =>
    window.__wsLog.filter((m) => m.t === 'key' && m.code === 'Space' && m.down === false)
  ) : [];
  check(
    out.steps.keyboardClosed.keyboard.open === false &&
      out.steps.keyboardClosed.mobileKeyboard.visible === false &&
      out.steps.keyboardClosed.keyboard.held.length === 0 &&
      released.length >= 1,
    'fermeture clavier : touche tenue relâchée (key up) : ' + JSON.stringify(out.steps.keyboardClosed.keyboard)
  );

  await page.click('#touchPadFloatBtn');
  await sleep(150);
  out.steps.padHidden = await snap(page);
  check(
    !out.steps.padHidden.touchPad.visible &&
      out.steps.padHidden.touch.elementHidden === true &&
      out.steps.padHidden.touch.floatBtnExpanded === 'false' &&
      !out.steps.padHidden.ui.touchPadVisible,
    'bouton flottant masque la manette tactile'
  );
  check(
    out.steps.padHidden.tools.visible && !out.steps.padHidden.overflowX && !out.steps.padHidden.overflowY,
    'manette cachée : bouton toujours là, pas de débordement'
  );
  out.shots.padHidden = path.join(shotDir, 'mobile-pad-hidden.png');
  await page.screenshot({ path: out.shots.padHidden });

  await page.click('#touchPadFloatBtn');
  await sleep(150);
  out.steps.padShown = await snap(page);
  check(
    out.steps.padShown.touchPad.visible &&
      out.steps.padShown.touch.elementHidden === false &&
      out.steps.padShown.touch.floatBtnExpanded === 'true',
    'second clic réaffiche la manette tactile'
  );

  await page.click('#rotateBtn');
  await page.waitForFunction(
    () => window.__gshineMobileUiState().orientationTarget === 'landscape',
    null,
    { timeout: 5000 }
  );
  await page
    .waitForFunction(() => window.__gshinePanelsState().fullscreenMode === true, null, { timeout: 3000 })
    .catch(() => {});
  await sleep(200);
  out.steps.orientationRequested = await snap(page);
  check(
    out.steps.orientationRequested.orientationLog.slice(-1)[0] === 'landscape' &&
      out.steps.orientationRequested.ui.orientationTarget === 'landscape' &&
      out.steps.orientationRequested.ui.orientationLocked === true,
    'bouton rotation demande landscape : ' + JSON.stringify(out.steps.orientationRequested.orientationLog)
  );
  if (await page.evaluate(() => !!document.fullscreenElement || document.body.classList.contains('fs-mode'))) {
    await page.keyboard.press('Escape');
    await page.waitForFunction(
      () => !document.fullscreenElement && !document.body.classList.contains('fs-mode'),
      null,
      { timeout: 5000 }
    ).catch(() => {});
    await sleep(200);
  }
  await page.setViewportSize({ width: 844, height: 390 });
  await sleep(300);
  out.steps.landscape = await snap(page);
  check(
    out.steps.landscape.ui.portrait === false &&
      out.steps.landscape.ui.hideUi === false &&
      out.steps.landscape.header.visible &&
      out.steps.landscape.touchPad.visible &&
      out.steps.landscape.tools.visible &&
      !out.steps.landscape.overflowX &&
      !out.steps.landscape.overflowY,
    'après rotation paysage : en-tête, manette et outils conservés sans débordement'
  );
  check(
    out.steps.landscape.main.h >= 0.8 * out.steps.landscape.vh &&
      out.steps.landscape.controlsAllInViewport,
    'paysage : vidéo prioritaire et contrôles dans l’écran'
  );
  out.shots.landscape = path.join(shotDir, 'mobile-rotate-landscape.png');
  await page.screenshot({ path: out.shots.landscape });

  await page.click('#rotateBtn');
  await page.waitForFunction(
    () => window.__gshineMobileUiState().orientationTarget === 'portrait',
    null,
    { timeout: 5000 }
  );
  await page
    .waitForFunction(() => window.__gshinePanelsState().fullscreenMode === true, null, { timeout: 3000 })
    .catch(() => {});
  await sleep(200);
  if (await page.evaluate(() => !!document.fullscreenElement || document.body.classList.contains('fs-mode'))) {
    await page.keyboard.press('Escape');
    await page.waitForFunction(
      () => !document.fullscreenElement && !document.body.classList.contains('fs-mode'),
      null,
      { timeout: 5000 }
    ).catch(() => {});
    await sleep(200);
  }
  await page.setViewportSize({ width: 390, height: 844 });
  await sleep(300);
  out.steps.portraitBack = await snap(page);
  check(
    out.steps.portraitBack.orientationLog.slice(-1)[0] === 'portrait' &&
      out.steps.portraitBack.ui.portrait === true &&
      !out.steps.portraitBack.overflowX &&
      !out.steps.portraitBack.overflowY,
    'retour portrait : rotation inverse demandée et layout stable'
  );
  if (await page.evaluate(() => !!document.fullscreenElement)) {
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => !document.fullscreenElement, null, { timeout: 5000 }).catch(() => {});
    await sleep(150);
  }

  await page.evaluate(() => document.getElementById('fsBtn').click());
  await page.waitForFunction(
    () => window.__gshineMobileUiState().fullscreenMode === true,
    null,
    { timeout: 5000 }
  );
  await sleep(200);
  out.steps.mobileFullscreen = await snap(page);
  check(
    out.steps.mobileFullscreen.ui.fullscreenMode === true &&
      out.steps.mobileFullscreen.ui.hideUi === false &&
      out.steps.mobileFullscreen.touchPad.visible &&
      out.steps.mobileFullscreen.tools.visible &&
      out.steps.mobileFullscreen.touchPadFloatBtn.visible &&
      out.steps.mobileFullscreen.rotateBtn.visible,
    'plein écran mobile : manette tactile et outils restent visibles'
  );
  out.shots.fullscreen = path.join(shotDir, 'mobile-fullscreen.png');
  await page.screenshot({ path: out.shots.fullscreen });
  await page.keyboard.press('Escape');
  await page.waitForFunction(
    () => window.__gshineMobileUiState().fullscreenMode === false,
    null,
    { timeout: 5000 }
  );
  await sleep(150);
  out.steps.fullscreenExit = await snap(page);
  check(
    out.steps.fullscreenExit.header.visible &&
      out.steps.fullscreenExit.touchPad.visible &&
      out.steps.fullscreenExit.ui.fullscreenMode === false,
    'sortie plein écran mobile : interface et manette restaurées'
  );
  check(pageErrors.length === 0, 'aucune pageerror');
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
  failures.push('exception: ' + e);
} finally {
  try { await ctx.close(); } catch (_) {}
  try { await browser.close(); } catch (_) {}
}
console.log('MOBILE_TOOLS_JSON ' + JSON.stringify(out));
if (out.error) console.error(out.error);
if (failures.length) process.exit(1);
