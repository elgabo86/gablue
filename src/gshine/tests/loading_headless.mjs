// Client Playwright de la preuve TK-15 : overlay de chargement, effacement
// immédiat après Arrêter, relance et fin naturelle du jeu.
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.LOADING_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function status() {
  const r = await fetch(base + '/api/status');
  return r.json();
}

async function snap(page) {
  return page.evaluate(() => {
    const v = window.__gshineVideoUi();
    const wsCanvas = document.getElementById('wsCanvas');
    v.wsWidth = wsCanvas ? wsCanvas.width : 0;
    v.wsHeight = wsCanvas ? wsCanvas.height : 0;
    const l = window.__gshineLaunchUi();
    const overlay = document.getElementById('videoOverlay');
    const main = document.querySelector('main');
    const vr = overlay.getBoundingClientRect();
    const mr = main.getBoundingClientRect();
    const btn = document.getElementById('chatBtn');
    const br = btn.getBoundingClientRect();
    const top = document.elementFromPoint(br.left + br.width / 2, br.top + br.height / 2);
    return {
      video: v,
      launch: l,
      statusText: document.getElementById('status').textContent,
      currentText: document.getElementById('currentGame').textContent,
      selectedRows: document.querySelectorAll('.game-row.selected').length,
      overlayInsideMain:
        vr.left >= mr.left - 1 &&
        vr.right <= mr.right + 1 &&
        vr.top >= mr.top - 1 &&
        vr.bottom <= mr.bottom + 1,
      chatBtnReachable: top === btn || (top && btn.contains(top)),
    };
  });
}

function descendants(pid) {
  const out = [];
  let kids = [];
  try {
    const text = fs.readFileSync(`/proc/${pid}/task/${pid}/children`, 'utf8').trim();
    kids = text ? text.split(/\s+/).map(Number).filter(Boolean) : [];
  } catch (_) {
    return out;
  }
  for (const kid of kids) {
    out.push(kid, ...descendants(kid));
  }
  return out;
}

function cmdline(pid) {
  try {
    return fs.readFileSync(`/proc/${pid}/cmdline`, 'utf8').replace(/\0/g, ' ').trim();
  } catch (_) {
    return '';
  }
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
  await page.waitForFunction(
    () => window.__gshineGames && window.__gshineVideoUi && window.__gshineLaunchUi,
    null,
    { timeout: 15000 }
  );
  await page.waitForFunction(
    () => window.__gshineGames().total === 1 && document.querySelectorAll('.game-row').length === 1,
    null,
    { timeout: 15000 }
  );
  await sleep(200);
  out.steps.initial = await snap(page);

  await page.locator('.game-row').first().click();
  const selected = await page.evaluate(() => window.__gshineSelectedGame());
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  out.steps.loading = await snap(page);
  await page.screenshot({ path: path.join(shotDir, 'tk15-loading.png') });
  out.shots.loading = path.join(shotDir, 'tk15-loading.png');

  // Première image rendue : l'overlay doit disparaître.
  await page.waitForFunction(
    () => {
      const v = window.__gshineVideoUi();
      return v.state === 'playing' && v.overlayHidden === true && (v.frames || 0) > 0;
    },
    null,
    { timeout: 30000 }
  );
  out.steps.playing = await snap(page);
  await page.screenshot({ path: path.join(shotDir, 'tk15-playing.png') });
  out.shots.playing = path.join(shotDir, 'tk15-playing.png');

  // Arrêt : la dernière image doit disparaître immédiatement (avant la réponse serveur).
  await page.click('#stopBtn');
  out.steps.stoppedImmediate = await snap(page);
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      const v = window.__gshineVideoUi();
      return l.currentGame === null && l.launchDisabled === false && v.state === 'stopped';
    },
    null,
    { timeout: 15000 }
  );
  await sleep(150);
  out.steps.stopped = await snap(page);

  // Relance : nouvelle animation de chargement jusqu'à la frame suivante.
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  out.steps.relaunchLoading = await snap(page);
  await page.waitForFunction(
    () => {
      const v = window.__gshineVideoUi();
      return v.state === 'playing' && v.overlayHidden === true && (v.frames || 0) > 0;
    },
    null,
    { timeout: 30000 }
  );
  out.steps.relaunchPlaying = await snap(page);

  // Fin naturelle : tuer le processus du jeu (sans clic Arrêter).
  const st = await status();
  const gsPid = st.pid;
  const all = descendants(gsPid);
  const target = all.find((pid) => cmdline(pid).includes('fake_game.py')) || gsPid;
  out.kill = { gamescopePid: gsPid, targetPid: target, targetCmd: cmdline(target) };
  process.kill(target, 'SIGKILL');
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      const v = window.__gshineVideoUi();
      return l.currentGame === null && l.launchDisabled === false && v.state === 'ended';
    },
    null,
    { timeout: 20000 }
  );
  await sleep(150);
  out.steps.ended = await snap(page);
  out.steps.ended.selected = selected;
  await page.screenshot({ path: path.join(shotDir, 'tk15-ended.png') });
  out.shots.ended = path.join(shotDir, 'tk15-ended.png');
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { await browser.close(); } catch (_) {}
}
console.log('LOADING_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
