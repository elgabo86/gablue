// Client Playwright/CDP pour le test réel Android 4G (TK-29).
// Se connecte à Chrome Android via adb forward + connectOverCDP, ouvre l'URL
// du tunnel Gshine, se connecte au mot de passe, attend le flux WS+WebCodecs,
// mesure l'âge de l'image (horloge corrigée par ws_ping/ws_pong), la cadence
// et la file du VideoDecoder, puis imprime ANDROID_JSON {...}.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const cdpUrl = process.env.ANDROID_CDP_URL || 'http://127.0.0.1:9222';
const base = process.env.TEST_BASE;
const password = process.env.TUNNEL_PASSWORD || '';
const samples = parseInt(process.env.ANDROID_VIDEO_SAMPLES || '40', 10);
const shotPath = process.env.ANDROID_SCREENSHOT || '';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function statsOf(values) {
  if (!values.length) return { count: 0 };
  const v = values.slice().sort((a, b) => a - b);
  const pct = (p) => v[Math.min(v.length - 1, Math.round(p * (v.length - 1)))];
  const mean = v.reduce((a, b) => a + b, 0) / v.length;
  const median = v.length % 2 ? v[(v.length - 1) / 2] : (v[v.length / 2 - 1] + v[v.length / 2]) / 2;
  return {
    count: v.length,
    median: +median.toFixed(2),
    mean: +mean.toFixed(2),
    min: +v[0].toFixed(2),
    p95: +pct(0.95).toFixed(2),
    p99: +pct(0.99).toFixed(2),
    max: +v[v.length - 1].toFixed(2),
  };
}

const browser = await chromium.connectOverCDP(cdpUrl);
const contexts = browser.contexts();
const context = contexts[0];
if (!context) throw new Error('aucun contexte Chrome Android via CDP');
let page = context.pages()[0];
if (!page) page = await context.newPage();
const pageErrors = [];
const consoleErrors = [];
page.on('pageerror', (e) => pageErrors.push(String(e && e.message ? e.message : e)));
page.on('console', (m) => {
  if (m.type() === 'error') consoleErrors.push(m.text());
});
await page.addInitScript(() => {
  window.__gshineTestSockets = [];
  window.__wsPongLog = [];
  const OrigWS = window.WebSocket;
  window.WebSocket = class extends OrigWS {
    constructor(...args) {
      super(...args);
      if (String(args[0] || '').includes('/ws')) {
        window.__gshineTestSockets.push(this);
        this.addEventListener('message', (ev) => {
          if (typeof ev.data !== 'string') return;
          try {
            const m = JSON.parse(ev.data);
            if (m && m.t === 'ws_pong' && m.t0 != null) {
              window.__wsPongLog.push({
                recvAt: Date.now(),
                t0: Number(m.t0),
                ts: Number(m.ts),
              });
            }
          } catch (_) {}
        });
      }
    }
  };
  window.__vdStats = { outputs: [], errors: [], maxQueue: 0, decodeCalls: 0, queueSum: 0 };
  if (typeof window.VideoDecoder === 'function') {
    const OrigVD = window.VideoDecoder;
    window.VideoDecoder = class extends OrigVD {
      constructor(init = {}) {
        const wrapped = Object.assign({}, init, {
          output: (frame, ...rest) => {
            window.__vdStats.outputs.push({
              at: Date.now(),
              perf: performance.now(),
              ts: frame.timestamp,
              w: frame.displayWidth,
              h: frame.displayHeight,
            });
            try {
              if (init.output) return init.output(frame, ...rest);
            } catch (e) {
              window.__vdStats.errors.push('output: ' + (e && e.message ? e.message : String(e)));
              throw e;
            }
          },
          error: (e) => {
            window.__vdStats.errors.push('decoder: ' + (e && e.message ? e.message : String(e)));
            if (init.error) init.error(e);
          },
        });
        super(wrapped);
      }
      decode(chunk) {
        window.__vdStats.decodeCalls++;
        const ret = super.decode(chunk);
        const q = this.decodeQueueSize;
        if (q > window.__vdStats.maxQueue) window.__vdStats.maxQueue = q;
        window.__vdStats.queueSum += q;
        return ret;
      }
    };
  }
});

