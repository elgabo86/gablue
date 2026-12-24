// Preuve headless TK-35 : décodeur volontairement lent (coût par image
// proportionnel aux pixels) en WS+WebCodecs. Vérifie que la file du
// VideoDecoder reste bornée, que la latence ne dérive pas, que le client
// resynchronise sur image clé et que le contrôleur Auto baisse l'échelle.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const pixelNs = parseFloat(process.env.SLOW_PIXEL_NS || '24');
const samples = parseInt(process.env.SLOW_SAMPLES || '55', 10);
const expectOverload = process.env.SLOW_EXPECT_OVERLOAD === '1';
const expectGuardOnly = process.env.SLOW_EXPECT_GUARD === '1';
const label = process.env.SLOW_LABEL || 'config';
const shotPath = process.env.SLOW_SCREENSHOT || '';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(cond, msg) {
  console.log((cond ? 'OK   ' : 'FAIL ') + msg);
  if (!cond) failures.push(msg);
}

function statsOf(values) {
  if (!values.length) return { count: 0 };
  const v = values.slice().sort((a, b) => a - b);
  const pct = (p) => v[Math.min(v.length - 1, Math.round(p * (v.length - 1)))];
  const mean = v.reduce((a, b) => a + b, 0) / v.length;
  const median = v.length % 2 ? v[(v.length - 1) / 2] : (v[v.length / 2 - 1] + v[v.length / 2]) / 2;
  return {
    count: v.length,
    median: +median.toFixed(1),
    mean: +mean.toFixed(1),
    min: +v[0].toFixed(1),
    p95: +pct(0.95).toFixed(1),
    max: +v[v.length - 1].toFixed(1),
  };
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage', '--autoplay-policy=no-user-gesture-required'],
});
const page = await browser.newPage({ viewport: { width: 1100, height: 720 } });
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));
await page.addInitScript(
  ({ pixelNs }) => {
    window.__slowStats = {
      pixelNs,
      decodeCalls: 0,
      outputs: 0,
      maxQueue: 0,
      resets: 0,
      configures: 0,
      errors: [],
      costs: [],
    };
    const OrigVD = window.VideoDecoder;
    if (typeof OrigVD === 'function') {
      class SlowVideoDecoder {
        constructor(init = {}) {
          this._init = init;
          this._pending = [];
          this._timer = null;
          this._due = 0;
          this._cost = 30;
          this._native = new OrigVD({
            output: (frame) => {
              window.__slowStats.outputs++;
              try {
                if (init.output) init.output(frame);
              } catch (e) {
                window.__slowStats.errors.push('output: ' + (e && e.message ? e.message : String(e)));
                throw e;
              }
            },
            error: (e) => {
              window.__slowStats.errors.push('decoder: ' + (e && e.message ? e.message : String(e)));
              if (init.error) init.error(e);
            },
          });
        }
        configure(cfg) {
          window.__slowStats.configures++;
          const w = Number(cfg && cfg.codedWidth) || 0;
          const h = Number(cfg && cfg.codedHeight) || 0;
          this._cost = Math.max(1, (w * h * window.__slowStats.pixelNs) / 1e6);
          window.__slowStats.costs.push({ w, h, costMs: +this._cost.toFixed(2) });
          this._native.configure(cfg);
        }
        reset() {
          window.__slowStats.resets++;
          this._pending = [];
          if (this._timer != null) {
            clearTimeout(this._timer);
            this._timer = null;
          }
          this._due = 0;
          this._native.reset();
        }
        close() {
          this._pending = [];
          if (this._timer != null) {
            clearTimeout(this._timer);
            this._timer = null;
          }
          this._native.close();
        }
        get decodeQueueSize() {
          const q = this._pending.length + (this._native.decodeQueueSize || 0);
          if (q > window.__slowStats.maxQueue) window.__slowStats.maxQueue = q;
          return q;
        }
        get state() {
          return this._native.state;
        }
        decode(chunk) {
          window.__slowStats.decodeCalls++;
          this._pending.push(chunk);
          this._schedule();
          const q = this._pending.length + (this._native.decodeQueueSize || 0);
          if (q > window.__slowStats.maxQueue) window.__slowStats.maxQueue = q;
        }
        flush() {
          return new Promise((resolve) => {
            const poll = () => {
              if (this._pending.length === 0 && !this._timer && this._native.decodeQueueSize === 0) {
                this._native.flush().then(resolve, resolve);
              } else {
                setTimeout(poll, 10);
              }
            };
            poll();
          });
        }
        _schedule() {
          if (this._timer != null || this._pending.length === 0) return;
          const now = performance.now();
          if (this._due < now) this._due = now;
          const delay = Math.max(0, this._due - now);
          this._timer = setTimeout(() => {
            this._timer = null;
            this._pump();
          }, delay);
        }
        _pump() {
          if (this._pending.length === 0) return;
          const chunk = this._pending.shift();
          try {
            this._native.decode(chunk);
          } catch (e) {
            window.__slowStats.errors.push('decode: ' + (e && e.message ? e.message : String(e)));
          }
          this._due = performance.now() + this._cost;
          this._schedule();
        }
      }
      if (OrigVD.isConfigSupported) {
        SlowVideoDecoder.isConfigSupported = OrigVD.isConfigSupported.bind(OrigVD);
      }
      window.VideoDecoder = SlowVideoDecoder;
    }
  },
  { pixelNs }
);

