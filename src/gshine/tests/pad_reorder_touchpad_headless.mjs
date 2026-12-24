// Preuve headless : réordonnancement global des manettes avec manette tactile
// et manette distante (flèches + glisser-déposer), y compris déplacement de la
// tactile vers Joueur 1 puis vers Joueur 3, côté serveur et sur les deux pages.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');
const base = process.env.TEST_BASE;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(c, m) {
  console.log((c ? 'OK   ' : 'FAIL ') + m);
  if (!c) failures.push(m);
}

async function status() {
  const r = await fetch(base + '/api/status');
  return r.json();
}
async function waitStatus(pred, timeout = 8000) {
  const deadline = Date.now() + timeout;
  let last = null;
  while (Date.now() < deadline) {
    last = await status();
    if (pred(last)) return last;
    await sleep(70);
  }
  return last;
}

async function makeContext(browser, padId, stationId, pcName, pageErrors) {
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await ctx.addInitScript(
    ({ id, stationId, pcName }) => {
      try {
        localStorage.setItem('gshine.stationId', stationId);
        localStorage.setItem('gshine.pcName', pcName);
      } catch (_) {}
      window.__wsLog = [];
      window.__fakeGamepads = [
        {
          index: 0,
          id,
          connected: true,
          mapping: 'standard',
          axes: [0, 0, 0, 0],
          buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })),
          vibrationActuator: {
            playEffect: () => Promise.resolve('complete'),
            reset: () => Promise.resolve('complete'),
          },
        },
      ];
      navigator.getGamepads = () => window.__fakeGamepads;
      const OrigWS = window.WebSocket;
      window.WebSocket = class extends OrigWS {
        send(data) {
          try {
            const m = JSON.parse(data);
            window.__wsLog.push(m);
            if (window.__wsLog.length > 300) window.__wsLog.splice(0, 150);
          } catch (_) {}
          return super.send(data);
        }
      };
    },
    { id: padId, stationId, pcName }
  );
  const page = await ctx.newPage();
  page.on('pageerror', (e) => pageErrors.push(e.message));
  return { ctx, page };
}

async function openStation(browser, padId, stationId, pcName, pageErrors) {
  const made = await makeContext(browser, padId, stationId, pcName, pageErrors);
  const { page } = made;
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshinePadUiState && window.__gshineState && window.__gshineTouchPadState,
    null,
    { timeout: 15000 }
  );
  await page.click('#settingsSubmenuBtn');
  await sleep(80);
  await page.click('#connectBtn');
  await page.waitForFunction(
    () => window.__gshineState().ws === 1 && window.__gshinePadUiState().order.length === 1,
    null,
    { timeout: 12000 }
  );
  await page.waitForFunction(
    () => window.__gshinePadUiState().roster.length >= 1,
    null,
    { timeout: 12000 }
  );
  await sleep(150);
  return made;
}

