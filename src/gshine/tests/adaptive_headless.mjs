// Client Playwright de la preuve TK-17 : qualité Auto, contrôleur alimenté par
// des stats simulées, envoi WS `adaptive`, effet serveur et flux toujours vivant.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.ADAPTIVE_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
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
  window.__adaptiveSendLog = [];
  window.__launchSendLog = [];
  const OrigWS = window.WebSocket;
  window.WebSocket = class extends OrigWS {
    send(data) {
      try {
        const m = JSON.parse(data);
        if (m && m.t === 'adaptive') window.__adaptiveSendLog.push(m);
        if (m && m.t === 'launch') window.__launchSendLog.push(m);
      } catch (_) {}
      return super.send(data);
    }
  };
});

const out = { pageErrors, shots: {}, steps: {} };
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshineGames && window.__gshineSettings && window.__gshineAdaptiveState,
    null,
    { timeout: 15000 }
  );
  await page.waitForFunction(
    () => window.__gshineGames().total === 1 && document.querySelectorAll('.game-row').length === 1,
    null,
    { timeout: 15000 }
  );
  await sleep(200);
  out.steps.initial = await page.evaluate(() => ({
    select: document.getElementById('qualitySelect').value,
    settings: window.__gshineSettings(),
    adaptive: window.__gshineAdaptiveState(),
  }));

  await page.evaluate(() => { const b = document.getElementById('settingsSubmenuBtn'); if (b && b.getAttribute('aria-expanded') === 'false') b.click(); });
  await sleep(120);
  await page.selectOption('#qualitySelect', 'auto');
  await sleep(100);
  out.steps.autoSelected = await page.evaluate(() => ({
    select: document.getElementById('qualitySelect').value,
    settings: window.__gshineSettings(),
    adaptive: window.__gshineAdaptiveState(),
  }));

  // Referme Réglages & options : sur PC il masque la liste des jeux.
  await page.evaluate(() => {
    const b = document.getElementById('settingsSubmenuBtn');
    if (b && b.getAttribute('aria-expanded') === 'true') b.click();
  });
  await sleep(120);
  await page.evaluate(() => { const b = document.getElementById('toggleGamesBtn'); if (b && b.getAttribute('aria-expanded') === 'false') b.click(); });
  await sleep(120);
  await page.locator('.game-row').first().click();
  await page.evaluate(() => {
    const b = document.querySelector('.game-row.selected .game-launch-btn') || document.querySelector('.game-row .game-launch-btn');
    if (!b) throw new Error('bouton de lancement introuvable');
    b.click();
  });
  await page.waitForFunction(
    () => {
      const v = window.__gshineVideoUi();
      const a = window.__gshineAdaptiveState();
      return (
        v.state === 'playing' &&
        v.overlayHidden === true &&
        (v.frames || 0) > 5 &&
        a.activeQualityMode === 'auto'
      );
    },
    null,
    { timeout: 30000 }
  );
  await sleep(400);
  out.steps.autoRunning = await page.evaluate(() => ({
    settings: window.__gshineSettings(),
    adaptive: window.__gshineAdaptiveState(),
    statusText: document.getElementById('status').textContent,
  }));
  out.statusAuto = await status();

  // Stats simulées : on met le vrai échantillonnage en pause et on pilote le
  // contrôleur avec une horloge virtuelle.
  await page.evaluate(() => {
    window.__gshineAdaptivePause(true);
    window.__gshineAdaptiveReset();
    window.__adaptiveSendLog = [];
  });
  out.steps.down = await page.evaluate(() => {
    const congested = {
      lossRate: 0.15,
      rttMs: 420,
      jitter: 0.08,
      jitterBufferMs: 240,
      availableBitrate: 900000,
    };
    const steps = [];
    for (let t = 0; t <= 4000; t += 500) {
      const r = window.__gshineAdaptiveFeed(congested, t);
      steps.push({
        t,
        changed: r.changed,
        direction: r.direction,
        bitrate: r.bitrate,
        effective: r.effective,
      });
    }
    return { steps, adaptive: window.__gshineAdaptiveState() };
  });
  await sleep(500);
  out.steps.afterDown = await page.evaluate(() => ({
    adaptive: window.__gshineAdaptiveState(),
    adaptiveLog: window.__adaptiveSendLog.slice(),
  }));
  await page.screenshot({ path: path.join(shotDir, 'tk17-auto.png') });
  out.shots.auto = path.join(shotDir, 'tk17-auto.png');

  // La vidéo continue d'avancer pendant/après les changements de débit.
  const framesBefore = await page.evaluate(() => window.__gshineVideoUi().frames || 0);
  await sleep(700);
  const framesAfter = await page.evaluate(() => window.__gshineVideoUi().frames || 0);
  out.steps.videoAlive = { before: framesBefore, after: framesAfter };

  // Manette non régressée : un message pad crée la manette virtuelle slot 1.
  await page.evaluate(() => {
    window.__gshineSendPad({
      a: [0, 0, 0, 0],
      b: Array.from({ length: 17 }, (_, i) => (i === 0 ? 1 : 0)),
      tr: [0, 0],
    });
  });
  await sleep(250);
  out.padStatus = await status();
  await page.evaluate(() => {
    window.__gshineSendPad({
      a: [0, 0, 0, 0],
      b: new Array(17).fill(0),
      tr: [0, 0],
    });
  });

  // Récupération progressive type CUBIC après ~1 s stable, plafonnée à 16 Mbit/s.
  out.steps.up = await page.evaluate(() => {
    const good = {
      lossRate: 0,
      rttMs: 12,
      jitter: 0.003,
      jitterBufferMs: 25,
      availableBitrate: 12000000,
    };
    const changes = [];
    for (let t = 4500; t <= 60000; t += 500) {
      const r = window.__gshineAdaptiveFeed(good, t);
      if (r.changed) {
        changes.push({
          t,
          bitrate: r.bitrate,
          effective: r.effective,
          direction: r.direction,
        });
      }
    }
    return { changes, adaptive: window.__gshineAdaptiveState() };
  });
  await sleep(500);
  out.steps.afterUp = await page.evaluate(() => ({
    adaptive: window.__gshineAdaptiveState(),
    adaptiveLog: window.__adaptiveSendLog.slice(),
    launchLog: window.__launchSendLog.slice(),
  }));

  await page.click('#stopBtn');
  await page.waitForFunction(
    () => {
      const l = window.__gshineLaunchUi();
      return l.currentGame === null && l.launchDisabled === false;
    },
    null,
    { timeout: 15000 }
  );
  await sleep(200);
  out.steps.stopped = await page.evaluate(() => ({
    launch: window.__gshineLaunchUi(),
    adaptive: window.__gshineAdaptiveState(),
    statusText: document.getElementById('status').textContent,
  }));
  out.statusStopped = await status();
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { await browser.close(); } catch (_) {}
}
console.log('ADAPTIVE_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
