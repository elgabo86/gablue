// Preuve headless du masquage auto du curseur sur la zone de jeu (sans jeu).
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');
const base = process.env.TEST_BASE;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(cond, msg) {
  console.log((cond ? 'OK   ' : 'FAIL ') + msg);
  if (!cond) failures.push(msg);
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const page = await browser.newPage({ viewport: { width: 1000, height: 650 } });
const pageErrors = [];
page.on('pageerror', (e) => pageErrors.push(e.message));
const out = { failures, pageErrors, steps: {} };
try {
  await page.goto(base + '/?transport=ws', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshineCursorState && window.__gshineSetVideoUi,
    null,
    { timeout: 15000 }
  );
  await page.evaluate(() => window.__gshineSetVideoUi('playing', '', ''));
  const wrap = await page.evaluate(() => {
    const r = document.querySelector('.videoWrap').getBoundingClientRect();
    return { x: r.x, y: r.y, w: r.width, h: r.height };
  });
  const cx = wrap.x + wrap.w / 2;
  const cy = wrap.y + wrap.h / 2;
  await page.mouse.move(cx, cy);
  await sleep(150);
  out.steps.active = await page.evaluate(() => ({
    cursor: window.__gshineCursorState(),
    input: window.__gshineInputState(),
    overlayHidden: document.getElementById('videoOverlay').hidden,
  }));
  await sleep(2200);
  out.steps.idle = await page.evaluate(() => window.__gshineCursorState());
  await page.mouse.move(cx + 25, cy + 10);
  await sleep(150);
  out.steps.moved = await page.evaluate(() => window.__gshineCursorState());
  await page.mouse.move(20, 20);
  await sleep(150);
  await sleep(2200);
  out.steps.uiIdle = await page.evaluate(() => window.__gshineCursorState());
  await page.mouse.move(cx, cy);
  await sleep(150);
  await sleep(2200);
  out.steps.beforeStop = await page.evaluate(() => window.__gshineCursorState());
  await page.evaluate(() => window.__gshineSetVideoUi('waiting', 'Flux interrompu', ''));
  await sleep(100);
  out.steps.stopped = await page.evaluate(() => window.__gshineCursorState());

  const a = out.steps.active;
  const i = out.steps.idle;
  const m = out.steps.moved;
  const u = out.steps.uiIdle;
  check(
    a.overlayHidden === true &&
      a.cursor.hidden === false &&
      a.cursor.classActive === false &&
      a.cursor.overGameArea === true &&
      a.input.cursorHidden === false,
    'curseur visible au mouvement sur la vidéo : ' + JSON.stringify(a)
  );
  check(
    i.hidden === true &&
      i.classActive === true &&
      i.cursor === 'none' &&
      i.videoCursor === 'none' &&
      i.hideDelayMs === 2000,
    'curseur masqué après 2 s sans mouvement sur la vidéo : ' + JSON.stringify(i)
  );
  check(
    m.hidden === false && m.classActive === false && m.cursor !== 'none',
    'curseur réaffiché immédiatement au mouvement : ' + JSON.stringify(m)
  );
  check(
    u.hidden === false && u.classActive === false && u.overGameArea === false,
    'curseur jamais masqué sur l’interface hors zone vidéo : ' + JSON.stringify(u)
  );
  check(
    out.steps.beforeStop.hidden === true && out.steps.stopped.hidden === false,
    'curseur réaffiché dès que le flux quitte l’état lecture : ' +
      JSON.stringify([out.steps.beforeStop, out.steps.stopped])
  );
  check(pageErrors.length === 0, 'aucune pageerror : ' + JSON.stringify(pageErrors));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
  failures.push('exception: ' + e);
} finally {
  try {
    await browser.close();
  } catch (_) {}
}
console.log('CURSOR_JSON ' + JSON.stringify(out));
if (out.error) console.error(out.error);
if (failures.length) process.exit(1);
