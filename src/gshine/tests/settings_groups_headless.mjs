// Preuve headless TK-46 (sans jeu/gamescope) : séparation visuelle des
// réglages « À chaud » (Qualité, MangoHud dynamique) et « À relancer »
// (FPS, Résolution), bascule MangoHud envoyée en WS settings, desktop + mobile.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');
const base = process.env.TEST_BASE;
const shotDir = process.env.SETTINGS_GROUPS_SHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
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
const pageErrors = [];
const out = { failures, pageErrors, steps: {}, shots: {} };

async function open(viewport, mobile = false) {
  const ctx = await browser.newContext({ viewport, hasTouch: mobile, isMobile: mobile, deviceScaleFactor: 1 });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => pageErrors.push(e.message));
  await page.addInitScript(() => {
    window.__wsLog = [];
    window.__lastWs = null;
    const OrigWS = window.WebSocket;
    window.WebSocket = class extends OrigWS {
      constructor(...args) {
        super(...args);
        if (!/[?&]audio=1(?:&|$)/.test(String(args[0] || ''))) window.__lastWs = this;
      }
      send(data) {
        try {
          window.__wsLog.push(JSON.parse(data));
        } catch (_) {}
        return super.send(data);
      }
    };
  });
  await page.goto(base + '/?transport=ws', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineSettings && window.__gshinePanelsState, null, { timeout: 15000 });
  await sleep(200);
  if (!mobile) {
    await page.click('#connectBtn');
    await page.waitForFunction(() => window.__gshineChatState && window.__gshineChatState().id, null, { timeout: 10000 });
    await sleep(150);
  }
  return { ctx, page };
}

async function groups(page) {
  return page.evaluate(() => {
    const info = (sel) => {
      const el = document.querySelector(sel);
      if (!el) return null;
      const r = el.getBoundingClientRect();
      const cs = getComputedStyle(el);
      return {
        x: Math.round(r.x),
        y: Math.round(r.y),
        w: Math.round(r.width),
        h: Math.round(r.height),
        display: cs.display,
        borderColor: cs.borderColor,
        background: cs.backgroundColor,
        label: el.getAttribute('aria-label') || '',
        visibleText: (el.textContent || '').trim(),
        hasQuality: !!el.querySelector('#qualitySelect'),
        hasFps: !!el.querySelector('#fpsSelect'),
        hasSize: !!el.querySelector('#sizeSelect'),
        hasMango: !!el.querySelector('#mangoHudToggle'),
        hasPending: !!el.querySelector('#pendingSettings'),
        hasRestartBtn: !!el.querySelector('#applyRestartBtn'),
        controls: ['#qualitySelect', '#fpsSelect', '#sizeSelect', '#mangoHudToggle']
          .map((s) => el.querySelector(s))
          .filter(Boolean)
          .map((c) => {
            const cr = c.getBoundingClientRect();
            return { w: Math.round(cr.width), h: Math.round(cr.height), visible: cr.width > 0 && cr.height > 0 };
          }),
      };
    };
    return {
      live: info('[data-settings-group="live"]'),
      restart: info('[data-settings-group="restart"]'),
      mangoChecked: document.getElementById('mangoHudToggle').checked,
      meter: (() => {
        const el = document.getElementById('qualityEffective');
        if (!el) return null;
        const cs = getComputedStyle(el);
        const bars = Array.from(el.querySelectorAll('.qBar'));
        return {
          hidden: el.hidden, display: cs.display, level: el.dataset.level,
          label: el.getAttribute('aria-label'), text: el.textContent,
          bars: bars.length, on: bars.filter((b) => b.classList.contains('on')).length,
          barColors: bars.map((b) => getComputedStyle(b).backgroundColor),
          adaptive: window.__gshineAdaptiveState ? window.__gshineAdaptiveState() : null,
        };
      })(),
      wsLog: window.__wsLog.slice(),
    };
  });
}

async function serverSettings() {
  const r = await fetch(base + '/api/status');
  return r.json();
}

