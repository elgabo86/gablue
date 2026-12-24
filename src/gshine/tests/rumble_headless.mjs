// Client Playwright de la preuve TK-24 : vibration jeu -> WS rumble -> bon
// actuator physique. Deux fausses manettes avec actuator (dual-rumble) ; on
// vérifie le bon slot, la durée bornée (< 5000 ms Chromium), le renouvellement
// des effets continus, le stop et le diagnostic exposé.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.RUMBLE_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const pageErrors = [];
const out = { pageErrors, steps: {} };
let ctx = null;
try {
  ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => pageErrors.push(e.message));
  await page.addInitScript(() => {
    window.__wsCount = 0;
    const OrigWS = window.WebSocket;
    window.WebSocket = class extends OrigWS {
      constructor(...args) {
        super(...args);
        if (!/[?&]audio=1(?:&|$)/.test(String(args[0] || ''))) window.__wsCount += 1;
      }
    };
    window.__fakeRumbleCalls = [[], [], []];
    const buttons = () => Array.from({ length: 17 }, () => ({ pressed: false, touched: false, value: 0 }));
    const makePad = (index) => ({
      index,
      id: 'Xbox 360 Controller (STANDARD GAMEPAD Vendor: 045e Product: 028e)',
      connected: true,
      mapping: 'standard',
      axes: [0, 0, 0, 0],
      buttons: buttons(),
      haptics: [],
      vibrationActuator: {
        type: 'dual-rumble',
        effects: ['dual-rumble'],
        playEffect(type, params) {
          window.__fakeRumbleCalls[index].push({ kind: 'play', type, ...params });
          return Promise.resolve('complete');
        },
        reset() {
          window.__fakeRumbleCalls[index].push({ kind: 'reset' });
          return Promise.resolve('complete');
        },
      },
    });
    const makeLegacyPad = (index) => ({
      index,
      id: 'Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: 09cc)',
      connected: true,
      mapping: 'standard',
      axes: [0, 0, 0, 0],
      buttons: buttons(),
      hapticActuators: [
        {
          type: 'dual-rumble',
          pulse(value, duration) {
            window.__fakeRumbleCalls[index].push({ kind: 'pulse', value, duration });
            return Promise.resolve(true);
          },
        },
      ],
    });
    const fakePads = [makePad(0), makePad(1), makeLegacyPad(2), null];
    Object.defineProperty(Navigator.prototype, 'getGamepads', {
      configurable: true,
      value: () => fakePads,
    });
  });
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => {
      const u = window.__gshinePadUiState && window.__gshinePadUiState();
      return (
        u &&
        u.roster.length === 3 &&
        u.roster.every((e) => e.station_id === u.clientStationId) &&
        u.rows.length >= 3
      );
    },
    null,
    { timeout: 20000 }
  );
  out.steps.setup = await page.evaluate(() => ({
    pads: window.__gshinePads(),
    ui: window.__gshinePadUiState(),
    rumble: window.__gshineRumbleState(),
  }));

  // Slot global 2 (deuxième manette) : seule la manette index 1 doit vibrer.
  await page.evaluate(() => {
    window.__gshineTestRumble({ slot: 2, strong: 0.75, weak: 0.25, duration: 60000 });
  });
  await page.waitForFunction(
    () => {
      const st = window.__gshineRumbleState();
      return (
        window.__fakeRumbleCalls[1].some((c) => c.kind === 'play') &&
        st.diag.plays >= 1
      );
    },
    null,
    { timeout: 8000 }
  );
  await sleep(120);
  out.steps.play = await page.evaluate(() => ({
    calls: window.__fakeRumbleCalls.map((arr) => arr.slice()),
    rumble: window.__gshineRumbleState(),
    wsCount: window.__wsCount,
  }));

  // Effet continu (60000 ms côté serveur) : renouvelé avant la limite Chromium.
  await page.waitForFunction(
    () => {
      const st = window.__gshineRumbleState();
      return st.diag.renewals >= 1 && st.diag.plays >= 2;
    },
    null,
    { timeout: 7000 }
  );
  out.steps.renewed = await page.evaluate(() => ({
    calls: window.__fakeRumbleCalls.map((arr) => arr.slice()),
    rumble: window.__gshineRumbleState(),
  }));

  // Stop : reset/arrêt sur le bon actuator.
  await page.evaluate(() => {
    window.__gshineTestRumble({ slot: 2, strong: 0, weak: 0, duration: 0 });
  });
  await page.waitForFunction(
    () => window.__fakeRumbleCalls[1].some((c) => c.kind === 'reset'),
    null,
    { timeout: 5000 }
  );
  await sleep(100);
  out.steps.stop = await page.evaluate(() => ({
    calls: window.__fakeRumbleCalls.map((arr) => arr.slice()),
    rumble: window.__gshineRumbleState(),
  }));

  // Slot sans manette : diagnostic explicite, aucune vibration parasite.
  await page.evaluate(() => {
    window.__gshineTestRumble({ slot: 4, strong: 1, weak: 1, duration: 500 });
  });
  await page.waitForFunction(
    () => {
      const st = window.__gshineRumbleState();
      return !!st.diag.padError;
    },
    null,
    { timeout: 5000 }
  );
  out.steps.unmapped = await page.evaluate(() => ({
    rumble: window.__gshineRumbleState(),
    calls: window.__fakeRumbleCalls.map((arr) => arr.slice()),
  }));
  // Repli API haptique héritée (Firefox/Zen) : pulse(value, duration) sur slot 3.
  await page.evaluate(() => {
    window.__gshineTestRumble({ slot: 3, strong: 0.8, weak: 0.4, duration: 60000 });
  });
  await page.waitForFunction(
    () => window.__fakeRumbleCalls[2].some((c) => c.kind === 'pulse'),
    null,
    { timeout: 8000 }
  );
  await sleep(120);
  out.steps.legacy = await page.evaluate(() => ({
    calls: window.__fakeRumbleCalls.map((arr) => arr.slice()),
    rumble: window.__gshineRumbleState(),
  }));
  await page.evaluate(() => {
    window.__gshineTestRumble({ slot: 3, strong: 0, weak: 0, duration: 0 });
  });
  await page.waitForFunction(
    () => window.__fakeRumbleCalls[2].some((c) => c.kind === 'pulse' && c.value === 0),
    null,
    { timeout: 5000 }
  );
  out.steps.legacyStop = await page.evaluate(() => ({
    calls: window.__fakeRumbleCalls.map((arr) => arr.slice()),
    rumble: window.__gshineRumbleState(),
  }));
  await page.screenshot({ path: path.join(shotDir, 'tk24-rumble.png') });
  out.shots = { rumble: path.join(shotDir, 'tk24-rumble.png') };
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try { if (ctx) await ctx.close(); } catch (_) {}
  try { await browser.close(); } catch (_) {}
}
console.log('RUMBLE_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
