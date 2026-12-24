// Client Playwright de la preuve « un seul jeu à la fois » (TK-12).
// Entrée : TEST_BASE (URL serveur), sortie : une ligne LAUNCH_JSON {...}.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function status() {
  const r = await fetch(base + '/api/status');
  return r.json();
}

function pidAlive(pid) {
  if (!Number.isFinite(pid)) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (_) {
    return false;
  }
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const page = await browser.newPage({ viewport: { width: 1000, height: 700 } });
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));
const out = { pageErrors };
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshineGames && window.__gshineGames().total === 1 &&
      document.querySelectorAll('.game-row').length === 1,
    null,
    { timeout: 15000 }
  );
  out.initial = await page.evaluate(() => ({
    ui: window.__gshineLaunchUi(),
    launchButtons: Array.from(document.querySelectorAll('button'))
      .filter((b) => b.textContent.trim() === 'Lancer').length,
    rowButtons: document.querySelectorAll('.game-row button').length,
    rows: document.querySelectorAll('.game-row').length,
  }));
  const row = page.locator('.game-row').first();
  await row.click();
  out.afterSelect = await page.evaluate(() => ({
    ui: window.__gshineLaunchUi(),
    selectedRows: document.querySelectorAll('.game-row.selected').length,
  }));
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  await page.waitForFunction(
    () => window.__gshineLaunchUi().currentGame !== null,
    null,
    { timeout: 30000 }
  );
  await sleep(300);
  out.running1 = {
    ui: await page.evaluate(() => window.__gshineLaunchUi()),
    status: await status(),
  };
  await sleep(1300);
  out.running1Later = {
    ui: await page.evaluate(() => window.__gshineLaunchUi()),
  };
  // Relance du même jeu sans Arrêter : remplace le run en cours.
  const path = await page.evaluate(() => window.__gshineSelectedGame());
  const pidBeforeReplace = (await status()).pid;
  await page.evaluate((p) => window.__gshineLaunch(p), path);
  const deadline = Date.now() + 25000;
  let stReplace = await status();
  while (Date.now() < deadline) {
    stReplace = await status();
    if (stReplace.running && stReplace.pid && stReplace.pid !== pidBeforeReplace) break;
    await sleep(120);
  }
  await page.waitForFunction(
    () => {
      const ui = window.__gshineLaunchUi();
      return ui.currentGame !== null && !ui.launchInProgress;
    },
    null,
    { timeout: 25000 }
  );
  await sleep(250);
  out.afterReplace = {
    ui: await page.evaluate(() => window.__gshineLaunchUi()),
    status: stReplace,
    oldPid: pidBeforeReplace,
    oldPidAlive: pidAlive(pidBeforeReplace),
    newPidAlive: pidAlive(stReplace.pid),
  };
  await page.click('#stopBtn');
  await page.waitForFunction(
    () => {
      const ui = window.__gshineLaunchUi();
      return ui.currentGame === null && !ui.launchInProgress && !ui.launchDisabled;
    },
    null,
    { timeout: 15000 }
  );
  out.stopped1 = {
    ui: await page.evaluate(() => window.__gshineLaunchUi()),
    status: await status(),
  };
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  await page.waitForFunction(
    () => window.__gshineLaunchUi().currentGame !== null,
    null,
    { timeout: 30000 }
  );
  await sleep(300);
  out.running2 = {
    ui: await page.evaluate(() => window.__gshineLaunchUi()),
    status: await status(),
  };
  // Arrêt via le bouton principal devenu « Arrêter » (sélection = jeu en cours).
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  await page.waitForFunction(
    () => {
      const ui = window.__gshineLaunchUi();
      return ui.currentGame === null && !ui.launchInProgress && !ui.launchDisabled;
    },
    null,
    { timeout: 15000 }
  );
  out.stopped2 = {
    ui: await page.evaluate(() => window.__gshineLaunchUi()),
    status: await status(),
  };
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { await browser.close(); } catch (_) {}
}
console.log('LAUNCH_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