async function waitStream(p, timeout) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const st = await p.evaluate(() => {
      const s = window.__gshineState ? window.__gshineState() : null;
      const b = document.getElementById('connectBtn');
      return {
        state: s,
        connectVisible: !!(b && !b.disabled && !b.hidden),
        login: !!document.getElementById('loginPassword'),
      };
    });
    if (st.login) return 'login';
    if (st.state && st.state.ws === 1 && st.state.transport === 'ws' && st.state.frames > 5) return 'stream';
    if (st.connectVisible) {
      await p.click('#connectBtn').catch(() => {});
      await sleep(300);
    } else {
      await sleep(300);
    }
  }
  throw new Error('flux WS+WebCodecs non établi dans le délai');
}

async function loginIfNeeded(p) {
  if (!(await p.locator('#loginPassword').count())) return false;
  await p.fill('#loginPassword', password);
  await p.click('#loginBtn');
  await p.waitForFunction(
    () => !document.getElementById('loginPassword') || (document.getElementById('loginError') && document.getElementById('loginError').textContent),
    null,
    { timeout: 20000 }
  );
  const err = await p.evaluate(() => {
    const el = document.getElementById('loginError');
    return el ? el.textContent : '';
  });
  if (err) throw new Error('login refusé: ' + err);
  return true;
}