try {
  const desk = await open({ width: 1280, height: 800 }, false);
  await desk.page.click('#settingsSubmenuBtn');
  await sleep(100);
  const g0 = await groups(desk.page);
  out.steps.desktop = g0;
  check(
    g0.live && g0.restart && g0.live.label && g0.restart.label &&
      !/à chaud|à relancer/i.test(g0.live.visibleText + g0.restart.visibleText),
    'groupes distincts sans libellés techniques visibles : ' + JSON.stringify([g0.live && g0.live.label, g0.restart && g0.restart.label])
  );
  check(
    g0.live.hasQuality && g0.live.hasMango && !g0.live.hasFps && !g0.live.hasSize && !g0.live.hasPending,
    'groupe À chaud = Qualité + MangoHud (bascule à chaud) : ' + JSON.stringify(g0.live)
  );
  check(
    g0.restart.hasFps && g0.restart.hasSize && !g0.restart.hasMango && g0.restart.hasPending && g0.restart.hasRestartBtn && !g0.restart.hasQuality,
    'groupe À relancer = FPS + Résolution + bandeau + Relancer : ' + JSON.stringify(g0.restart)
  );
  check(
    g0.live.borderColor !== g0.restart.borderColor && g0.live.background !== g0.restart.background,
    'les deux groupes ont un style distinct (bordure/fond) : ' + JSON.stringify([g0.live.borderColor, g0.restart.borderColor])
  );
  check(
    g0.live.controls.every((c) => c.visible) && g0.restart.controls.every((c) => c.visible),
    'tous les contrôles des deux groupes sont visibles'
  );
  const meter = g0.meter;
  check(
    meter && meter.hidden === false && meter.display !== 'none' && meter.text === '' &&
      meter.bars === 3 && meter.on >= 1 && meter.label && /^Auto : /.test(meter.label),
    'TK-60 : qualité Auto en barres visuelles (pas de texte) : ' + JSON.stringify(meter)
  );
  check(
    meter && meter.adaptive && meter.adaptive.uiLevel &&
      meter.adaptive.uiBarsOn === meter.on &&
      meter.adaptive.uiText === meter.label,
    'TK-60 : hook adaptatif expose niveau et libellé accessible'
  );

  // Bascule MangoHud → patch WS settings, valeur reflétée côté serveur.
  await desk.page.click('#mangoHudToggle');
  await desk.page.waitForFunction(
    () => window.__wsLog.some((m) => m.t === 'settings' && m.mangohud === true),
    null,
    { timeout: 5000 }
  );
  await sleep(300);
  const after = await groups(desk.page);
  const status = await serverSettings();
  out.steps.toggle = { groups: after, status };
  check(
    after.mangoChecked === true &&
      after.wsLog.some((m) => m.t === 'settings' && m.mangohud === true) &&
      status.settings.mangohud === true &&
      status.pending_restart === false,
    'MangoHud coché envoie {t:"settings",mangohud:true}, sans jeu appliqué direct (pending false) : ' + JSON.stringify(status.settings)
  );
  check(
    after.wsLog.filter((m) => m.t === 'settings' && m.mangohud === false).length === 0 &&
      status.running === false,
    'aucun redémarrage/jeu lancé par la bascule MangoHud'
  );
  out.shots.desktop = path.join(shotDir, 'tk46-settings-groups.png');
  await desk.page.screenshot({ path: out.shots.desktop });
  await desk.ctx.close();

  // Mobile : le tiroir de réglages contient les deux groupes distincts.
  const mob = await open({ width: 390, height: 844 }, true);
  await mob.page.click('#mobileMenuBtn');
  await sleep(200);
  await mob.page.click('#settingsSubmenuBtn');
  await sleep(100);
  const gm = await groups(mob.page);
  out.steps.mobile = gm;
  check(
    gm.live && gm.restart &&
      gm.live.hasQuality && gm.live.hasMango && gm.restart.hasFps && gm.restart.hasSize && !gm.restart.hasMango &&
      gm.live.w > 0 && gm.restart.w > 0,
    'mobile : les deux groupes sont visibles dans le tiroir : ' + JSON.stringify([gm.live, gm.restart])
  );
  out.shots.mobile = path.join(shotDir, 'tk46-settings-groups-mobile.png');
  await mob.page.screenshot({ path: out.shots.mobile });
  await mob.ctx.close();

  check(pageErrors.length === 0, 'aucune pageerror');
  console.log('SETTINGS_GROUPS_JSON ' + JSON.stringify(out));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
  failures.push('exception: ' + e);
  console.log('SETTINGS_GROUPS_JSON ' + JSON.stringify(out));
  console.error(out.error);
} finally {
  try { await browser.close(); } catch (_) {}
}
if (failures.length) process.exit(1);
