// Preuve headless TK-42 (sans jeu/gamescope) : planification audio WS bornée.
// Injecte un AudioContext simulé (horloge contrôlée) et pousse des trames via
// le hook __gshineTestAudioChunk : une rafale avec horloge figée doit
// resynchroniser/sauter les buffers (décalage borné), tandis qu'un flux
// temps réel (horloge qui avance de 10 ms/trame) reste sans resynchronisation.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');
const base = process.env.TEST_BASE;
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

async function openFakeClock() {
  const page = await browser.newPage();
  page.on('pageerror', (e) => pageErrors.push(e.message));
  await page.addInitScript(() => {
    window.__fakeAudio = { starts: [], stops: 0, connects: 0, rates: [] };
    class FakeAudioContext {
      constructor(opts) {
        window.__fakeAudio.opts = opts;
        this.state = 'running';
        this.currentTime = 0;
        this.baseLatency = 0.012;
        this.outputLatency = 0.045;
        this.destination = {};
        window.__fakeAC = this;
      }
      resume() { return Promise.resolve(); }
      close() { this.state = 'closed'; }
      createBuffer(ch, frames, rate) {
        const data = Array.from({ length: ch }, () => new Float32Array(frames));
        return {
          numberOfChannels: ch,
          length: frames,
          sampleRate: rate,
          duration: frames / rate,
          getChannelData: (c) => data[c],
        };
      }
      createBufferSource() {
        const node = {
          buffer: null,
          onended: null,
          playbackRate: { value: 1 },
          connect() { window.__fakeAudio.connects++; },
          disconnect() {},
          stop() { window.__fakeAudio.stops++; },
          start(t) {
            window.__fakeAudio.starts.push(t);
            window.__fakeAudio.rates.push(this.playbackRate.value);
          },
        };
        return node;
      }
    }
    window.AudioContext = FakeAudioContext;
  });
  await page.goto(base + '/?transport=ws', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineTestAudioChunk, null, { timeout: 10000 });
  return page;
}

