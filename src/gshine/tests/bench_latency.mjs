// Client Playwright du banc de latence Gshine (TK-10 + TK-28).
// Entrée : TEST_BASE, BENCH_TRANSPORT (ws), BENCH_HOST_MAP éventuel,
// BENCH_LATE_JOINER=1 ; sortie : une ligne BENCH_JSON {...}.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const transport = process.env.BENCH_TRANSPORT || 'ws';
const lateJoiner = process.env.BENCH_LATE_JOINER === '1';
const relaunch = process.env.BENCH_RELAUNCH === '1';
const benchFps = parseInt(process.env.BENCH_FPS || '30', 10);
const hostMap = process.env.BENCH_HOST_MAP || '';
const shotPath = process.env.BENCH_SCREENSHOT || '';
const videoSamples = parseInt(process.env.BENCH_VIDEO_SAMPLES || '40', 10);
const padTrials = parseInt(process.env.BENCH_PAD_TRIALS || '25', 10);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const launchArgs = [
  '--no-sandbox',
  '--disable-dev-shm-usage',
  '--autoplay-policy=no-user-gesture-required',
];
if (hostMap) {
  const [host, ip] = hostMap.split('=');
  launchArgs.push(`--host-resolver-rules=MAP ${host} ${ip}`);
}
const browser = await chromium.launch({ headless: true, args: launchArgs });
const page = await browser.newPage({ viewport: { width: 1000, height: 650 } });
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));
await page.addInitScript(() => {
  window.__padSendLog = [];
  window.__padTrials = [];
  window.__fakeGamepads = [
    {
      index: 0,
      id: '054c-09cc-Wireless Controller',
      connected: true,
      mapping: 'standard',
      axes: [0, 0, 0, 0],
      buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })),
      vibrationActuator: {
        playEffect: () => Promise.resolve('complete'),
        reset: () => Promise.resolve('complete'),
      },
    },
  ];
  navigator.getGamepads = () => window.__fakeGamepads;
  const OrigWS = window.WebSocket;
  window.WebSocket = class extends OrigWS {
    send(data) {
      try {
        const m = JSON.parse(data);
        if (m && m.t === 'pad') {
          window.__padSendLog.push({
            at: Date.now(),
            slot: m.slot || 1,
            b0: m.b && m.b[0] ? 1 : 0,
          });
        }
      } catch (_) {}
      return super.send(data);
    }
  };
});

async function sampleVideo(p, n) {
  return p.evaluate(async (n) => {
    const source = document.getElementById('wsCanvas');
    const canvas = document.createElement('canvas');
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    const samples = [];
    for (let k = 0; k < n; k++) {
      await new Promise((r) => setTimeout(r, 100));
      const w = source.width;
      const h = source.height;
      if (!w || !h) continue;
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      ctx.drawImage(source, 0, 0, w, h);
      const data = ctx.getImageData(0, 0, w, h).data;
      let ts = 0;
      for (let i = 0; i < 32; i++) {
        const col = i % 16;
        const row = Math.floor(i / 16);
        const cx = Math.round((col + 0.5) * w / 16);
        const cy = Math.round((row + 0.5) * h / 2);
        let sum = 0;
        let count = 0;
        for (let dy = -3; dy <= 3; dy++) {
          for (let dx = -3; dx <= 3; dx++) {
            const x = Math.min(w - 1, Math.max(0, cx + dx));
            const y = Math.min(h - 1, Math.max(0, cy + dy));
            const idx = (y * w + x) * 4;
            sum += data[idx] + data[idx + 1] + data[idx + 2];
            count += 3;
          }
        }
        if (sum / count > 127) ts += 2 ** i;
      }
      ts = ts >>> 0;
      const lat = ((Date.now() >>> 0) - ts) >>> 0;
      if (lat < 10000) samples.push(lat);
    }
    return { samples, width: source.width, height: source.height };
  }, n);
}

