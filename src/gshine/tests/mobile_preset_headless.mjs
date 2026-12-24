// Preuve headless TK-35/TK-39 : profil mobile prudent sans plafond de flux
// (stream_size Auto ; l'ancien plafond 720p forcé causait des artefacts Android) ;
// le desktop garde les défauts serveur.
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
const out = { failures, pageErrors: [] };
try {
  const mobileCtx = await browser.newContext({
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
    userAgent:
      'Mozilla/5.0 (Linux; Android 14; SM-A536B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/117.0.0.0 Mobile Safari/537.36',
  });
  const mobile = await mobileCtx.newPage();
  mobile.on('pageerror', (e) => out.pageErrors.push('mobile: ' + e.message));
  await mobile.goto(base + '/?transport=ws', { waitUntil: 'domcontentloaded' });
  await mobile.waitForFunction(
    () => window.__gshineClientProfile && window.__gshineSettings && window.__gshineGames,
    null,
    { timeout: 15000 }
  );
  await mobile.waitForFunction(
    () => window.__gshineClientProfile().mobilePresetApplied === true,
    null,
    { timeout: 5000 }
  ).catch(() => {});
  out.mobile = await mobile.evaluate(() => ({
    profile: window.__gshineClientProfile(),
    settings: window.__gshineSettings(),
    stream: window.__gshineStreamSettings(),
    selects: {
      fps: document.getElementById('fpsSelect').value,
      size: document.getElementById('sizeSelect').value,
      quality: document.getElementById('qualitySelect').value,
      streamSize: document.getElementById('streamSizeSelect').value,
    },
  }));

  const deskCtx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const desk = await deskCtx.newPage();
  desk.on('pageerror', (e) => out.pageErrors.push('desktop: ' + e.message));
  await desk.goto(base + '/?transport=ws', { waitUntil: 'domcontentloaded' });
  await desk.waitForFunction(
    () => window.__gshineClientProfile && window.__gshineSettings && window.__gshineGames,
    null,
    { timeout: 15000 }
  );
  await new Promise((r) => setTimeout(r, 300));
  out.desktop = await desk.evaluate(() => ({
    profile: window.__gshineClientProfile(),
    settings: window.__gshineSettings(),
    stream: window.__gshineStreamSettings(),
    selects: {
      fps: document.getElementById('fpsSelect').value,
      size: document.getElementById('sizeSelect').value,
      quality: document.getElementById('qualitySelect').value,
      streamSize: document.getElementById('streamSizeSelect').value,
    },
  }));

  const m = out.mobile;
  check(m.profile.mobile === true, 'mobile détecté (UA Android)');
  check(m.profile.mobilePresetApplied === true, 'profil mobile prudent appliqué');
  check(
    m.settings.fps === 60 &&
      m.settings.size === '1920x1080' &&
      m.settings.max_size === '1920x1080' &&
      m.settings.quality === 'auto' &&
      m.selects.fps === '60' &&
      m.selects.size === '1920x1080' &&
      m.selects.quality === 'auto',
    'mobile ne touche plus aux réglages partagés (jeu 1080p60 Auto) : ' + JSON.stringify(m.settings)
  );
  check(
    m.profile.streamSize === 'auto' &&
      m.stream.size === 'auto' &&
      m.stream.selectValue === 'auto' &&
      m.selects.streamSize === 'auto',
    'mobile garde son flux Auto (plus de plafond 720p forcé) : ' + JSON.stringify(m.stream)
  );
  check(
    m.stream.fps === 'auto' && m.stream.fpsSelectValue === 'auto',
    'mobile garde les FPS flux Auto : ' + JSON.stringify(m.stream)
  );
  const d = out.desktop;
  check(d.profile.mobile === false, 'desktop non mobile');
  check(d.profile.mobilePresetApplied === false, 'desktop ne prend pas le profil mobile');
  check(
    d.settings.fps === 60 && d.settings.size === '1920x1080' && d.settings.quality === 'auto',
    'desktop garde les défauts serveur 1080p60 Auto : ' + JSON.stringify(d.settings)
  );
  check(
    d.profile.streamSize === 'auto' && d.stream.size === 'auto' && d.selects.streamSize === 'auto',
    'desktop garde le flux Auto : ' + JSON.stringify(d.stream)
  );
  check(out.pageErrors.length === 0, 'aucune pageerror');
  await mobileCtx.close();
  await deskCtx.close();
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
  failures.push('exception: ' + e);
} finally {
  try { await browser.close(); } catch (_) {}
}
console.log('MOBILE_PRESET_JSON ' + JSON.stringify(out));
if (out.error) console.error(out.error);
if (failures.length) process.exit(1);