function rowsInfo(page) {
  return page.evaluate(() => {
    const s = window.__gshinePadUiState();
    return {
      station: s.clientStationId,
      rows: s.rows.map((r) => ({
        station: r.station,
        key: r.padKey,
        slot: r.slot,
        name: r.name,
        local: r.local,
      })),
      order: s.order,
      roster: s.roster.map((e) => ({ slot: e.slot, station: e.station_id, key: e.key })),
      handles: document.querySelectorAll('#padsList .pad-handle').length,
      buttons: document.querySelectorAll('#padsList .pad-btn').length,
      touch: window.__gshineTouchPadState(),
      stored: localStorage.getItem('gshine.padOrder'),
    };
  });
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const pageErrors = [];
const out = { failures, pageErrors, steps: {} };
const contexts = [];
try {
  const A = await openStation(
    browser,
    '054c-09cc-Wireless Controller',
    'cli-gab-test',
    'Gab',
    pageErrors
  );
  contexts.push(A.ctx);
  const pageA = A.page;
  // Activer la manette tactile locale (choix manuel) : elle entre dans le roster.
  await pageA.click('#touchPadBtn');
  await pageA.waitForFunction(
    () => window.__gshinePadUiState().roster.length === 2 && window.__gshinePadUiState().roster.some((e) => e.key === 'touchpad'),
    null,
    { timeout: 9000 }
  );
  await sleep(200);
  out.steps.afterTouch = {
    a: await rowsInfo(pageA),
    status: await waitStatus((s) => (s.pad_roster || []).length === 2),
  };
  const keysA = await pageA.evaluate(() => {
    const s = window.__gshinePadUiState();
    return {
      station: s.clientStationId,
      phys: (s.keys[0] || {}).key || '',
    };
  });
  check(
    out.steps.afterTouch.a.rows.map((r) => r.key).join(',') === `${keysA.phys},touchpad`,
    'initial tactile en Joueur 2 : ' + JSON.stringify(out.steps.afterTouch.a.rows)
  );

  // Flèche ↓ sur la manette physique locale : elle passe Joueur 2 (échange avec la tactile).
  await pageA.click('.pad-row[data-local="1"][data-index="0"] .pad-down');
  await pageA.waitForFunction(
    () => {
      const rows = window.__gshinePadUiState().rows;
      return (
        rows.length === 2 &&
        rows[0].padKey === 'touchpad' &&
        rows[0].slot === 'Joueur 1' &&
        rows[1].slot === 'Joueur 2'
      );
    },
    null,
    { timeout: 8000 }
  );
  await sleep(180);
  out.steps.afterLocalArrow = await rowsInfo(pageA);
  check(
    out.steps.afterLocalArrow.rows.map((r) => `${r.slot}:${r.key}`).join('|') ===
      `Joueur 1:touchpad|Joueur 2:${keysA.phys}`,
    'flèche locale : tactile J1, manette physique J2 : ' +
      JSON.stringify(out.steps.afterLocalArrow.rows)
  );
  await pageA.click('.pad-row[data-local="1"][data-index="0"] .pad-up');
  await pageA.waitForFunction(
    () => {
      const rows = window.__gshinePadUiState().rows;
      return rows.length === 2 && rows[0].slot === 'Joueur 1' && rows[1].padKey === 'touchpad';
    },
    null,
    { timeout: 8000 }
  );
  await sleep(150);

  // Glisser la manette physique sur la tactile, puis la remettre en Joueur 1.
  const physSrc = await pageA.locator('.pad-handle[data-index="0"]').boundingBox();
  const touchDst = await pageA.locator('.pad-row[data-pad-key="touchpad"]').boundingBox();
  await pageA.mouse.move(physSrc.x + physSrc.width / 2, physSrc.y + physSrc.height / 2);
  await pageA.mouse.down();
  await pageA.mouse.move(physSrc.x + 3, physSrc.y + 3, { steps: 2 });
  await pageA.mouse.move(touchDst.x + touchDst.width / 2, touchDst.y + touchDst.height / 2, { steps: 10 });
  const ghostDuring = await pageA.evaluate(() => {
    const g = document.getElementById('padDragGhost');
    return g && !g.hidden ? g.textContent : '';
  });
  await pageA.mouse.up();
  await pageA.waitForFunction(
    () => {
      const rows = window.__gshinePadUiState().rows;
      return rows.length === 2 && rows[0].padKey === 'touchpad' && rows[1].padKey !== 'touchpad';
    },
    null,
    { timeout: 8000 }
  );
  await sleep(150);
  out.steps.afterLocalDrag = { info: await rowsInfo(pageA), ghostDuring };
  check(
    out.steps.afterLocalDrag.info.rows.map((r) => `${r.slot}:${r.key}`).join('|') ===
      `Joueur 1:touchpad|Joueur 2:${keysA.phys}`,
    'glisser physique sur tactile : ' + JSON.stringify(out.steps.afterLocalDrag.info.rows)
  );
  check(
    (ghostDuring || '').includes('Wireless Controller') &&
      (ghostDuring || '').includes('→ Joueur'),
    'fantôme de glissement affiché : ' + JSON.stringify(ghostDuring)
  );
  await pageA.click('.pad-row[data-local="1"][data-index="0"] .pad-up');
  await pageA.waitForFunction(
    () => {
      const rows = window.__gshinePadUiState().rows;
      return rows.length === 2 && rows[0].slot === 'Joueur 1' && rows[1].padKey === 'touchpad';
    },
    null,
    { timeout: 8000 }
  );
  await sleep(150);

  const B = await openStation(
    browser,
    '054c-0ce6-DualSense Wireless Controller',
    'cli-pote-test',
    'Pote',
    pageErrors
  );
  contexts.push(B.ctx);
  const pageB = B.page;
  await pageA.waitForFunction(
    () => window.__gshinePadUiState().roster.length === 3,
    null,
    { timeout: 9000 }
  );
  await pageB.waitForFunction(
    () => window.__gshinePadUiState().roster.length === 3,
    null,
    { timeout: 9000 }
  );
  await sleep(200);
  const st3 = await waitStatus((s) => (s.pad_roster || []).length === 3);
  out.steps.initial3 = { a: await rowsInfo(pageA), b: await rowsInfo(pageB), status: st3 };
  const roster3 = st3.pad_roster || [];
  const keyB = (roster3.find((e) => e.station_id !== keysA.station) || {}).key || '';
  const stationB = (roster3.find((e) => e.station_id !== keysA.station) || {}).station_id || '';
  check(
    out.steps.initial3.a.handles === 3 && out.steps.initial3.a.buttons === 6,
    'poignées et flèches sur les 3 lignes (tactile + distante incluses) : ' +
      JSON.stringify({ handles: out.steps.initial3.a.handles, buttons: out.steps.initial3.a.buttons })
  );
  check(
    out.steps.initial3.a.rows.map((r) => `${r.slot}:${r.key}`).join('|') ===
      `Joueur 1:${keysA.phys}|Joueur 2:touchpad|Joueur 3:${keyB}`,
    'ordre initial tactile J2 / distante J3 : ' + JSON.stringify(out.steps.initial3.a.rows)
  );

  // Flèche ↑ sur la manette tactile : passe Joueur 1.
  await pageA.click('.pad-row[data-pad-key="touchpad"] .pad-up');
  const stTouchFirst = await waitStatus(
    (s) =>
      (s.pad_roster || []).length === 3 &&
      (s.pad_roster || []).some((e) => e.key === 'touchpad' && e.slot === 1)
  );
  await pageA.waitForFunction(
    () => {
      const s = window.__gshinePadUiState();
      return s.roster.length === 3 && s.roster.some((e) => e.key === 'touchpad' && e.slot === 1);
    },
    null,
    { timeout: 8000 }
  );
  await pageB.waitForFunction(
    () => {
      const s = window.__gshinePadUiState();
      return s.roster.length === 3 && s.roster.some((e) => e.key === 'touchpad' && e.slot === 1);
    },
    null,
    { timeout: 8000 }
  );
  await sleep(200);
  out.steps.afterTouchUp = {
    a: await rowsInfo(pageA),
    b: await rowsInfo(pageB),
    status: stTouchFirst,
  };
  check(
    out.steps.afterTouchUp.a.rows.map((r) => `${r.slot}:${r.key}`).join('|') ===
      `Joueur 1:touchpad|Joueur 2:${keysA.phys}|Joueur 3:${keyB}`,
    'tactile déplacée en Joueur 1 : ' + JSON.stringify(out.steps.afterTouchUp.a.rows)
  );
  check(
    out.steps.afterTouchUp.a.touch.slot === 1,
    'état tactile slot 1 : ' + out.steps.afterTouchUp.a.touch.slot
  );
  check(
    (out.steps.afterTouchUp.a.stored || '').startsWith('["touchpad"'),
    'ordre tactile persisté : ' + out.steps.afterTouchUp.a.stored
  );
  check(
    out.steps.afterTouchUp.b.rows[0].key === 'touchpad' && out.steps.afterTouchUp.b.rows[0].slot === 'Joueur 1',
    'page distante voit tactile Joueur 1 : ' + JSON.stringify(out.steps.afterTouchUp.b.rows)
  );

  // Flèche ↑ sur la manette distante depuis la page de Gab : elle passe J2 (échange avec A).
  await pageA.click(`.pad-row[data-station="${stationB}"][data-pad-key="${keyB}"] .pad-up`);
  const stRemoteUp = await waitStatus(
    (s) => {
      const r = s.pad_roster || [];
      return (
        r.length === 3 &&
        r.some((e) => e.station_id === stationB && e.key === keyB && e.slot === 2)
      );
    }
  );
  await pageA.waitForFunction(
    ({ stationB, keyB }) => {
      const s = window.__gshinePadUiState();
      return s.roster.some((e) => e.station_id === stationB && e.key === keyB && e.slot === 2);
    },
    { stationB, keyB },
    { timeout: 8000 }
  );
  await sleep(180);
  out.steps.afterRemoteUp = { a: await rowsInfo(pageA), status: stRemoteUp };
  check(
    out.steps.afterRemoteUp.a.rows.map((r) => `${r.slot}:${r.key}`).join('|') ===
      `Joueur 1:touchpad|Joueur 2:${keyB}|Joueur 3:${keysA.phys}`,
    'manette distante déplaçable en Joueur 2 : ' + JSON.stringify(out.steps.afterRemoteUp.a.rows)
  );

  // Glisser-déposer la manette tactile après la manette locale (Joueur 3).
  const src = await pageA.locator('.pad-handle[data-pad-key="touchpad"]').boundingBox();
  const dst = await pageA.locator(`.pad-row[data-station="${keysA.station}"][data-pad-key="${keysA.phys}"]`).boundingBox();
  await pageA.mouse.move(src.x + src.width / 2, src.y + src.height / 2);
  await pageA.mouse.down();
  await pageA.mouse.move(src.x + 3, src.y + 3, { steps: 2 });
  await pageA.mouse.move(dst.x + dst.width / 2, dst.y + dst.height * 0.8, { steps: 10 });
  out.steps.dragState = await pageA.evaluate(() => window.__gshinePadDragState());
  await pageA.mouse.up();
  const stDrag = await waitStatus(
    (s) => {
      const r = s.pad_roster || [];
      return (
        r.length === 3 &&
        r.some((e) => e.key === 'touchpad' && e.slot === 3) &&
        r.some((e) => e.station_id === stationB && e.key === keyB && e.slot === 1)
      );
    }
  );
  await sleep(220);
  out.steps.afterDrag = { a: await rowsInfo(pageA), status: stDrag };
  check(
    out.steps.afterDrag.a.rows.map((r) => `${r.slot}:${r.key}`).join('|') ===
      `Joueur 1:${keyB}|Joueur 2:${keysA.phys}|Joueur 3:touchpad`,
    'glisser-déposer tactile en Joueur 3 : ' + JSON.stringify(out.steps.afterDrag.a.rows)
  );
  check(
    out.steps.afterDrag.a.touch.slot === 3,
    'état tactile slot 3 après drag : ' + out.steps.afterDrag.a.touch.slot
  );
  const wsReorders = await pageA.evaluate(() =>
    window.__wsLog.filter((m) => m.t === 'pad_reorder').map((m) => m.order.map((e) => e.key))
  );
  out.steps.wsReorders = wsReorders;
  check(
    wsReorders.length >= 3,
    'messages pad_reorder envoyés : ' + JSON.stringify(wsReorders)
  );
  check(pageErrors.length === 0, 'aucune pageerror : ' + JSON.stringify(pageErrors));
  console.log('PAD_REORDER_TOUCH_JSON ' + JSON.stringify(out));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
  failures.push('exception');
  console.log('PAD_REORDER_TOUCH_JSON ' + JSON.stringify(out));
  console.error(out.error);
} finally {
  for (const c of contexts) {
    try { await c.close(); } catch (_) {}
  }
  try { await browser.close(); } catch (_) {}
}
if (failures.length) process.exit(1);
