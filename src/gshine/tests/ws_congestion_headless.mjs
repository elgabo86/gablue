// Preuve headless : flux 1080p/60 Auto sous étranglement réseau soudain.
// Un proxy TCP local limite la voie serveur → navigateur à 200 Ko/s pendant
// 4 s, puis relâche. Vérifie que l'audio ne coupe pas plusieurs secondes
// (contrôle de flux vidéo + priorité audio) et que l'Auto baisse rapidement.
import { createRequire } from 'node:module';
import net from 'node:net';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const targetPort = parseInt(process.env.TARGET_PORT || '0', 10);
const slowRate = parseInt(process.env.CONGESTION_RATE_BPS || '200000', 10);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(cond, msg) {
  console.log((cond ? 'OK   ' : 'FAIL ') + msg);
  if (!cond) failures.push(msg);
}

// Proxy TCP transparent ; seul le sens serveur → client est régulé.
let throttleBps = null;
const sockets = new Set();
const proxy = net.createServer((client) => {
  const upstream = net.connect({ host: '127.0.0.1', port: targetPort });
  client.setNoDelay(true);
  upstream.setNoDelay(true);
  sockets.add(client);
  sockets.add(upstream);
  client.pipe(upstream);
  upstream.on('data', (chunk) => {
    const rate = throttleBps;
    if (!rate) {
      if (!client.destroyed && client.write(chunk) === false) {
        upstream.pause();
        client.once('drain', () => {
          if (!upstream.destroyed) upstream.resume();
        });
      }
      return;
    }
    upstream.pause();
    const delay = Math.max(1, Math.round((chunk.length / rate) * 1000));
    setTimeout(() => {
      if (client.destroyed) return;
      client.write(chunk, () => {
        if (!upstream.destroyed) upstream.resume();
      });
    }, delay);
  });
  upstream.on('end', () => {
    try { client.end(); } catch (_) {}
  });
  client.on('end', () => {
    try { upstream.end(); } catch (_) {}
  });
  const kill = () => {
    sockets.delete(client);
    sockets.delete(upstream);
    try { upstream.destroy(); } catch (_) {}
    try { client.destroy(); } catch (_) {}
  };
  upstream.on('error', kill);
  client.on('error', kill);
  upstream.on('close', kill);
  client.on('close', kill);
});
await new Promise((resolve, reject) => {
  proxy.once('error', reject);
  proxy.listen(0, '127.0.0.1', resolve);
});
const proxyPort = proxy.address().port;
const base = `http://127.0.0.1:${proxyPort}`;

