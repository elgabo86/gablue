import { createRequire } from 'node:module';
import path from 'node:path';
const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');
const base = process.env.TEST_BASE;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(c, m) { console.log((c ? 'OK   ' : 'FAIL ') + m); if (!c) failures.push(m); }
const browser = await chromium.launch({ headless: true, args: ['--no-sandbox', '--disable-dev-shm-usage'] });
const out = { failures, steps: {} };
const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
await ctx.addInitScript(() => {
  window.__vibrations = [];
  try {
    Object.defineProperty(navigator, 'vibrate', {
      configurable: true, writable: true,
      value: (p) => { window.__vibrations.push(p); return true; },
    });
  } catch (_) { navigator.vibrate = (p) => { window.__vibrations.push(p); return true; }; }
  window.__fakeGamepads = [];
  navigator.getGamepads = () => window.__fakeGamepads;
});
const page = await ctx.newPage();
const errs = []; page.on('pageerror', (e) => errs.push(e.message));
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineRumbleState && window.__gshineState && window.__gshineTouchPadState, null, { timeout: 15000 });
  await page.evaluate(() => { const b = document.getElementById('connectBtn'); if (b && !b.disabled) b.click(); });
  await page.waitForFunction(() => window.__gshineState().ws === 1, null, { timeout: 10000 });
  await sleep(300);
  out.steps.initial = await page.evaluate(() => ({ rumble: window.__gshineRumbleState(), touch: window.__gshineTouchPadState(), checked: document.getElementById('rumbleToggle').checked, vibrations: window.__vibrations.slice() }));
  check(out.steps.initial.touch.visible === true && out.steps.initial.rumble.touchSupported === true && out.steps.initial.rumble.enabled === false && out.steps.initial.checked === false,
    'mobile tactile visible, navigator.vibrate simulé détecté, vibrations désactivées par défaut : ' + JSON.stringify({ t: out.steps.initial.touch.visible, r: out.steps.initial.rumble.touchSupported, enabled: out.steps.initial.rumble.enabled, checked: out.steps.initial.checked }));
  await page.evaluate(() => { window.__vibrations = []; window.__gshineTestRumble({ slot: 1, strong: 0.6, weak: 0.3, duration: 300 }); });
  await sleep(300);
  out.steps.defaultOff = await page.evaluate(() => window.__vibrations.slice());
  check(out.steps.defaultOff.every((v) => v === 0), 'vibrations mobiles par défaut : aucune vibration : ' + JSON.stringify(out.steps.defaultOff));
  await page.evaluate(() => { window.__gshineSetRumble(true); window.__vibrations = []; window.__gshineTestRumble({ slot: 1, strong: 0.6, weak: 0.3, duration: 300 }); });
  await sleep(900);
  out.steps.played = await page.evaluate(() => ({ vibrations: window.__vibrations.slice(), state: window.__gshineRumbleState(), diag: window.__gshineRumbleState().diag }));
  check(out.steps.played.vibrations.some((v) => typeof v === 'number' && v > 0 && v <= 300) && out.steps.played.state.touchVibrations >= 1 && out.steps.played.state.lastTouchPattern > 0,
    'rumble jeu sur manette tactile activée → navigator.vibrate appelé (≤300 ms) : ' + JSON.stringify(out.steps.played));
  await page.evaluate(() => window.__gshineSetRumble(false));
  await sleep(80);
  const before = await page.evaluate(() => window.__vibrations.length);
  await page.evaluate(() => window.__gshineTestRumble({ slot: 1, strong: 0.8, weak: 0.8, duration: 300 }));
  await sleep(250);
  out.steps.disabled = await page.evaluate((n) => ({ added: window.__vibrations.slice(n), state: window.__gshineRumbleState(), checked: document.getElementById('rumbleToggle').checked }), before);
  check(out.steps.disabled.state.enabled === false && out.steps.disabled.checked === false && out.steps.disabled.added.every((v) => v === 0),
    'option Vibration désactivée : aucune vibration tactile : ' + JSON.stringify(out.steps.disabled.added));
  await page.evaluate(() => { window.__vibrations = []; window.__gshineSetRumble(true); window.__gshineTestRumble({ slot: 1, strong: 0.5, weak: 0.5, duration: 200 }); });
  await sleep(150);
  await page.evaluate(() => window.__gshineTestRumble({ slot: 1, strong: 0, weak: 0, duration: 0 }));
  await sleep(120);
  out.steps.stopped = await page.evaluate(() => ({ vibrations: window.__vibrations.slice(), state: window.__gshineRumbleState() }));
  check(out.steps.stopped.vibrations.some((v) => v > 0) && out.steps.stopped.vibrations[out.steps.stopped.vibrations.length - 1] === 0 && out.steps.stopped.state.touchActive === false,
    'réactivation puis stop rumble : vibrate(0) et état inactif : ' + JSON.stringify(out.steps.stopped));
  check(errs.length === 0, 'aucune pageerror : ' + JSON.stringify(errs));
  console.log('TOUCH_VIBRATION_JSON ' + JSON.stringify(out));
} catch (e) { out.error = String(e && e.stack ? e.stack : e); failures.push('exception'); console.log('TOUCH_VIBRATION_JSON ' + JSON.stringify(out)); console.error(out.error); }
finally { try { await ctx.close(); } catch (_) {} try { await browser.close(); } catch (_) {} }
if (failures.length) process.exit(1);