try {
  await page.goto(base + '/?transport=' + encodeURIComponent(transport), {
    waitUntil: 'domcontentloaded',
  });
  await page
    .waitForFunction(
      () =>
        (document.getElementById('connectBtn') && document.getElementById('connectBtn').disabled) ||
        (window.__gshineState && window.__gshineState().ws === 1),
      null,
      { timeout: 5000 }
    )
    .catch(() => {});
  if (await page.isEnabled('#connectBtn')) await page.click('#connectBtn');
  await page.waitForFunction(
    () => {
      const s = window.__gshineState && window.__gshineState();
      return s && s.ws === 1 && s.frames > 5;
    },
    null,
    { timeout: 30000 }
  );
  await page.evaluate(() => { if (window.__gshineSetStreamStats) window.__gshineSetStreamStats(true); });
  await sleep(1200);
  const video = await sampleVideo(page, videoSamples);
  // Latence manette : changement d'état fake pad -> appui visible sur uinput.
  const pad = await page.evaluate(async (trials) => {
    const wait = (ms) => new Promise((r) => setTimeout(r, ms));
    await wait(300);
    const gp = window.__fakeGamepads[0];
    const btn = gp.buttons[0];
    for (let i = 0; i < trials; i++) {
      const t0 = Date.now();
      window.__padTrials.push(t0);
      btn.pressed = true;
      btn.value = 1;
      await wait(120);
      btn.pressed = false;
      btn.value = 0;
      await wait(120);
    }
    await wait(200);
    const sends = window.__padSendLog.filter((e) => e.b0 === 1);
    const trialsOut = window.__padTrials.map((t0, i) => ({
      t0,
      sendAt: sends[i] ? sends[i].at : null,
    }));
    return { trials: trialsOut, pressSends: sends.length };
  }, padTrials);

  let late = null;
  if (lateJoiner) {
    const latePage = await browser.newPage({ viewport: { width: 1000, height: 650 } });
    const lateErrors = [];
    latePage.on('pageerror', (e) => lateErrors.push(e.message));
    await latePage.goto(base + '/?transport=' + encodeURIComponent(transport), {
      waitUntil: 'domcontentloaded',
    });
    await latePage.waitForFunction(
      () => {
        const s = window.__gshineState && window.__gshineState();
        return s && s.ws === 1 && s.frames > 5;
      },
      null,
      { timeout: 30000 }
    );
    await sleep(500);
    const lateVideo = await sampleVideo(latePage, 10);
    const lateInfo = await latePage.evaluate(() => ({
      state: window.__gshineState(),
      transport: window.__gshineTransport ? window.__gshineTransport() : null,
      ui: window.__gshineVideoUi ? window.__gshineVideoUi() : null,
    }));
    await latePage.close();
    late = { video: lateVideo, info: lateInfo, pageErrors: lateErrors };
  }

  let relaunchInfo = null;
  if (relaunch) {
    const before = await page.evaluate(async () => {
      const r = await fetch('/api/status', { cache: 'no-store' });
      return r.json();
    });
    // Bascule FPS (réglage structurel) : forces un réglage en attente puis
    // une relance explicite via le bouton Relancer.
    const newFps = benchFps === 30 ? 60 : 30;
    await page.evaluate(() => { const b = document.getElementById('settingsSubmenuBtn'); if (b && b.getAttribute('aria-expanded') === 'false') b.click(); });
    await sleep(120);
    await page.selectOption('#fpsSelect', String(newFps));
    await page.waitForFunction(
      () => {
        const p = window.__gshinePendingSettings && window.__gshinePendingSettings();
        return p && p.pending && p.buttonHidden === false && p.buttonDisabled === false;
      },
      null,
      { timeout: 10000 }
    );
    const pending = await page.evaluate(() => window.__gshinePendingSettings());
    await page.click('#applyRestartBtn');
    await page.waitForFunction(
      async (oldPid) => {
        const r = await fetch('/api/status', { cache: 'no-store' });
        const d = await r.json();
        return d.running && d.pid && d.pid !== oldPid && !d.pending_restart;
      },
      before.pid,
      { timeout: 30000 }
    );
    // Attendre que le flux reprenne après la bascule (overlay masqué, frames).
    await page.waitForFunction(
      () => {
        const s = window.__gshineState && window.__gshineState();
        const ui = window.__gshineVideoUi && window.__gshineVideoUi();
        return s && s.ws === 1 && ui && ui.state === 'playing';
      },
      null,
      { timeout: 30000 }
    );
    // Laisser passer le premier cycle encodeur/image clé après la bascule.
    await sleep(2000);
    const postVideo = await sampleVideo(page, 10);
    const after = await page.evaluate(async () => {
      const r = await fetch('/api/status', { cache: 'no-store' });
      return r.json();
    });
    const postInfo = await page.evaluate(() => ({
      state: window.__gshineState ? window.__gshineState() : null,
      transport: window.__gshineTransport ? window.__gshineTransport() : null,
      ui: window.__gshineVideoUi ? window.__gshineVideoUi() : null,
      pending: window.__gshinePendingSettings ? window.__gshinePendingSettings() : null,
    }));
    relaunchInfo = {
      before: { pid: before.pid, running: before.running, settings: before.settings },
      pending,
      after: { pid: after.pid, running: after.running, settings: after.settings, active_settings: after.active_settings },
      video: postVideo,
      info: postInfo,
    };
  }

  const stats = null;
  const transportInfo = await page.evaluate(() => ({
    state: window.__gshineState ? window.__gshineState() : null,
    transport: window.__gshineTransport ? window.__gshineTransport() : null,
    ui: window.__gshineVideoUi ? window.__gshineVideoUi() : null,
  }));
  if (shotPath) await page.screenshot({ path: shotPath });
  console.log('BENCH_JSON ' + JSON.stringify({ video, pad, stats, transportInfo, late, relaunch: relaunchInfo, pageErrors }));
  await browser.close();
  if (pageErrors.length) process.exit(2);
} catch (e) {
  console.error('BENCH_ERROR', e);
  try {
    const dump = await page.evaluate(() => ({
      state: window.__gshineState ? window.__gshineState() : null,
      transport: window.__gshineTransport ? window.__gshineTransport() : null,
    }));
    console.error('BENCH_DUMP', JSON.stringify(dump));
  } catch (_) {}
  await browser.close();
  process.exit(1);
}
