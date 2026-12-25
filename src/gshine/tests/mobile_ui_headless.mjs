// Preuve headless TK-32 : interface mobile (portrait/paysage, petit écran).
// Vérifie en-tête compact, zone vidéo prioritaire, tiroir réglages, panneaux
// en surimpression, manette tactile dans l'écran, flux WS+WebCodecs (canvas)
// et produit des captures. Entrée : TEST_BASE, MOBILE_UI_SHOT_DIR.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.MOBILE_UI_SHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage', '--autoplay-policy=no-user-gesture-required'],
});

async function openViewport(width, height) {
  const ctx = await browser.newContext({
    viewport: { width, height },
    hasTouch: true,
    isMobile: true,
    deviceScaleFactor: 1,
  });
  const page = await ctx.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e && e.message ? e.message : e)));
  await page.addInitScript(() => {
    window.__fakeGamepads = [];
    navigator.getGamepads = () => window.__fakeGamepads;
    window.__mobilePadLog = [];
    window.__orientationLog = [];
    window.__orientationUnlocks = 0;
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
    const OWS = window.WebSocket;
    window.WebSocket = class extends OWS {
      send(data) {
        try {
          const m = JSON.parse(data);
          if (m && m.t === 'pad') window.__mobilePadLog.push(m);
        } catch (_) {}
        return super.send(data);
      }
    };
  });
  await page.goto(base + '/?transport=ws', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => {
      const s = window.__gshineState ? window.__gshineState() : null;
      return s && s.ws === 1 && s.transport === 'ws' && s.frames > 5;
    },
    null,
    { timeout: 40000 }
  );
  await sleep(500);
  return { ctx, page, errors };
}

async function metrics(page) {
  return page.evaluate(() => {
    const vw = window.innerWidth;
    const vh = window.innerHeight;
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
    const controls = Array.from(document.querySelectorAll('#touchPad .tpBtn, #touchPad .tpStick'))
      .filter((el) => getComputedStyle(el).display !== 'none')
      .map((el) => {
        const r = el.getBoundingClientRect();
        return {
          w: Math.round(r.width * 10) / 10,
          h: Math.round(r.height * 10) / 10,
          left: Math.round(r.left),
          top: Math.round(r.top),
          right: Math.round(r.right),
          bottom: Math.round(r.bottom),
        };
      });
    const st = window.__gshineState();
    const tr = window.__gshineTransport ? window.__gshineTransport() : null;
    const touch = window.__gshineTouchPadState ? window.__gshineTouchPadState() : null;
    const canvas = document.getElementById('wsCanvas');
    return {
      vw,
      vh,
      dpr: window.devicePixelRatio,
      scrollW: document.documentElement.scrollWidth,
      scrollH: document.documentElement.scrollHeight,
      noHorizontalOverflow: document.documentElement.scrollWidth <= vw + 1,
      noVerticalScroll: document.documentElement.scrollHeight <= vh + 1,
      panels: window.__gshinePanelsState ? window.__gshinePanelsState() : null,
      header: rect('header'),
      main: rect('main'),
      videoWrap: rect('.videoWrap'),
      canvas: rect('#wsCanvas'),
      canvasSize: canvas ? [canvas.width, canvas.height] : null,
      touchPad: rect('#touchPad'),
      mobileTools: rect('#mobileHeaderTools'),
      rotateBtn: rect('#rotateBtn'),
      touchPadFloatBtn: rect('#touchPadFloatBtn'),
      mobileGameBtn: rect('#mobileGameBtn'),
      currentGame: window.__gshineCurrentGame ? window.__gshineCurrentGame() : null,
      mobileUi: window.__gshineMobileUiState ? window.__gshineMobileUiState() : null,
      orientationLog: window.__orientationLog ? window.__orientationLog.slice() : [],
      gamesPanel: rect('#gamesPanel'),
      chatPanel: rect('#chatPanel'),
      headerSheet: rect('#headerSheet'),
      mobileMenuBtn: rect('#mobileMenuBtn'),
      fpsSelect: rect('#fpsSelect'),
      controls,
      controlsCount: controls.length,
      controlsAllInViewport: controls.every(
        (c) => c.left >= 0 && c.top >= 0 && c.right <= vw + 1 && c.bottom <= vh + 1
      ),
      controlsMinW: Math.min(...controls.map((c) => c.w)),
      controlsMinH: Math.min(...controls.map((c) => c.h)),
      state: st,
      transport: tr,
      touch: touch,
      bodyClass: document.body.className,
      badge: (tr && tr.badge) || null,
    };
  });
}

