// Preuve headless TK-50 (sans jeu) : son activé par défaut, bouton pour le
// couper/réactiver avec persistance navigateur et état audio WS.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');
const base = process.env.TEST_BASE;
const shotDir = process.env.AUDIO_TOGGLE_SHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(cond, msg) {
  console.log((cond ? 'OK   ' : 'FAIL ') + msg);
  if (!cond) failures.push(msg);
}

const browser = await chromium.launch({ headless: true, args: ['--no-sandbox', '--disable-dev-shm-usage'] });
const pageErrors = [];
const out = { failures, pageErrors, steps: {}, shots: {} };
const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
const page = await ctx.newPage();
page.on('pageerror', (e) => pageErrors.push(e.message));
await page.addInitScript(() => {
  window.__fakeGamepads = [];
  navigator.getGamepads = () => window.__fakeGamepads;
});
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineAudioState && window.__gshineSettings, null, { timeout: 15000 });
  await sleep(200);
  out.steps.initial = await page.evaluate(() => window.__gshineAudioState());
  check(
    out.steps.initial.enabled === true &&
      out.steps.initial.button && out.steps.initial.button.pressed === 'true' &&
      out.steps.initial.button.text === '🔊' &&
      out.steps.initial.button.label === 'Couper le son' &&
      out.steps.initial.button.visible === true,
    'son activé par défaut (bouton 🔊, aria-pressed=true) : ' + JSON.stringify(out.steps.initial.button)
  );
  check(out.steps.initial.videoMuted === false, 'vidéo non muette par défaut : ' + out.steps.initial.videoMuted);

  await page.click('#audioBtn');
  await sleep(150);
  out.steps.muted = await page.evaluate(() => ({ state: window.__gshineAudioState(), stored: localStorage.getItem('gshine.audio') }));
  check(
    out.steps.muted.state.enabled === false &&
      out.steps.muted.state.videoMuted === true &&
      out.steps.muted.state.button.pressed === 'false' &&
      out.steps.muted.state.button.text === '🔇' &&
      out.steps.muted.state.button.label === 'Activer le son' &&
      out.steps.muted.stored === '0',
    'clic coupe le son (video.muted=true, bouton 🔇, localStorage=0) : ' + JSON.stringify(out.steps.muted)
  );
  out.shots.muted = path.join(shotDir, 'tk50-audio-muted.png');
  await page.screenshot({ path: out.shots.muted });

  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineAudioState, null, { timeout: 15000 });
  await sleep(200);
  out.steps.reloaded = await page.evaluate(() => window.__gshineAudioState());
  check(
    out.steps.reloaded.enabled === false &&
      out.steps.reloaded.videoMuted === true &&
      out.steps.reloaded.button && out.steps.reloaded.button.text === '🔇',
    'préférence coupée conservée après rechargement : ' + JSON.stringify(out.steps.reloaded)
  );

  await page.click('#audioBtn');
  await sleep(150);
  out.steps.unmuted = await page.evaluate(() => ({ state: window.__gshineAudioState(), stored: localStorage.getItem('gshine.audio') }));
  check(
    out.steps.unmuted.state.enabled === true &&
      out.steps.unmuted.state.videoMuted === false &&
      out.steps.unmuted.state.button.pressed === 'true' &&
      out.steps.unmuted.state.button.text === '🔊' &&
      out.steps.unmuted.stored === '1',
    'second clic réactive le son et persiste : ' + JSON.stringify(out.steps.unmuted)
  );

  // Mobile : bouton son visible dans l'en-tête, taille tactile.
  const mctx = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  const mp = await mctx.newPage();
  mp.on('pageerror', (e) => pageErrors.push('mobile: ' + e.message));
  await mp.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await mp.waitForFunction(() => window.__gshineAudioState, null, { timeout: 15000 });
  await sleep(200);
  out.steps.mobile = await mp.evaluate(() => {
    const b = document.getElementById('audioBtn');
    const r = b.getBoundingClientRect();
    return { state: window.__gshineAudioState(), w: Math.round(r.width), h: Math.round(r.height), x: Math.round(r.x) };
  });
  check(
    out.steps.mobile.state.enabled === true &&
      out.steps.mobile.state.button.visible === true &&
      out.steps.mobile.w >= 30 && out.steps.mobile.h >= 30 &&
      out.steps.mobile.x >= 0 && out.steps.mobile.x < 390,
    'mobile : bouton son visible et confortable : ' + JSON.stringify(out.steps.mobile)
  );
  await mctx.close();
  check(pageErrors.length === 0, 'aucune pageerror');
  console.log('AUDIO_TOGGLE_JSON ' + JSON.stringify(out));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
  failures.push('exception: ' + e);
  console.log('AUDIO_TOGGLE_JSON ' + JSON.stringify(out));
  console.error(out.error);
} finally {
  try { await ctx.close(); } catch (_) {}
  try { await browser.close(); } catch (_) {}
}
if (failures.length) process.exit(1);
