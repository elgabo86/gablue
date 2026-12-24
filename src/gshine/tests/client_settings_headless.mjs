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
const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
const page = await ctx.newPage();
const errs = []; page.on('pageerror', (e) => errs.push(e.message));
const ui = () => page.evaluate(() => ({
  fps: document.getElementById('fpsSelect').value,
  size: document.getElementById('sizeSelect').value,
  quality: document.getElementById('qualitySelect').value,
  mango: document.getElementById('mangoHudToggle').checked,
  state: window.__gshineClientSettingsState(),
}));
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineClientSettingsState && window.__gshineSettings, null, { timeout: 15000 });
  await page.evaluate(() => { const b = document.getElementById('settingsSubmenuBtn'); if (b.getAttribute('aria-expanded') === 'false') b.click(); });
  await sleep(120);
  await page.selectOption('#fpsSelect', '30');
  await page.selectOption('#sizeSelect', '854x480');
  await page.selectOption('#qualitySelect', 'high');
  await page.click('#mangoHudToggle');
  await sleep(250);
  out.steps.changed = await ui();
  const s = out.steps.changed.state.saved || {};
  check(s.fps === 30 && s.size === '854x480' && s.quality === 'high' && s.mangohud === true &&
    out.steps.changed.state.storage && out.steps.changed.state.storage.includes('854x480'),
    'réglages modifiés sauvegardés dans localStorage client : ' + JSON.stringify(out.steps.changed.state));
  // Simule un serveur redémarré avec ses défauts : le cache client doit primer.
  await page.route('**/api/status', async (route) => {
    const r = await route.fetch();
    const d = await r.json();
    d.settings = { fps: 60, size: '1920x1080', max_size: '1920x1080', quality: 'auto', mangohud: false };
    d.active_settings = d.settings;
    d.pending_restart = false;
    await route.fulfill({ response: r, json: d });
  });
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineClientSettingsState && window.__gshineSettings, null, { timeout: 15000 });
  await sleep(400);
  out.steps.afterRestartSim = await ui();
  const a = out.steps.afterRestartSim;
  check(a.fps === '30' && a.size === '854x480' && a.quality === 'high' && a.mango === true,
    'rechargement avec serveur aux défauts : réglages restaurés depuis le cache client : ' + JSON.stringify(a));
  await page.unroute('**/api/status');
  await page.click('#connectBtn');
  await page.waitForFunction(() => window.__gshineState().ws === 1, null, { timeout: 10000 });
  await sleep(500);
  const st = await (await fetch(base + '/api/status')).json();
  out.steps.serverAfterSync = st.settings;
  check(st.settings.fps === 30 && st.settings.size === '854x480' && st.settings.quality === 'high' && st.settings.mangohud === true,
    'connexion WS : réglages du cache client synchronisés au serveur : ' + JSON.stringify(st.settings));
  check(st.settings_persisted === true,
    'serveur : réglages écrits dans le cache serveur indépendant de l\'hôte : ' + JSON.stringify({ persisted: st.settings_persisted }));
  // Nouvelle origine (tunnel Cloudflare au nom différent, local, Tailscale) :
  // aucun localStorage partagé, mais le cache serveur restaure les réglages.
  const ctxNew = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const pageNew = await ctxNew.newPage();
  const errsNew = []; pageNew.on('pageerror', (e) => errsNew.push(e.message));
  await pageNew.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await pageNew.waitForFunction(() => window.__gshineClientSettingsState && window.__gshineSettings, null, { timeout: 15000 });
  await sleep(400);
  out.steps.newOrigin = await pageNew.evaluate(() => ({
    fps: document.getElementById('fpsSelect').value,
    size: document.getElementById('sizeSelect').value,
    quality: document.getElementById('qualitySelect').value,
    mango: document.getElementById('mangoHudToggle').checked,
    state: window.__gshineClientSettingsState(),
  }));
  const n = out.steps.newOrigin;
  check(n.fps === '30' && n.size === '854x480' && n.quality === 'high' && n.mango === true &&
    n.state.serverPersisted === true,
    'nouvelle origine sans localStorage : réglages restaurés depuis le serveur : ' + JSON.stringify(n));
  check(errsNew.length === 0, 'nouvelle origine sans pageerror : ' + JSON.stringify(errsNew));
  await ctxNew.close();
  check(errs.length === 0, 'aucune pageerror : ' + JSON.stringify(errs));
  console.log('CLIENT_SETTINGS_JSON ' + JSON.stringify(out));
} catch (e) { out.error = String(e && e.stack ? e.stack : e); failures.push('exception'); console.log('CLIENT_SETTINGS_JSON ' + JSON.stringify(out)); console.error(out.error); }
finally { try { await ctx.close(); } catch (_) {} try { await browser.close(); } catch (_) {} }
if (failures.length) process.exit(1);
