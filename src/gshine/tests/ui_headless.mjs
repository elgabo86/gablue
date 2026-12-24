// Client Playwright de la preuve UI/panneaux repliables (TK-13).
// Entrée : TEST_BASE, UI_SCREENSHOT_DIR (optionnel), sortie : UI_JSON {...}.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.UI_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function snapshot(page, label) {
  return page.evaluate(() => {
    const video = document.getElementById('video');
    const vr = video.getBoundingClientRect();
    const main = document.querySelector('main').getBoundingClientRect();
    const gp = document.getElementById('gamesPanel');
    const cp = document.getElementById('chatPanel');
    const hd = document.querySelector('header');
    const hr = hd.getBoundingClientRect();
    const gr = gp.getBoundingClientRect();
    const mr = main;
    const toggle = document.getElementById('toggleGamesBtn');
    const tr = toggle.getBoundingClientRect();
    const toggleCs = getComputedStyle(toggle);
    return {
      state: window.__gshinePanelsState(),
      videoWidth: Math.round(vr.width),
      videoHeight: Math.round(vr.height),
      mainWidth: Math.round(main.width),
      mainHeight: Math.round(main.height),
      gamesPanelWidth: gp && !gp.hidden ? Math.round(gr.width) : 0,
      chatPanelWidth: cp && !cp.hidden ? Math.round(cp.getBoundingClientRect().width) : 0,
      headerRect: { x: Math.round(hr.x), y: Math.round(hr.y), w: Math.round(hr.width), h: Math.round(hr.height) },
      gamesRect: { x: Math.round(gr.x), y: Math.round(gr.y), w: Math.round(gr.width), h: Math.round(gr.height) },
      mainRect: { x: Math.round(mr.x), y: Math.round(mr.y), w: Math.round(mr.width), h: Math.round(mr.height) },
      headerOverflow: hd.scrollHeight > hd.clientHeight + 2,
      logoutExists: !!document.getElementById('logoutBtn'),
      statusVisible: (() => { const el = document.getElementById('status'); return !!el && getComputedStyle(el).display !== 'none'; })(),
      headerDirection: getComputedStyle(hd).flexDirection,
      toggleVisible:
        toggleCs.display !== 'none' &&
        toggleCs.visibility !== 'hidden' &&
        tr.width > 0 &&
        tr.height > 0 &&
        tr.right > 0 &&
        tr.bottom > 0 &&
        tr.left < window.innerWidth &&
        tr.top < window.innerHeight,
      toggleRect: { x: Math.round(tr.x), y: Math.round(tr.y), w: Math.round(tr.width), h: Math.round(tr.height) },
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
const out = { pageErrors, shots: {}, steps: {} };
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshinePanelsState && window.__gshineGames, null, { timeout: 10000 });
  await sleep(250);
  out.steps.initial = await snapshot(page);
  out.steps.videoFocus = await page.evaluate(() => {
    const v = document.getElementById('video');
    v.focus();
    const cs = getComputedStyle(v);
    return { focused: document.activeElement === v, outlineStyle: cs.outlineStyle, outlineWidth: cs.outlineWidth };
  });
  await page.screenshot({ path: path.join(shotDir, 'tk13-ui-open.png') });
  out.shots.open = path.join(shotDir, 'tk13-ui-open.png');

  // Masquer la liste des jeux : la vidéo s'élargit.
  await page.click('#toggleGamesBtn');
  await sleep(150);
  out.steps.gamesHidden = await snapshot(page);
  await page.screenshot({ path: path.join(shotDir, 'tk13-ui-games-hidden.png') });
  out.shots.gamesHidden = path.join(shotDir, 'tk13-ui-games-hidden.png');

  // Persistance de l'état au rechargement.
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshinePanelsState, null, { timeout: 10000 });
  await sleep(250);
  out.steps.reloadedHidden = await snapshot(page);
  await page.click('#toggleGamesBtn');
  await sleep(150);
  out.steps.gamesShown = await snapshot(page);

  // Chat : ouvrir/fermer (bouton en-tête + croix), la vidéo se réduit/agrandit.
  await page.click('#chatBtn');
  await sleep(200);
  out.steps.chatOpen = await snapshot(page);
  await page.screenshot({ path: path.join(shotDir, 'tk13-ui-chat-open.png') });
  out.shots.chatOpen = path.join(shotDir, 'tk13-ui-chat-open.png');
  await page.click('#chatCloseBtn');
  await sleep(150);
  out.steps.chatClosed = await snapshot(page);
  await page.click('#chatBtn');
  await sleep(150);
  out.steps.chatReopen = await snapshot(page);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshinePanelsState, null, { timeout: 10000 });
  await sleep(250);
  out.steps.chatPersisted = await snapshot(page);
  await page.click('#chatBtn');
  await sleep(150);
  out.steps.chatFinalClosed = await snapshot(page);

  // Plein écran PC (TK-40) : toute l'interface est masquée, y compris l'en-tête.
  await page.click('#chatBtn');
  await sleep(150);
  out.steps.beforeFullscreen = await snapshot(page);
  await page.click('#fsBtn');
  await page.waitForFunction(
    () => window.__gshineFullscreenState && window.__gshineFullscreenState().active === true,
    null,
    { timeout: 5000 }
  );
  await sleep(250);
  out.steps.fullscreen = await page.evaluate(() => ({
    state: window.__gshinePanelsState(),
    fs: window.__gshineFullscreenState(),
    viewport: { w: window.innerWidth, h: window.innerHeight },
  }));
  out.shots.fullscreen = path.join(shotDir, 'tk40-fullscreen.png');
  await page.screenshot({ path: out.shots.fullscreen });

  // TK-56 : survol du bord gauche en plein écran → menu gauche révélé, puis
  // masqué quand la souris repart dans la vidéo (sans quitter le plein écran).
  await page.mouse.move(2, 300);
  await page.waitForFunction(
    () => window.__gshineFullscreenState && window.__gshineFullscreenState().menuRevealed === true,
    null,
    { timeout: 3000 }
  );
  await sleep(150);
  out.steps.fullscreenMenuReveal = await page.evaluate(() => {
    const hd = document.querySelector('header');
    const cs = getComputedStyle(hd);
    const cp = document.getElementById('chatPanel');
    const ccs = cp ? getComputedStyle(cp) : null;
    const cr = cp ? cp.getBoundingClientRect() : null;
    return {
      state: window.__gshinePanelsState(),
      fs: window.__gshineFullscreenState(),
      headerVisible: cs.display !== 'none',
      gamesVisible: getComputedStyle(document.getElementById('gamesPanel')).display !== 'none',
      animationName: cs.animationName,
      animationDuration: cs.animationDuration,
      chatVisible: !!cp && !cp.hidden && ccs.display !== 'none' && cr.width > 0,
      chatRect: cr ? { x: Math.round(cr.x), y: Math.round(cr.y), w: Math.round(cr.width), h: Math.round(cr.height) } : null,
      chatAnimationName: ccs ? ccs.animationName : null,
      chatPosition: ccs ? ccs.position : null,
    };
  });
  out.shots.fullscreenMenu = path.join(shotDir, 'tk56-fullscreen-menu.png');
  await page.screenshot({ path: out.shots.fullscreenMenu });
  await page.mouse.move(900, 300);
  await page.waitForFunction(
    () => window.__gshineFullscreenState && window.__gshineFullscreenState().menuClosing === true,
    null,
    { timeout: 3000 }
  );
  out.steps.fullscreenMenuClosing = await page.evaluate(() => {
    const hd = document.querySelector('header');
    const cs = getComputedStyle(hd);
    return {
      fs: window.__gshineFullscreenState(),
      headerVisibleDuring: cs.display !== 'none',
      animationName: cs.animationName,
    };
  });
  await page.waitForFunction(
    () => {
      const fs = window.__gshineFullscreenState && window.__gshineFullscreenState();
      return fs && fs.menuRevealed === false && fs.menuClosing === false;
    },
    null,
    { timeout: 3000 }
  );
  await sleep(60);
  out.steps.fullscreenMenuHidden = await page.evaluate(() => {
    const cp = document.getElementById('chatPanel');
    const ccs = cp ? getComputedStyle(cp) : null;
    return {
      fs: window.__gshineFullscreenState(),
      headerDisplay: getComputedStyle(document.querySelector('header')).display,
      chatDisplay: ccs ? ccs.display : null,
      chatVisible: !!cp && !cp.hidden && ccs.display !== 'none',
    };
  });

  await page.keyboard.press('Escape');
  await page.waitForFunction(
    () => {
      const fs = window.__gshineFullscreenState && window.__gshineFullscreenState();
      return fs && fs.active === false && !document.fullscreenElement;
    },
    null,
    { timeout: 5000 }
  );
  await sleep(200);
  out.steps.fullscreenExit = {
    state: await page.evaluate(() => window.__gshinePanelsState()),
    fs: await page.evaluate(() => window.__gshineFullscreenState()),
    snapshot: await snapshot(page),
  };
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { await browser.close(); } catch (_) {}
}
console.log('UI_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