try {
  await page.goto(base + '/?transport=ws', { waitUntil: 'domcontentloaded', timeout: 30000 });
  await loginIfNeeded(page);
  const res = await waitStream(page, 45000);
  if (res === 'login') {
    await loginIfNeeded(page);
    const res2 = await waitStream(page, 45000);
    if (res2 !== 'stream') throw new Error('phase inattendue: ' + res2);
  } else if (res !== 'stream') {
    throw new Error('phase inattendue: ' + res);
  }
  await sleep(1000);

  // Synchronisation d'horloge via ws_ping/ws_pong sur la session WS existante.
  const pongs = await page.evaluate(async () => {
    window.__wsPongLog.length = 0;
    const sock = window.__gshineTestSockets[window.__gshineTestSockets.length - 1];
    if (!sock || sock.readyState !== 1) return [];
    for (let i = 0; i < 6; i++) {
      sock.send(JSON.stringify({ t: 'ws_ping', t0: Date.now() }));
      await new Promise((r) => setTimeout(r, 120));
    }
    await new Promise((r) => setTimeout(r, 150));
    return window.__wsPongLog.slice();
  });
  const offsets = [];
  const rtts = [];
  for (const p of pongs) {
    const rtt = p.recvAt - p.t0;
    if (rtt >= 0 && rtt < 5000) {
      rtts.push(rtt);
      offsets.push(p.ts - (p.t0 + p.recvAt) / 2);
    }
  }
  offsets.sort((a, b) => a - b);
  const offsetMs = offsets.length ? offsets[Math.floor(offsets.length / 2)] : 0;

  const before = await page.evaluate(() => ({
    state: window.__gshineState ? window.__gshineState() : null,
    transport: window.__gshineTransport ? window.__gshineTransport() : null,
    vdIndex: window.__vdStats ? window.__vdStats.outputs.length : 0,
    vdDecodeCalls: window.__vdStats ? window.__vdStats.decodeCalls : 0,
    vdMaxQueue: window.__vdStats ? window.__vdStats.maxQueue : 0,
    now: Date.now(),
  }));

  const video = await page.evaluate(async (n) => {
    const src = document.getElementById('wsCanvas');
    if (!src) return { error: 'canvas wsCanvas absent', samples: [], width: 0, height: 0 };
    const ctx = src.getContext('2d');
    const w = src.width;
    const h = src.height;
    const out = [];
    for (let k = 0; k < n; k++) {
      await new Promise((r) => setTimeout(r, 100));
      if (!w || !h) continue;
      let ts = 0;
      for (let i = 0; i < 32; i++) {
        const col = i % 16;
        const row = Math.floor(i / 16);
        const cx = Math.round((col + 0.5) * w / 16);
        const cy = Math.round((row + 0.5) * h / 2);
        const x0 = Math.max(0, Math.min(w - 7, cx - 3));
        const y0 = Math.max(0, Math.min(h - 7, cy - 3));
        const patch = ctx.getImageData(x0, y0, 7, 7).data;
        let sum = 0;
        let count = 0;
        for (let p = 0; p < patch.length; p += 4) {
          sum += patch[p] + patch[p + 1] + patch[p + 2];
          count += 3;
        }
        if (sum / count > 127) ts += 2 ** i;
      }
      ts = ts >>> 0;
      const now = Date.now();
      const raw = ((now >>> 0) - ts) >>> 0;
      out.push({ raw, now });
    }
    return { samples: out, width: w, height: h };
  }, samples);

  const after = await page.evaluate((beforeIdx) => {
    const vd = window.__vdStats || { outputs: [], errors: [], maxQueue: 0, decodeCalls: 0, queueSum: 0 };
    return {
      state: window.__gshineState ? window.__gshineState() : null,
      transport: window.__gshineTransport ? window.__gshineTransport() : null,
      adaptive: window.__gshineAdaptiveState ? window.__gshineAdaptiveState() : null,
      clientProfile: window.__gshineClientProfile ? window.__gshineClientProfile() : null,
      ui: window.__gshineVideoUi ? window.__gshineVideoUi() : null,
      vdOutputs: vd.outputs.slice(beforeIdx).map((o) => ({ at: o.at, perf: o.perf, ts: o.ts, w: o.w, h: o.h })),
      vdErrors: vd.errors.slice(),
      vdMaxQueue: vd.maxQueue,
      vdDecodeCalls: vd.decodeCalls,
      vdQueueMean: vd.decodeCalls ? vd.queueSum / vd.decodeCalls : null,
      now: Date.now(),
      secureContext: window.isSecureContext,
      ua: navigator.userAgent,
      webCodecs: typeof VideoDecoder === 'function' && typeof AudioDecoder === 'function',
      pending: window.__gshinePendingSettings ? window.__gshinePendingSettings() : null,
    };
  }, before.vdIndex);

  if (shotPath) await page.screenshot({ path: shotPath }).catch(() => {});

  // raw est (horloge téléphone mod 2^32 - timestamp serveur) ; on repasse en
  // différence signée puis on ajoute l'offset serveur-téléphone mesuré par
  // ws_ping/ws_pong pour obtenir l'âge vrai de l'image.
  const rawSigned = video.samples.map((s) => (s.raw > 2147483648 ? s.raw - 4294967296 : s.raw));
  const ageSamples = rawSigned
    .map((v) => v + offsetMs)
    .filter((v) => v >= 0 && v < 5000);
  const outPerf = after.vdOutputs.map((o) => o.perf);
  const intervals = [];
  let maxGap = 0;
  let longGaps = 0;
  for (let i = 1; i < outPerf.length; i++) {
    const d = outPerf[i] - outPerf[i - 1];
    intervals.push(d);
    if (d > maxGap) maxGap = d;
    if (d > 250) longGaps++;
  }
  const spanMs = outPerf.length > 1 ? outPerf[outPerf.length - 1] - outPerf[0] : 0;
  const fps = spanMs > 0 ? ((outPerf.length - 1) * 1000) / spanMs : null;
  const stateDelta = (after.state?.frames || 0) - (before.state?.frames || 0);
  const audioDelta = (after.transport?.audioFrames || 0) - (before.transport?.audioFrames || 0);
  const bytesDelta = (after.transport?.videoBytes || 0) - (before.transport?.videoBytes || 0);
  const durationSec = (after.now - before.now) / 1000;

  const result = {
    video: {
      encoded: [video.width, video.height],
      age_raw_ms: statsOf(rawSigned),
      age_ms: statsOf(ageSamples),
      age_samples_ms: ageSamples.map((x) => +x.toFixed(1)),
      clock_offset_ms: +offsetMs.toFixed(2),
      rtt_ms: statsOf(rtts),
      pong_count: pongs.length,
    },
    cadence: {
      vd_outputs: after.vdOutputs.length,
      vd_span_ms: +spanMs.toFixed(1),
      vd_fps: fps == null ? null : +fps.toFixed(2),
      vd_interval_ms: statsOf(intervals),
      vd_max_gap_ms: +maxGap.toFixed(1),
      vd_long_gaps_gt_250ms: longGaps,
      state_frames_delta: stateDelta,
      state_fps: durationSec > 0 ? +(stateDelta / durationSec).toFixed(2) : null,
      audio_frames_delta: audioDelta,
      video_bytes_delta: bytesDelta,
      video_kbps: durationSec > 0 ? +((bytesDelta * 8) / durationSec / 1000).toFixed(1) : null,
    },
    decoder: {
      queue_max_wrapper: after.vdMaxQueue,
      queue_max_app: after.transport?.queueMax ?? null,
      queue_current: after.transport?.decoderQueue ?? null,
      queue_mean_wrapper: after.vdQueueMean == null ? null : +after.vdQueueMean.toFixed(2),
      decode_calls: after.vdDecodeCalls - before.vdDecodeCalls,
      errors: after.vdErrors,
    },
    transport: {
      mode: after.transport?.mode,
      codec: after.transport?.videoCodec,
      inits: after.transport?.inits,
      frames: after.transport?.frames,
      audio_frames: after.transport?.audioFrames,
      video_bytes: after.transport?.videoBytes,
      audio_bytes: after.transport?.audioBytes,
      queue_max: after.transport?.queueMax,
      queue_peak: after.transport?.queuePeak,
      resyncs: after.transport?.resyncs,
      skipped_frames: after.transport?.skippedFrames,
      await_keyframe: after.transport?.awaitKeyframe,
      adaptive: after.adaptive,
      jitter_ms: after.transport?.jitterMs,
      rtt_ms: after.transport?.rttMs,
      errors: after.transport?.errors,
      fallback: after.transport?.fallback,
      audio_ctx_state: after.transport?.audioCtxState,
      audio_resyncs: after.transport?.audioResyncs,
      audio_dropped: after.transport?.audioDropped,
      audio_ahead_s: after.transport?.audioAheadS,
      audio_max_ahead_s: after.transport?.audioMaxAheadS,
      audio_base_latency: after.transport?.audioBaseLatency,
      audio_output_latency: after.transport?.audioOutputLatency,
      audio_decoder_queue: after.transport?.audioDecoderQueue,
      badge: after.transport?.badge,
    },
    ui: after.ui,
    client_profile: after.clientProfile,
    secure_context: after.secureContext,
    webcodecs: after.webCodecs,
    ua: after.ua,
    state_before: before.state,
    state_after: after.state,
    page_errors: pageErrors,
    console_errors: consoleErrors,
  };
  console.log('ANDROID_JSON ' + JSON.stringify(result));
  await page.goto('about:blank').catch(() => {});
  await browser.close();
  process.exit(0);
} catch (e) {
  console.error('ANDROID_ERROR', e && e.stack ? e.stack : e);
  try {
    const dump = await page.evaluate(() => ({
      href: location.href,
      title: document.title,
      state: window.__gshineState ? window.__gshineState() : null,
      transport: window.__gshineTransport ? window.__gshineTransport() : null,
      errors: window.__gshineErrors ? window.__gshineErrors() : null,
      login: !!document.getElementById('loginPassword'),
      connect: !!document.getElementById('connectBtn'),
    }));
    console.error('ANDROID_DUMP', JSON.stringify(dump));
  } catch (_) {}
  await browser.close().catch(() => {});
  process.exit(1);
}
