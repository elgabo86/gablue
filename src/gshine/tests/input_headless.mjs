// Client Playwright de la preuve clavier/souris Gshine (TK-11).
// Entrée : TEST_BASE (URL serveur), sortie : une ligne INPUT_JSON {...}.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage', '--autoplay-policy=no-user-gesture-required'],
});
const page = await browser.newPage({ viewport: { width: 1000, height: 650 } });
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));
await page.addInitScript(() => {
  window.__inputSendLog = [];
  const OrigWS = window.WebSocket;
  window.WebSocket = class extends OrigWS {
    send(data) {
      try {
        const m = JSON.parse(data);
        if (m && (m.t === 'key' || m.t === 'mouse' || m.t === 'input_reset')) {
          window.__inputSendLog.push({
            at: Date.now(),
            t: m.t,
            code: m.code,
            down: m.down,
            kind: m.kind,
            button: m.button,
            wheel: m.kind === 'wheel' ? [m.dx, m.dy] : undefined,
            rel: m.rel,
            abs: m.abs,
          });
        }
      } catch (_) {}
      return super.send(data);
    }
  };
});

const out = { pageErrors };
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.click('#connectBtn');
  await page.waitForFunction(
    () => window.__gshineState && window.__gshineState().ws === 1 && window.__gshineState().frames > 5,
    null,
    { timeout: 30000 }
  );
  await sleep(700);
  const rect = await page.evaluate(() => {
    const video = document.getElementById('video');
    const r = video.getBoundingClientRect();
    const vw = video.videoWidth || r.width;
    const vh = video.videoHeight || r.height;
    const ar = vw / vh;
    let cw, ch;
    if (r.width / r.height > ar) {
      ch = r.height;
      cw = ch * ar;
    } else {
      cw = r.width;
      ch = cw / ar;
    }
    return {
      left: r.left + (r.width - cw) / 2,
      top: r.top + (r.height - ch) / 2,
      width: cw,
      height: ch,
      videoWidth: video.videoWidth,
      videoHeight: video.videoHeight,
      settings: window.__gshineSettings(),
    };
  });
  const fx = 0.25;
  const fy = 0.75;
  const clickX = rect.left + fx * rect.width;
  const clickY = rect.top + fy * rect.height;
  out.rect = rect;
  out.click = { x: clickX, y: clickY, fx, fy };

  // 1) Clic dans la vidéo : focus, mouvement absolu + clic injectés, pointer lock demandé.
  await page.mouse.click(clickX, clickY);
  await sleep(400);
  out.afterClick = await page.evaluate(() => window.__gshineInputState());

  // 2) Pointeur libre : déplacement de la souris vers un autre point de la
  //    vidéo (pas de pointer lock) → mouvement absolu normalisé.
  const fx2 = 0.7;
  const fy2 = 0.3;
  const moveX = rect.left + fx2 * rect.width;
  const moveY = rect.top + fy2 * rect.height;
  out.move2 = { x: moveX, y: moveY, fx: fx2, fy: fy2 };
  await page.mouse.move(moveX, moveY);
  await sleep(250);
  out.afterMove = await page.evaluate(() => window.__gshineInputState());

  // 3) Clavier : touche maintenue, auto-répétition ignorée, relâchement.
  await page.keyboard.down('w');
  await sleep(120);
  out.keyWHeld = await page.evaluate(() => window.__gshineInputState());
  await page.evaluate(() => {
    window.dispatchEvent(
      new KeyboardEvent('keydown', { code: 'KeyW', key: 'w', repeat: true, bubbles: true, cancelable: true })
    );
  });
  await sleep(120);
  await page.keyboard.up('w');
  await sleep(120);
  out.keyWReleased = await page.evaluate(() => window.__gshineInputState());

  // 4) Codes physiques (AZERTY : code KeyQ = position QWERTY Q).
  await page.keyboard.down('q');
  await sleep(100);
  await page.keyboard.up('q');
  await sleep(100);

  // 5) Perte de focus : la touche maintenue est relâchée.
  await page.keyboard.down('d');
  await sleep(120);
  await page.evaluate(() => window.dispatchEvent(new Event('blur')));
  await sleep(150);
  out.afterBlur = await page.evaluate(() => window.__gshineInputState());
  await page.keyboard.up('d');
  await sleep(60);

  // 6) Boutons droit et milieu, molette.
  await page.mouse.down({ button: 'right' });
  await sleep(80);
  await page.mouse.up({ button: 'right' });
  await sleep(80);
  await page.mouse.down({ button: 'middle' });
  await sleep(80);
  await page.mouse.up({ button: 'middle' });
  await sleep(80);
  await page.mouse.wheel(0, 120);
  await sleep(150);

  // 7) Clavier/souris toujours actif par défaut (plus de case à cocher) ;
  // le hook de test __gshineSetInput coupe/réactive encore pour vérifier le routage.
  out.inputToggleRemoved = await page.evaluate(() => !document.getElementById('inputToggle'));
  out.afterDefault = await page.evaluate(() => window.__gshineInputState());
  await page.evaluate(() => window.__gshineSetInput(false));
  await sleep(100);
  out.afterDisable = await page.evaluate(() => window.__gshineInputState());
  await page.mouse.click(clickX, clickY);
  await sleep(200);
  out.afterDisabledClick = await page.evaluate(() => window.__gshineInputState());
  await page.evaluate(() => window.__gshineSetInput(true));
  await sleep(100);
  out.afterEnable = await page.evaluate(() => window.__gshineInputState());

  // 8) Touche maintenue puis arrêt du jeu : relâchement et fermeture XTest.
  await page.mouse.click(clickX, clickY);
  await sleep(250);
  out.afterRefocus = await page.evaluate(() => window.__gshineInputState());
  await page.keyboard.down('e');
  await sleep(150);
  out.keyEHeld = await page.evaluate(() => window.__gshineInputState());
  await page.evaluate(() => window.__gshineStop());
  await sleep(1200);
  out.afterStop = await page.evaluate(() => window.__gshineInputState());
  const statusResp = await fetch(base + '/api/status');
  out.statusAfterStop = await statusResp.json();
  out.sends = await page.evaluate(() => window.__inputSendLog);
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  try {
    await browser.close();
  } catch (_) {}
}
console.log('INPUT_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