const out = { failures, pageErrors, burst: null, realtime: null, latencyHint: null };
try {
  // 1) Rafale : horloge audio figée à 0, 40 trames poussées d'un coup.
  const burstPage = await openFakeClock();
  out.burst = await burstPage.evaluate(() => {
    let last = null;
    for (let i = 0; i < 40; i++) last = window.__gshineTestAudioChunk(480, 48000, 2);
    return { last, audio: window.__fakeAudio, opts: window.__fakeAudio.opts };
  });
  out.latencyHint = out.burst.opts;
  const b = out.burst.last;
  const maxStart = Math.max(...out.burst.audio.starts);
  check(b.frames === 40, 'rafale : 40 trames traitées (' + b.frames + ')');
  check(b.resyncs >= 1, 'rafale : dépassement de file détecté (' + b.resyncs + ')');
  check(
    b.dropped > 0 && out.burst.audio.stops === 0,
    'rafale : trames entrantes abandonnées sans couper le son en cours (dropped=' + b.dropped + ', stops=' + out.burst.audio.stops + ')'
  );
  check(
    b.maxAheadS <= 0.171 && maxStart <= 0.171,
    'rafale : décalage de planification borné (maxAhead=' + b.maxAheadS.toFixed(3) + 's, maxStart=' + maxStart.toFixed(3) + 's)'
  );
  check(
    out.burst.opts && out.burst.opts.latencyHint === 'interactive',
    'AudioContext créé avec latencyHint interactive'
  );
  check(b.ctxState === 'running', 'contexte audio actif');
  await burstPage.close();

  // 2) Temps réel : l'horloge avance de 10 ms par trame, pas de resync.
  const rtPage = await openFakeClock();
  out.realtime = await rtPage.evaluate(() => {
    let last = window.__gshineTestAudioChunk(480, 48000, 2);
    for (let i = 1; i < 30; i++) {
      window.__fakeAC.currentTime = i * 0.01;
      last = window.__gshineTestAudioChunk(480, 48000, 2);
    }
    return { last, audio: window.__fakeAudio };
  });
  const r = out.realtime.last;
  check(r.frames === 30 && r.resyncs === 0 && r.dropped === 0, 'temps réel : aucune resynchronisation ni perte (' + r.resyncs + '/' + r.dropped + ')');
  check(r.maxAheadS <= 0.05, 'temps réel : décalage planifié faible (' + r.maxAheadS.toFixed(3) + 's)');
  check(out.realtime.audio.stops === 0, 'temps réel : aucun buffer coupé');
  await rtPage.close();

  // 3) Dérive : après une rafale qui a rempli la file (~90 ms d'avance),
  // la régulation (playbackRate ≤ +0,2 %) doit vider la file petit à petit
  // sans resynchronisation ni coupure, jusqu'à la cible (~30-36 ms).
  const drainPage = await openFakeClock();
  out.drain = await drainPage.evaluate(() => {
    let last = null;
    for (let i = 0; i < 8; i++) last = window.__gshineTestAudioChunk(480, 48000, 2);
    const startAhead = last.aheadS;
    const startResyncs = last.resyncs;
    const startDropped = last.dropped;
    for (let i = 1; i <= 2000; i++) {
      window.__fakeAC.currentTime = i * 0.01;
      last = window.__gshineTestAudioChunk(480, 48000, 2);
    }
    const rates = window.__fakeAudio.rates;
    return {
      startAhead,
      endAhead: last.aheadS,
      endSmooth: last.aheadSmoothS,
      rate: last.rate,
      minRate: Math.min(...rates),
      maxRate: Math.max(...rates),
      resyncDelta: last.resyncs - startResyncs,
      droppedDelta: last.dropped - startDropped,
      stops: window.__fakeAudio.stops,
    };
  });
  const d = out.drain;
  check(
    d.endAhead <= d.startAhead - 0.025 && d.endAhead < 0.06,
    'dérive : la file se vide progressivement (' + d.startAhead.toFixed(3) + ' -> ' + d.endAhead.toFixed(3) + ' s)'
  );
  check(
    d.maxRate > 1.001 && d.maxRate <= 1.00201 && d.minRate === 1,
    'dérive : accélération douce bornée à +0,2 % (' + d.maxRate.toFixed(5) + ')'
  );
  check(
    d.resyncDelta === 0 && d.droppedDelta === 0 && d.stops === 0,
    'dérive : aucune resynchronisation ni coupure (' + d.resyncDelta + '/' + d.droppedDelta + '/' + d.stops + ')'
  );
  await drainPage.close();

  // 4) Geste tactile en cours de lecture (Android) : un pointerdown/touchstart
  // ne doit pas remettre wsAudioNextTime à zéro et chevaucher les buffers
  // déjà planifiés (causait des grésillements à chaque appui sur la manette).
  const gestPage = await openFakeClock();
  out.gesture = await gestPage.evaluate(() => {
    window.__gshineTestAudioChunk(480, 48000, 2);
    window.__fakeAC.currentTime = 0.005;
    window.__gshineTestAudioChunk(480, 48000, 2);
    window.__fakeAC.currentTime = 0.006;
    document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch' }));
    document.body.dispatchEvent(new Event('touchstart', { bubbles: true }));
    const last = window.__gshineTestAudioChunk(480, 48000, 2);
    return { starts: window.__fakeAudio.starts.slice(), audio: window.__fakeAudio, last };
  });
  const gstarts = out.gesture.starts;
  check(
    gstarts.length === 3 && Math.abs(gstarts[1] - gstarts[0] - 0.01) < 1e-6 && Math.abs(gstarts[2] - gstarts[1] - 0.01) < 1e-6,
    'geste tactile : planification continue sans chevauchement (' + gstarts.map((v) => v.toFixed(3)).join(', ') + ')'
  );
  check(
    out.gesture.last.resyncs === 0 && out.gesture.last.dropped === 0 && out.gesture.audio.stops === 0,
    'geste tactile : aucune resynchronisation ni coupure (' + out.gesture.last.resyncs + '/' + out.gesture.last.dropped + ')'
  );
  await gestPage.close();

  check(pageErrors.length === 0, 'aucune pageerror');
  const summary = {
    ok: failures.length === 0,
    failures,
    pageErrors,
    burst: out.burst.last,
    burst_max_ahead_s: b.maxAheadS,
    burst_max_start_s: maxStart,
    burst_stops: out.burst.audio.stops,
    realtime: out.realtime.last,
    drain: out.drain,
    gesture: out.gesture.last,
    gesture_starts: out.gesture.starts,
    latency_hint: out.latencyHint && out.latencyHint.latencyHint,
  };
  console.log('WS_AUDIO_JSON ' + JSON.stringify(summary));
} catch (e) {
  console.error('WS_AUDIO_ERROR', e && e.stack ? e.stack : e);
  failures.push('exception: ' + e);
} finally {
  try { await browser.close(); } catch (_) {}
}
if (failures.length) process.exit(1);