const browser = await chromium.launch({
  headless: true,
  args: [
    '--no-sandbox',
    '--disable-dev-shm-usage',
    '--autoplay-policy=no-user-gesture-required',
  ],
});
const page = await browser.newPage({ viewport: { width: 1100, height: 720 } });
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));
await page.addInitScript(() => {
  // Détecte un canvas effacé sans drawImage synchrone (frame noire au
  // changement de résolution/qualité).
  window.__canvasStats = { widthSets: 0, clearsWithoutDraw: 0, draws: 0 };
  const desc = Object.getOwnPropertyDescriptor(HTMLCanvasElement.prototype, 'width');
  if (desc && desc.set) {
    Object.defineProperty(HTMLCanvasElement.prototype, 'width', {
      configurable: true,
      get() { return desc.get.call(this); },
      set(v) {
        desc.set.call(this, v);
        if (this.id === 'wsCanvas') {
          window.__canvasStats.widthSets += 1;
          window.__canvasPendingClear = true;
          setTimeout(() => {
            if (window.__canvasPendingClear) {
              window.__canvasStats.clearsWithoutDraw += 1;
              window.__canvasPendingClear = false;
            }
          }, 0);
        }
      },
    });
  }
  const origDraw = CanvasRenderingContext2D.prototype.drawImage;
  CanvasRenderingContext2D.prototype.drawImage = function (...args) {
    if (this.canvas && this.canvas.id === 'wsCanvas') {
      window.__canvasStats.draws += 1;
      window.__canvasPendingClear = false;
    }
    return origDraw.apply(this, args);
  };
});
const out = { failures, pageErrors, slowRateBps: slowRate, phases: {} };
try {
  await page.goto(base + '/?transport=ws', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => {
      const s = window.__gshineState && window.__gshineState();
      const t = window.__gshineTransport && window.__gshineTransport();
      const v = window.__gshineVideoUi && window.__gshineVideoUi();
      const a = window.__gshineAdaptiveState && window.__gshineAdaptiveState();
      return (
        s && s.ws === 1 && s.transport === 'ws' &&
        t && t.frames > 10 && t.audioFrames > 20 &&
        v && v.state === 'playing' &&
        a && a.activeQualityMode === 'auto' && a.controller && a.controller.samples > 2
      );
    },
    null,
    { timeout: 40000 }
  );
  // Geste utilisateur (déverrouille l'AudioContext si nécessaire).
  await page.mouse.click(5, 5);
  await sleep(300);

  await page.evaluate(() => {
    window.__cs = [];
    window.__csMarks = {};
    window.__csTimer = setInterval(() => {
      const t = window.__gshineTransport();
      const a = window.__gshineAdaptiveState ? window.__gshineAdaptiveState() : null;
      const c = a && a.controller ? a.controller : null;
      window.__cs.push({
        at: performance.now(),
        frames: t.frames,
        audioFrames: t.audioFrames,
        audioResyncs: t.audioResyncs,
        audioDropped: t.audioDropped,
        resyncs: t.resyncs,
        skipped: t.skippedFrames,
        decoderQueue: t.decoderQueue,
        rttMs: t.rttMs,
        pingAgeMs: t.pingAgeMs,
        serverDropped: t.serverDropped,
        bitrate: c ? c.bitrate : null,
        effective: c ? c.effective : null,
        reasons: c && c.lastReasons ? c.lastReasons.slice() : [],
        mode: a ? a.activeQualityMode : null,
        serverQuality: a ? a.serverQuality : null,
        ctx: t.audioCtxState,
      });
    }, 100);
  });

  // Chauffe : l'Auto monte jusqu'à 10 Mbit/s.
  await sleep(8000);
  out.phases.warm = await page.evaluate(() => {
    window.__csMarks.warm = performance.now();
    const a = window.__gshineAdaptiveState();
    return {
      adaptive: a,
      transport: window.__gshineTransport(),
      changes: a && a.controller ? a.controller.changes : [],
    };
  });
  check(
    out.phases.warm.adaptive.controller.bitrate >= 6000000,
    'chauffe : Auto monté (' + out.phases.warm.adaptive.controller.bitrate + ' bit/s, ' + out.phases.warm.adaptive.controller.effective + ')'
  );
  check(out.phases.warm.transport.audioCtxState === 'running', 'contexte audio actif');

  // Étranglement réseau 4 s.
  throttleBps = slowRate;
  await page.evaluate(() => {
    window.__csMarks.slowStart = performance.now();
  });
  await sleep(4000);
  out.phases.slow = await page.evaluate(() => {
    window.__csMarks.slowEnd = performance.now();
    const a = window.__gshineAdaptiveState();
    return { adaptive: a, transport: window.__gshineTransport() };
  });
  // Reprise 4 s.
  throttleBps = null;
  await page.evaluate(() => {
    window.__csMarks.recStart = performance.now();
  });
  await sleep(4000);
  out.phases.rec = await page.evaluate(() => {
    window.__csMarks.recEnd = performance.now();
    clearInterval(window.__csTimer);
    window.__csTimer = null;
    const a = window.__gshineAdaptiveState();
    return {
      samples: window.__cs.slice(),
      marks: window.__csMarks,
      adaptive: a,
      transport: window.__gshineTransport(),
      videoUi: window.__gshineVideoUi(),
      canvasStats: Object.assign({}, window.__canvasStats),
    };
  });

  const samples = out.phases.rec.samples;
  out.phases.rec.sampleCount = samples.length;
  delete out.phases.rec.samples;
  const marks = out.phases.rec.marks;
  const windowSamples = samples.filter((s) => s.at >= marks.warm);
  // Silence audio : écart maximal entre deux augmentations de audioFrames.
  let lastIncrease = null;
  let lastCount = null;
  let maxAudioGap = 0;
  let maxAudioGapAt = null;
  for (const s of windowSamples) {
    if (lastCount == null) {
      lastCount = s.audioFrames;
      lastIncrease = s.at;
      continue;
    }
    if (s.audioFrames > lastCount) {
      const gap = s.at - lastIncrease;
      if (gap > maxAudioGap) {
        maxAudioGap = gap;
        maxAudioGapAt = lastIncrease - marks.warm;
      }
      lastIncrease = s.at;
      lastCount = s.audioFrames;
    }
  }
  if (lastIncrease != null) {
    const tail = samples[samples.length - 1].at - lastIncrease;
    if (tail > maxAudioGap) {
      maxAudioGap = tail;
      maxAudioGapAt = lastIncrease - marks.warm;
    }
  }
  const slowStart = marks.slowStart;
  const slowEnd = marks.slowEnd;
  const during = samples.filter((s) => s.at >= slowStart && s.at <= slowEnd);
  const after = samples.filter((s) => s.at > slowEnd);
  const minBitrate = Math.min(
    ...samples.filter((s) => s.at >= slowStart).map((s) => s.bitrate || Infinity)
  );
  const allDown = (out.phases.rec.adaptive.controller.changes || []).filter(
    (c) => c.direction === 'down'
  );
  const downChanges = allDown.filter((c) => c.severe);
  const pressureDownChanges = allDown.filter((c) => !c.severe && /pression/.test(c.reason || ''));
  const reasonsSeen = new Set();
  for (const s of samples.filter((s) => s.at >= slowStart)) {
    for (const r of s.reasons || []) reasonsSeen.add(r);
  }
  const serverDrops = (samples[samples.length - 1].serverDropped || 0) -
    (windowSamples[0].serverDropped || 0);
  const audioDelta = (samples[samples.length - 1].audioFrames || 0) -
    (windowSamples[0].audioFrames || 0);
  const resyncDelta = (samples[samples.length - 1].audioResyncs || 0) -
    (windowSamples[0].audioResyncs || 0);
  const droppedDelta = (samples[samples.length - 1].audioDropped || 0) -
    (windowSamples[0].audioDropped || 0);
  const last = samples[samples.length - 1];
  out.metrics = {
    maxAudioGapMs: Math.round(maxAudioGap),
    maxAudioGapAtMs: maxAudioGapAt == null ? null : Math.round(maxAudioGapAt),
    audioDelta,
    resyncDelta,
    droppedDelta,
    minBitrateAfterThrottle: Number.isFinite(minBitrate) ? minBitrate : null,
    finalBitrate: last.bitrate,
    finalEffective: last.effective,
    finalServerQuality: last.serverQuality,
    severeDownChanges: downChanges.map((c) => ({
      at: Math.round(c.at - slowStart),
      bitrate: c.bitrate,
      effective: c.effective,
      reason: c.reason,
    })),
    allDownChanges: allDown.map((c) => ({
      at: Math.round(c.at - slowStart),
      bitrate: c.bitrate,
      effective: c.effective,
      reason: c.reason,
      severe: !!c.severe,
    })),
    reasonsSeen: Array.from(reasonsSeen),
    serverDrops,
    duringSamples: during.length,
    afterSamples: after.length,
    framesTotal: last.frames,
    canvas: out.phases.rec.canvasStats,
  };
  check(pageErrors.length === 0, 'aucune pageerror (' + pageErrors.length + ')');
  check((last.frames || 0) > 30, 'vidéo toujours décodée (' + last.frames + ' images)');
  check(audioDelta > 200, 'audio reçu en continu (' + audioDelta + ' trames)');
  check(
    maxAudioGap < 400,
    'aucune coupure audio (écart max ' + Math.round(maxAudioGap) + ' ms à t=' + out.metrics.maxAudioGapAtMs + ' ms)'
  );
  check(
    resyncDelta === 0 && droppedDelta === 0,
    'aucun buffer audio abandonné (resyncs=' + resyncDelta + ', dropped=' + droppedDelta + ')'
  );
  check(
    out.metrics.canvas && out.metrics.canvas.clearsWithoutDraw === 0,
    'aucune frame noire au changement de qualité/résolution (canvas effacé sans image: ' +
      JSON.stringify(out.metrics.canvas) + ')'
  );
  const warmBitrate = (out.phases.warm.adaptive.controller.bitrate || 12000000);
  check(
    (downChanges.length + pressureDownChanges.length) >= 1 && minBitrate <= warmBitrate * 0.75,
    'Auto baisse vite sous congestion (' + downChanges.length + ' baisses sévères + ' +
      pressureDownChanges.length + ' baisses pression, min ' + out.metrics.minBitrateAfterThrottle + ' bit/s)'
  );
  check(
    reasonsSeen.has('pression') || reasonsSeen.has('serveur') || reasonsSeen.has('rtt') || reasonsSeen.has('pic') || reasonsSeen.has('gel'),
    'raison de congestion détectée (' + Array.from(reasonsSeen).join(',') + ')'
  );
  check(
    !out.metrics.finalServerQuality || out.metrics.finalServerQuality.effective !== 'veryhigh',
    'qualité serveur abaissée (' + JSON.stringify(out.metrics.finalServerQuality) + ')'
  );
  check(
    serverDrops > 0 || resyncDelta > 0 || reasonsSeen.has('pression'),
    'ralentissement serveur signalé (drops=' + serverDrops + ', resyncs=' + resyncDelta +
      ', pression=' + reasonsSeen.has('pression') + ')'
  );
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
  failures.push('exception: ' + e);
} finally {
  throttleBps = null;
  for (const s of sockets) {
    try { s.destroy(); } catch (_) {}
  }
  try { proxy.close(); } catch (_) {}
  try { await browser.close(); } catch (_) {}
}
out.failures = failures;
console.log('CONGESTION_JSON ' + JSON.stringify(out));
if (failures.length) process.exit(1);