const out = { pageErrors: {}, shots: {}, portrait: {}, landscape: {}, small: {}, steps: {} };
try {
  // --- Portrait 390x844 ---
  {
    const { ctx, page, errors } = await openViewport(390, 844);
    const m0 = await metrics(page);
    out.portrait.initial = m0;
    out.pageErrors.portrait = errors;
    out.shots.portrait = path.join(shotDir, 'mobile-portrait.png');
    await page.screenshot({ path: out.shots.portrait });

    // Le flux avance sur le canvas WS+WebCodecs.
    const f0 = m0.state.frames;
    await sleep(500);
    const f1 = await page.evaluate(() => window.__gshineState().frames);
    out.steps.portraitFramesAdvance = f1 - f0;
    out.steps.portraitCanvas = await page.evaluate(() => {
      const c = document.getElementById('wsCanvas');
      if (!c) return null;
      const ctx2 = c.getContext('2d');
      const d = ctx2.getImageData(0, 0, c.width, c.height).data;
      let sum = 0;
      let n = 0;
      for (let i = 0; i < d.length; i += 4 * 97) {
        sum += d[i] + d[i + 1] + d[i + 2];
        n += 3;
      }
      const r = c.getBoundingClientRect();
      return {
        w: c.width,
        h: c.height,
        shownW: Math.round(r.width),
        shownH: Math.round(r.height),
        avg: +(sum / n).toFixed(2),
        hidden: c.hidden,
      };
    });

    // Bouton A tactile réel (PointerEvent) -> message pad b[0]=1 puis 0.
    out.steps.touchA = await page.evaluate(() => {
      window.__mobilePadLog = [];
      const el = document.querySelector('#touchPad [data-tp-btn="0"]');
      const r = el.getBoundingClientRect();
      const opts = {
        bubbles: true,
        cancelable: true,
        pointerId: 31,
        pointerType: 'touch',
        clientX: r.left + r.width / 2,
        clientY: r.top + r.height / 2,
      };
      el.dispatchEvent(new PointerEvent('pointerdown', opts));
      const down = window.__gshineTouchPadState();
      el.dispatchEvent(new PointerEvent('pointerup', opts));
      const up = window.__gshineTouchPadState();
      const pads = window.__mobilePadLog.filter((m) => m.t === 'pad');
      return {
        downPressed: down.buttons[0],
        upPressed: up.buttons[0],
        downMsg: pads.find((m) => m.b && m.b[0] === 1) || null,
        upMsg: pads.slice().reverse().find((m) => m.b && m.b[0] === 0) || null,
      };
    });

    // En-tête affiché en jeu : un appui hors de l'en-tête (sur la vidéo) le
    // masque tout de suite, et la vidéo descend juste sous le ⌄ de réouverture.
    await page.evaluate(() => {
      window.__gshineSetVideoUi('playing', '', '');
      if (window.__gshineMobileUiState().headerHidden) {
        document.getElementById('mobileHeaderRevealBtn').click();
      }
    });
    await sleep(520);
    out.steps.headerVisible = await metrics(page);
    await page.evaluate(() => {
      const c = document.getElementById('wsCanvas').getBoundingClientRect();
      const x = Math.round(c.left + c.width / 2);
      const y = Math.round(c.top + c.height / 2);
      const el = document.elementFromPoint(x, y) || document.getElementById('wsCanvas');
      const opts = { bubbles: true, cancelable: true, pointerId: 77, pointerType: 'touch', clientX: x, clientY: y };
      el.dispatchEvent(new PointerEvent('pointerdown', opts));
      el.dispatchEvent(new PointerEvent('pointerup', opts));
    });
    await sleep(120);
    out.steps.headerHiddenOutsideTap = await metrics(page);
    await page.click('#mobileHeaderRevealBtn');
    await sleep(520);

    // Tiroir réglages : les options s'affichent directement (pas de sous-menu).
    await page.click('#mobileMenuBtn');
    await sleep(200);
    out.steps.settingsOpen = await metrics(page);
    out.shots.settings = path.join(shotDir, 'mobile-settings.png');
    await page.screenshot({ path: out.shots.settings });
    await page.keyboard.press('Escape');
    await sleep(150);
    out.steps.settingsClosed = await metrics(page);

    // Appui hors du tiroir (sur le voile, au niveau du bouton A qui se trouve
    // dessous) : le tiroir disparaît sans actionner la manette tactile.
    await page.click('#mobileMenuBtn');
    await sleep(150);
    const aPoint = await page.evaluate(() => {
      const r = document.querySelector('#touchPad [data-tp-btn="0"]').getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    });
    await page.touchscreen.tap(aPoint.x, aPoint.y);
    await sleep(250);
    out.steps.settingsBackdropDismiss = await metrics(page);
    out.steps.settingsBackdropPad = await page.evaluate(() => window.__gshineTouchPadState());

    // Panneau jeux en surimpression sous l'en-tête, refermable via sa croix.
    await page.click('#mobileGameBtn');
    await sleep(200);
    out.steps.gamesOpen = await metrics(page);
    out.shots.games = path.join(shotDir, 'mobile-games.png');
    await page.screenshot({ path: out.shots.games });
    await page.click('#mobileGameBtn');
    await sleep(150);
    out.steps.gamesClosed = await metrics(page);

    // Chat en surimpression via le bouton de l'en-tête, fermeture par la croix.
    await page.click('#mobileChatBtn');
    await sleep(200);
    out.steps.chatOpen = await metrics(page);
    out.shots.chat = path.join(shotDir, 'mobile-chat.png');
    await page.screenshot({ path: out.shots.chat });
    await page.click('#chatCloseBtn');
    await sleep(150);
    out.steps.chatClosed = await metrics(page);

    // TK-41 : outils flottants mobile — masquer la manette tactile et
    // basculer l'orientation pendant le jeu.
    out.steps.mobileTools = await metrics(page);
    await page.click('#touchPadFloatBtn');
    await sleep(150);
    out.steps.touchPadFloatHidden = await metrics(page);
    out.shots.touchPadHidden = path.join(shotDir, 'mobile-pad-hidden.png');
    await page.screenshot({ path: out.shots.touchPadHidden });
    await page.click('#touchPadFloatBtn');
    await sleep(150);
    out.steps.touchPadFloatShown = await metrics(page);

    await page.click('#rotateBtn');
    await page.waitForFunction(
      () => window.__gshineMobileUiState && window.__gshineMobileUiState().orientationTarget === 'landscape',
      null,
      { timeout: 5000 }
    );
    await sleep(200);
    out.steps.orientationRequested = await metrics(page);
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
    out.steps.rotatedLandscape = await metrics(page);
    out.shots.rotatedLandscape = path.join(shotDir, 'mobile-rotate-landscape.png');
    await page.screenshot({ path: out.shots.rotatedLandscape });

    await page.click('#rotateBtn');
    await page.waitForFunction(
      () => window.__gshineMobileUiState && window.__gshineMobileUiState().orientationTarget === 'portrait',
      null,
      { timeout: 5000 }
    );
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
    out.steps.rotatedPortrait = await metrics(page);
    if (await page.evaluate(() => !!document.fullscreenElement)) {
      await page.keyboard.press('Escape');
      await page.waitForFunction(() => !document.fullscreenElement, null, { timeout: 5000 }).catch(() => {});
      await sleep(150);
    }

    // TK-41 : plein écran mobile garde la manette virtuelle et les outils.
    await page.evaluate(() => document.getElementById('fsBtn').click());
    await page.waitForFunction(
      () => window.__gshinePanelsState && window.__gshinePanelsState().fullscreenMode === true,
      null,
      { timeout: 5000 }
    );
    await sleep(200);
    out.steps.mobileFullscreen = await metrics(page);
    out.shots.mobileFullscreen = path.join(shotDir, 'mobile-fullscreen.png');
    await page.screenshot({ path: out.shots.mobileFullscreen });
    await page.keyboard.press('Escape');
    await page.waitForFunction(
      () => window.__gshinePanelsState && window.__gshinePanelsState().fullscreenMode === false,
      null,
      { timeout: 5000 }
    );
    await sleep(150);
    out.steps.mobileFullscreenExit = await metrics(page);
    out.pageErrors.portrait = errors;
    out.portrait.final = await metrics(page);
    await ctx.close();
  }

  // --- Paysage 844x390 ---
  {
    const { ctx, page, errors } = await openViewport(844, 390);
    const m0 = await metrics(page);
    out.landscape.initial = m0;
    out.pageErrors.landscape = errors;
    out.shots.landscape = path.join(shotDir, 'mobile-landscape.png');
    await page.screenshot({ path: out.shots.landscape });
    out.pageErrors.landscape = errors;
    await ctx.close();
  }

  // --- Petit écran 360x740 ---
  {
    const { ctx, page, errors } = await openViewport(360, 740);
    const m0 = await metrics(page);
    out.small.initial = m0;
    out.pageErrors.small = errors;
    out.shots.small = path.join(shotDir, 'mobile-small.png');
    await page.screenshot({ path: out.shots.small });
    await ctx.close();
  }
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { await browser.close(); } catch (_) {}
}
console.log('MOBILE_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