const out = { label, pixelNs, failures, pageErrors, config: {} };
try {
  await page.goto(base + '/?transport=ws', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () =>
      (document.getElementById('connectBtn') && !document.getElementById('connectBtn').disabled) ||
      (window.__gshineState && window.__gshineState().ws === 1),
    null,
    { timeout: 5000 }
  ).catch(() => {});
  if (await page.isEnabled('#connectBtn')) await page.click('#connectBtn');
  await page.waitForFunction(
    () => {
      const s = window.__gshineState && window.__gshineState();
      return s && s.ws === 1 && s.transport === 'ws' && s.frames > 5;
    },
    null,
    { timeout: 30000 }
  );
  await sleep(400);

  const run = await page.evaluate(async (n) => {
    const wait = (ms) => new Promise((r) => setTimeout(r, ms));
    const source = document.getElementById('wsCanvas');
    const tmp = document.createElement('canvas');
    const ctx = tmp.getContext('2d', { willReadFrequently: true });
    const rows = [];
    for (let k = 0; k < n; k++) {
      await wait(100);
      const w = source ? source.width : 0;
      const h = source ? source.height : 0;
      let ts = null;
      if (w > 0 && h > 0) {
        if (tmp.width !== w || tmp.height !== h) {
          tmp.width = w;
          tmp.height = h;
        }
        ctx.drawImage(source, 0, 0, w, h);
        const data = ctx.getImageData(0, 0, w, h).data;
        let bits = 0;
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
          if (sum / count > 127) bits += 2 ** i;
        }
        ts = bits >>> 0;
      }
      const age = ts == null ? null : (((Date.now() >>> 0) - ts) >>> 0);
      const t = window.__gshineTransport();
      const a = window.__gshineAdaptiveState ? window.__gshineAdaptiveState() : null;
      rows.push({
        atMs: k * 100,
        age: age != null && age < 20000 ? age : null,
        width: w,
        height: h,
        frames: t.frames,
        audioFrames: t.audioFrames,
        queueNow: t.decoderQueue,
        queueMax: t.queueMax,
        resyncs: t.resyncs,
        skipped: t.skippedFrames,
        awaitKeyframe: t.awaitKeyframe,
        bitrate: a && a.controller ? a.controller.bitrate : null,
        effective: a && a.controller ? a.controller.effective : null,
        ceiling: a && a.controller ? a.controller.decodeCeiling : null,
        serverQuality: a ? a.serverQuality : null,
      });
    }
    return {
      rows,
      transport: window.__gshineTransport(),
      state: window.__gshineState(),
      adaptive: window.__gshineAdaptiveState ? window.__gshineAdaptiveState() : null,
      slowStats: window.__slowStats,
      ui: window.__gshineVideoUi ? window.__gshineVideoUi() : null,
      settings: window.__gshineSettings ? window.__gshineSettings() : null,
    };
  }, samples);

  const ages = run.rows.map((r) => r.age).filter((v) => v != null);
  const lateRows = run.rows.slice(Math.floor(run.rows.length / 2));
  const lateAges = lateRows.map((r) => r.age).filter((v) => v != null);
  const earlyRows = run.rows.slice(0, Math.min(10, run.rows.length));
  const earlyAges = earlyRows.map((r) => r.age).filter((v) => v != null);
  const audioStart = run.rows[0] ? run.rows[0].audioFrames : 0;
  const audioEnd = run.rows[run.rows.length - 1]
    ? run.rows[run.rows.length - 1].audioFrames
    : 0;
  const last = run.rows[run.rows.length - 1] || {};
  const t = run.transport;
  const ctrl = run.adaptive && run.adaptive.controller ? run.adaptive.controller : {};
  const srvQ = run.adaptive && run.adaptive.serverQuality ? run.adaptive.serverQuality : null;
  out.config = {
    encoded: last.width ? [last.width, last.height] : null,
    codec: t.videoCodec,
    age_ms: statsOf(ages),
    early_age_ms: statsOf(earlyAges),
    late_age_ms: statsOf(lateAges),
    queue_max_app: t.queueMax,
    queue_max_slow_wrapper: run.slowStats ? run.slowStats.maxQueue : null,
    resyncs: t.resyncs,
    skipped_frames: t.skippedFrames,
    frames: t.frames,
    audio_frames: t.audioFrames,
    audio_delta: (audioEnd || 0) - (audioStart || 0),
    video_bytes: t.videoBytes,
    adaptive: {
      bitrate: ctrl.bitrate,
      effective: ctrl.effective,
      scale: ctrl.scale,
      decode_ceiling: ctrl.decodeCeiling,
      server_quality: srvQ,
    },
    slow_configures: run.slowStats ? run.slowStats.costs : [],
    slow_resets: run.slowStats ? run.slowStats.resets : null,
    errors: t.errors,
    fallback: t.fallback,
  };

  check(pageErrors.length === 0, label + ' : aucune pageerror');
  check(t.mode === 'ws', label + ' : transport WS+WebCodecs actif');
  check(/^avc1\./.test(t.videoCodec || ''), label + ' : codec H264 baseline conservé (' + t.videoCodec + ')');
  check(t.fallback === false, label + ' : pas de repli WebRTC');
  check((t.errors || []).length === 0, label + ' : aucune erreur WebCodecs');
  check(out.config.frames > 30, label + ' : flux décodé vivant (' + out.config.frames + ' frames)');
  check(out.config.audio_delta > 0, label + ' : audio Opus toujours décodé (+' + out.config.audio_delta + ')');
  check(ages.length >= 10, label + ' : âge image échantillonné (' + ages.length + ' mesures)');
  check(
    (t.queueMax || 0) <= 12 && (run.slowStats.maxQueue || 0) <= 14,
    label + ' : file VideoDecoder bornée (app max ' + t.queueMax + ', wrapper max ' + run.slowStats.maxQueue + ')'
  );
  check(
    out.config.age_ms.median < 500 && out.config.age_ms.p95 < 1000,
    label + ' : latence bornée (méd ' + out.config.age_ms.median + ' ms, p95 ' + out.config.age_ms.p95 + ' ms, max ' + out.config.age_ms.max + ' ms)'
  );
  check(
    out.config.late_age_ms.median < 500,
    label + ' : pas de dérive cumulative (fin méd ' + out.config.late_age_ms.median + ' ms vs début ' + out.config.early_age_ms.median + ' ms)'
  );
  if (expectOverload || expectGuardOnly) {
    check(
      (t.resyncs || 0) >= 1 && (t.skippedFrames || 0) > 0,
      label + ' : resynchronisation image clé déclenchée (resyncs=' + t.resyncs + ', trames abandonnées=' + t.skippedFrames + ')'
    );
  }
  if (expectOverload) {
    check(
      ctrl.decodeCeiling < 6000000 &&
        (ctrl.effective === 'low' || ctrl.effective === 'medium') &&
        srvQ &&
        srvQ.scale <= 0.75 &&
        srvQ.effective !== 'high',
      label + ' : qualité Auto abaissée (effectif ' + ctrl.effective + ' ' + ctrl.bitrate + ', plafond décodeur ' + ctrl.decodeCeiling + ', serveur ' + JSON.stringify(srvQ) + ')'
    );
  } else if (expectGuardOnly) {
    const q = run.settings ? run.settings.quality : null;
    check(
      q !== 'auto',
      label + ' : qualité fixe ' + q + ' laissée au choix utilisateur, seule la file est bornée'
    );
  } else {
    check(
      (t.resyncs || 0) === 0 && (t.skippedFrames || 0) === 0,
      label + ' : décodeur assez rapide, aucune resynchronisation (resyncs=' + t.resyncs + ')'
    );
    check(
      srvQ && srvQ.effective === 'medium',
      label + ' : qualité médium stable sans baisse (serveur ' + JSON.stringify(srvQ) + ')'
    );
  }
  if (shotPath) {
    await page.screenshot({ path: shotPath });
    out.shot = shotPath;
  }
  out.rowsTail = run.rows.slice(-6);
  console.log('SLOW_JSON ' + JSON.stringify(out));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
  failures.push('exception: ' + e);
  console.log('SLOW_JSON ' + JSON.stringify(out));
  console.error(out.error);
} finally {
  try { await browser.close(); } catch (_) {}
}
if (failures.length) process.exit(1);
