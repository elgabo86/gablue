// Client Playwright de la preuve TK-20 : noms nettoyés, nom de PC persistant,
// glisser-déposer souris (au-dessus/en dessous), secours clavier/boutons,
// persistance de l'ordre, et deux postes avec manettes distinctes (slots 1/2).
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.PADS_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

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
    await sleep(80);
  }
  return last;
}

let contextSeq = 0;
async function makeContext(browser, pads, pageErrors) {
  // Chaque contexte simule un PC distinct : écran différent pour que
  // l'empreinte clientDeviceKey() (et donc le profil serveur TK-88) ne
  // fusionne pas deux postes en un seul station_id.
  contextSeq += 1;
  const ctx = await browser.newContext({
    viewport: { width: 1280, height: 800 },
    screen: { width: 1280 + contextSeq * 40, height: 800 + contextSeq * 30 },
  });
  await ctx.addInitScript(
    ({ padSpecs }) => {
      window.__wsLog = [];
      window.__fakeGamepads = padSpecs.map((p) => ({
        index: p.index,
        id: p.id,
        connected: true,
        mapping: 'standard',
        axes: [0, 0, 0, 0],
        buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })),
        vibrationActuator: {
          playEffect: () => Promise.resolve('complete'),
          reset: () => Promise.resolve('complete'),
        },
      }));
      navigator.getGamepads = () => window.__fakeGamepads;
      const OrigWS = window.WebSocket;
      window.WebSocket = class extends OrigWS {
        send(data) {
          try {
            const m = JSON.parse(data);
            window.__wsLog.push(m);
            if (window.__wsLog.length > 400) window.__wsLog.splice(0, 200);
          } catch (_) {}
          return super.send(data);
        }
      };
    },
    { padSpecs: pads }
  );
  const page = await ctx.newPage();
  page.on('pageerror', (e) => pageErrors.push(e.message));
  return { ctx, page };
}

async function padState(page) {
  return page.evaluate(() => window.__gshinePadUiState());
}

async function physicalRows(page) {
  return page.evaluate(() =>
    window.__gshinePadUiState().rows.filter((r) => r.name !== 'Manette tactile')
  );
}

async function dragPad(page, sourceIndex, targetIndex, where, opts = {}) {
  const src = await page.locator(`.pad-handle[data-index="${sourceIndex}"]`).boundingBox();
  const dst = await page.locator(`.pad-row[data-index="${targetIndex}"]`).boundingBox();
  if (!src || !dst) throw new Error(`boîtes introuvables ${sourceIndex} -> ${targetIndex}`);
  const sx = src.x + src.width / 2;
  const sy = src.y + src.height / 2;
  const tx = dst.x + dst.width / 2;
  const ty = where === 'after' ? dst.y + dst.height * 0.82 : dst.y + dst.height * 0.18;
  const hit = await page.evaluate(
    ({ x, y }) => {
      const e = document.elementFromPoint(x, y);
      return e
        ? {
            tag: e.tagName,
            cls: String(e.className || ''),
            index: e.dataset ? e.dataset.index || null : null,
            row: e.closest && e.closest('.pad-row') ? e.closest('.pad-row').dataset.index || null : null,
          }
        : null;
    },
    { x: sx, y: sy }
  );
  await page.mouse.move(sx, sy);
  await page.mouse.down();
  await page.mouse.move(sx + 3, sy + 3, { steps: 2 });
  await page.mouse.move(tx, ty, { steps: 10 });
  const during = await page.evaluate(
    (targetIndex) => {
      const li = document.querySelector(`.pad-row[data-index="${targetIndex}"]`);
      const cs = li ? getComputedStyle(li, '::after') : null;
      const csb = li ? getComputedStyle(li, '::before') : null;
      return {
        drag: window.__gshinePadDragState(),
        targetClassAfter: !!(li && li.classList.contains('pad-drop-after')),
        targetClassBefore: !!(li && li.classList.contains('pad-drop-before')),
        sourceDragging: !!document.querySelector('.pad-row.pad-dragging'),
        afterHeight: cs ? cs.height : null,
        beforeHeight: csb ? csb.height : null,
      };
    },
    targetIndex
  );
  during.hit = hit;
  during.src = { x: sx, y: sy };
  during.dst = { x: tx, y: ty };
  if (opts.screenshot) {
    await page.screenshot({ path: path.join(shotDir, opts.screenshot) });
  }
  await page.mouse.up();
  await sleep(250);
  return during;
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const pageErrors = [];
const out = { pageErrors, shots: {}, steps: {} };
let ctxA = null;
let ctxB = null;
let ctxC = null;
try {
  const st0 = await status();
  out.stationServer = st0.station;

  // ---------- Phase 1 : un poste, 3 manettes ----------
  const padsA = [
    {
      index: 0,
      id: '054c-09cc-Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: 09cc)',
    },
    {
      index: 1,
      id: '045e-028e-Xbox 360 Controller (STANDARD GAMEPAD Vendor: 045e Product: 028e)',
    },
    {
      index: 2,
      id: '1234-5678-Fancy Pad (STANDARD GAMEPAD Vendor: 1234 Product: 5678)',
    },
  ];
  const A = await makeContext(browser, padsA, pageErrors);
  ctxA = A.ctx;
  const page = A.page;
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshinePadUiState && window.__gshineState && window.__gshineGames,
    null,
    { timeout: 15000 }
  );
  await page.waitForFunction(
    () => window.__gshinePadUiState().pcName === window.__gshinePadUiState().defaultPcName,
    null,
    { timeout: 8000 }
  );
  await sleep(150);
  await page.click('#settingsSubmenuBtn');
  await sleep(100);

  out.steps.names = await page.evaluate(() => ({
    cleaned: [
      '054c-09cc-Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: 09cc)',
      '045e-028e-Xbox 360 Controller (Gshine)',
      'Xbox 360 Controller (Gshine)',
      '(STANDARD GAMEPAD Vendor: 054c Product: 09cc)',
    ].map((x) => window.__gshineCleanPadName(x)),
  }));

  const defaultState = await padState(page);
  out.steps.initialPc = {
    pcName: defaultState.pcName,
    defaultPcName: defaultState.defaultPcName,
    inputValue: await page.inputValue('#pcNameInput'),
    chatUser: await page.evaluate(() => window.__gshineChatState().you),
    clientStationId: defaultState.clientStationId,
    serverStation: defaultState.serverStation,
    localStorageName: await page.evaluate(() => localStorage.getItem('gshine.pcName')),
    localStorageStation: await page.evaluate(() => localStorage.getItem('gshine.stationId')),
  };

  await page.click('#connectBtn');
  await page.waitForFunction(
    () =>
      window.__gshineState().ws === 1 &&
      window.__gshinePadUiState().roster.length === 3 &&
      window.__gshinePadUiState().order.length === 3,
    null,
    { timeout: 12000 }
  );
  await sleep(150);
  out.steps.beforeDrag = {
    ui: await padState(page),
    rowsText: await page.locator('#padsList').textContent(),
    rows: await physicalRows(page),
    handles: await page.locator('.pad-handle').count(),
    buttons: await page.locator('#padsList .pad-btn').count(),
    status: await waitStatus((s) => (s.pad_roster || []).length === 3),
    stationBefore: defaultState.clientStationId,
  };

  // Nom de PC éditable, immédiat et persisté + propagé au serveur.
  await page.evaluate(() => { if (document.getElementById('chatPanel').hidden) document.getElementById('chatBtn').click(); });
  await sleep(80);
  await page.fill('#pcNameInput', 'Salon');
  await page.waitForFunction(
    () => {
      const rows = window.__gshinePadUiState().rows;
      return (
        window.__gshinePadUiState().pcName === 'Salon' &&
        rows.length === 3 &&
        rows.every((r) => r.pc === 'Pseudo : Salon')
      );
    },
    null,
    { timeout: 5000 }
  );
  out.steps.pcEdited = {
    ui: await padState(page),
    chatUser: await page.evaluate(() => window.__gshineChatState().you),
    localStorageName: await page.evaluate(() => localStorage.getItem('gshine.pcName')),
    panelPc: await page.locator('#padsPanel').getAttribute('data-pc-name'),
    status: await waitStatus((s) =>
      (s.pad_roster || []).every((e) => e.pc_name === 'Salon')
    ),
  };

  // Le pseudo est édité dans le chat (sous-menu exclusif) : rouvrir Manettes
  // pour retrouver la liste et ses poignées de glisser-déposer.
  await page.evaluate(() => {
    const b = document.getElementById('settingsSubmenuBtn');
    if (b && b.getAttribute('aria-expanded') !== 'true') b.click();
  });
  // Laisser l'animation submenuDropIn (220 ms) finir : pendant le clip-path
  // le hit-test de la liste peut renvoyer le panneau parent.
  await sleep(320);

  // Attendre la connexion WS : le bandeau de statut peut changer de
  // hauteur (retour à la ligne) et décaler la liste pendant le glisser.
  await page.waitForFunction(() => window.__gshineState().ws === 1, null, {
    timeout: 8000,
  }).catch(() => {});
  await sleep(100);

  // Glisser-déposer : manette 0 déposée APRÈS la manette 2 -> [1, 2, 0].
  const resetsBeforeAfter = await page.evaluate(
    () => window.__wsLog.filter((m) => m.t === 'pad_reset').length
  );
  out.steps.dragAfter = await dragPad(page, 0, 2, 'after', {
    screenshot: 'tk20-drag.png',
  });
  out.shots.drag = path.join(shotDir, 'tk20-drag.png');
  await page.waitForFunction(
    () => {
      const s = window.__gshinePadUiState();
      return s.order.join(',') === '1,2,0' && s.rows.length === 3;
    },
    null,
    { timeout: 8000 }
  );
  await sleep(150);
  out.steps.afterDragAfter = {
    ui: await padState(page),
    resets: await page.evaluate(
      () => window.__wsLog.filter((m) => m.t === 'pad_reset').length
    ),
    resetsBefore: resetsBeforeAfter,
    lastReset: await page.evaluate(
      () => window.__wsLog.filter((m) => m.t === 'pad_reset').slice(-1)[0]
    ),
    status: await waitStatus(
      (s) =>
        (s.pad_roster || []).length === 3 &&
        (s.pad_roster || []).every((e) => e.slot >= 1 && e.slot <= 3)
    ),
    toasts: await page.evaluate(
      () =>
        window.__gshineToastsState
          ? window.__gshineToastsState().items.filter((t) => t.title === 'Manettes réordonnées')
          : []
    ),
  };
  out.steps.storageAfterDrag = await page.evaluate(() => ({
    order: localStorage.getItem('gshine.padOrder'),
  }));

  // Glisser-déposer : manette 2 (Fancy, J2) déposée AVANT la manette 1 -> [2, 1, 0].
  const resetsBeforeBefore = await page.evaluate(
    () => window.__wsLog.filter((m) => m.t === 'pad_reset').length
  );
  out.steps.dragBefore = await dragPad(page, 2, 1, 'before');
  await page.waitForFunction(
    () => window.__gshinePadUiState().order.join(',') === '2,1,0',
    null,
    { timeout: 8000 }
  );
  await sleep(150);
  out.steps.afterDragBefore = {
    ui: await padState(page),
    resets: await page.evaluate(
      () => window.__wsLog.filter((m) => m.t === 'pad_reset').length
    ),
    resetsBefore: resetsBeforeBefore,
  };

  // Secours clavier : flèches sur la poignée (focus conservé).
  await page.locator('.pad-handle[data-index="0"]').focus();
  await page.keyboard.press('ArrowUp');
  await sleep(150);
  const afterKeyUp = await padState(page);
  await page.keyboard.press('ArrowDown');
  await sleep(150);
  const afterKeyDown = await padState(page);
  out.steps.keyboard = {
    afterUpOrder: afterKeyUp.order,
    afterDownOrder: afterKeyDown.order,
    afterUpActive: await page.evaluate(() => ({
      cls: document.activeElement ? document.activeElement.className : '',
      index: document.activeElement ? document.activeElement.dataset.index : null,
    })),
  };

  // Secours boutons ↑/↓ : la première ligne (index 2) descend -> [1, 2, 0].
  const resetsBeforeBtn = await page.evaluate(
    () => window.__wsLog.filter((m) => m.t === 'pad_reset').length
  );
  await page.click('.pad-row[data-index="2"] .pad-down');
  await page.waitForFunction(
    () => window.__gshinePadUiState().order.join(',') === '1,2,0',
    null,
    { timeout: 5000 }
  );
  await sleep(150);
  out.steps.buttons = {
    order: (await padState(page)).order,
    resets: await page.evaluate(
      () => window.__wsLog.filter((m) => m.t === 'pad_reset').length
    ),
    resetsBefore: resetsBeforeBtn,
  };

  // Persistance au rechargement : nom PC, ordre, station stable.
  const beforeReload = await padState(page);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () =>
      window.__gshinePadUiState &&
      window.__gshinePadUiState().order.join(',') === '1,2,0' &&
      window.__gshinePadUiState().rows.length === 3,
    null,
    { timeout: 12000 }
  );
  await sleep(150);
  const afterReloadLocal = await padState(page);
  await page.click('#connectBtn');
  await page.waitForFunction(
    () =>
      window.__gshineState().ws === 1 &&
      window.__gshinePadUiState().roster.length === 3,
    null,
    { timeout: 12000 }
  );
  await sleep(150);
  out.steps.reloaded = {
    order: afterReloadLocal.order,
    pcName: afterReloadLocal.pcName,
    inputValue: await page.inputValue('#pcNameInput'),
    rows: await physicalRows(page),
    stationBefore: beforeReload.clientStationId,
    stationAfter: afterReloadLocal.clientStationId,
    localStorage: await page.evaluate(() => ({
      pc: localStorage.getItem('gshine.pcName'),
      order: localStorage.getItem('gshine.padOrder'),
      station: localStorage.getItem('gshine.stationId'),
    })),
    status: await waitStatus(
      (s) =>
        (s.pad_roster || []).length === 3 &&
        (s.pad_roster || []).map((e) => e.name).join('|') ===
          'Xbox 360 Controller|Fancy Pad|Wireless Controller' &&
        (s.pad_roster || []).every((e) => e.pc_name === 'Salon')
    ),
  };

  // PC : sans manette physique, la tactile reste masquée par défaut ;
  // affichée manuellement, sa ligne porte aussi le pseudo du PC.
  await page.evaluate(() => {
    window.__fakeGamepads = [];
  });
  await page.waitForFunction(
    () => window.__gshinePadUiState().rows.length === 0,
    null,
    { timeout: 8000 }
  );
  await page.evaluate(() => window.__gshineTouchPadSet(true));
  await page.waitForFunction(
    () => {
      const rows = window.__gshinePadUiState().rows;
      return rows.length === 1 && rows[0].name === 'Manette tactile';
    },
    null,
    { timeout: 8000 }
  );
  out.steps.touchRow = await padState(page);

  await ctxA.close();
  ctxA = null;
  await waitStatus((s) => (s.pad_roster || []).length === 0);

  // ---------- Phase 2 : deux postes (gen1 / gigafed), une manette chacun ----------
  const B = await makeContext(
    browser,
    [{ index: 0, id: '054c-09cc-Wireless Controller' }],
    pageErrors
  );
  ctxB = B.ctx;
  const pageB = B.page;
  await pageB.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await pageB.waitForFunction(
    () => window.__gshinePadUiState && window.__gshineState,
    null,
    { timeout: 15000 }
  );
  await pageB.click('#settingsSubmenuBtn');
  await pageB.evaluate(() => { if (document.getElementById('chatPanel').hidden) document.getElementById('chatBtn').click(); });
  await sleep(80);
  await pageB.fill('#pcNameInput', 'Gen1');
  await pageB.click('#connectBtn');
  await pageB.waitForFunction(
    () => window.__gshineState().ws === 1 && window.__gshinePadUiState().order.length === 1,
    null,
    { timeout: 12000 }
  );
  await waitStatus((s) => (s.pad_roster || []).length === 1 && (s.pad_roster || [])[0].slot === 1);

  const C = await makeContext(
    browser,
    [{ index: 0, id: '054c-09cc-Wireless Controller' }],
    pageErrors
  );
  ctxC = C.ctx;
  const pageC = C.page;
  await pageC.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await pageC.waitForFunction(
    () => window.__gshinePadUiState && window.__gshineState,
    null,
    { timeout: 15000 }
  );
  await pageC.click('#settingsSubmenuBtn');
  await pageC.evaluate(() => { if (document.getElementById('chatPanel').hidden) document.getElementById('chatBtn').click(); });
  await sleep(80);
  await pageC.fill('#pcNameInput', 'Gigafed');
  await pageC.click('#connectBtn');
  await pageC.waitForFunction(
    () => window.__gshineState().ws === 1,
    null,
    { timeout: 12000 }
  );
  await pageB.waitForFunction(
    () =>
      window.__gshinePadUiState().roster.length === 2 &&
      window.__gshinePadUiState().rows.filter((r) => r.name !== 'Manette tactile').length === 2,
    null,
    { timeout: 12000 }
  );
  await pageC.waitForFunction(
    () =>
      window.__gshinePadUiState().roster.length === 2 &&
      window.__gshinePadUiState().rows.filter((r) => r.name !== 'Manette tactile').length === 2,
    null,
    { timeout: 12000 }
  );
  await sleep(200);
  const statusBoth = await waitStatus(
    (s) => (s.pad_roster || []).length === 2 && Object.keys(s.pads || {}).length >= 2
  );
  const stateB = await padState(pageB);
  const stateC = await padState(pageC);
  out.steps.twoPcs = {
    status: statusBoth,
    b: {
      station: stateB.clientStationId,
      rows: await physicalRows(pageB),
      order: stateB.order,
      indicator: await pageB.locator('#padStatus').textContent(),
    },
    c: {
      station: stateC.clientStationId,
      rows: await physicalRows(pageC),
      order: stateC.order,
      indicator: await pageC.locator('#padStatus').textContent(),
    },
  };

  // Isolation : presser A sur B ne doit jamais envoyer de pad pour C ni l'inverse.
  await pageB.evaluate(() => {
    window.__wsLog = [];
    window.__fakeGamepads[0].buttons[0].pressed = true;
  });
  await pageC.evaluate(() => {
    window.__wsLog = [];
  });
  await sleep(300);
  const logB1 = await pageB.evaluate(() => window.__wsLog.slice());
  const logC1 = await pageC.evaluate(() => window.__wsLog.slice());
  await pageB.evaluate(() => {
    window.__fakeGamepads[0].buttons[0].pressed = false;
  });
  await sleep(200);
  await pageB.evaluate(() => {
    window.__wsLog = [];
  });
  await pageC.evaluate(() => {
    window.__wsLog = [];
    window.__fakeGamepads[0].buttons[1].pressed = true;
  });
  await sleep(300);
  const logB2 = await pageB.evaluate(() => window.__wsLog.slice());
  const logC2 = await pageC.evaluate(() => window.__wsLog.slice());
  await pageC.evaluate(() => {
    window.__fakeGamepads[0].buttons[1].pressed = false;
  });
  await sleep(200);
  out.steps.isolation = {
    logB1,
    logC1,
    logB2,
    logC2,
    status: await status(),
  };

  // Renommer le PC de B met à jour le roster de C et le serveur.
  await pageB.evaluate(() => { if (document.getElementById('chatPanel').hidden) document.getElementById('chatBtn').click(); });
  await sleep(80);
  await pageB.fill('#pcNameInput', 'Salon Gen1');
  await pageC.waitForFunction(
    () => window.__gshinePadUiState().rows.some((r) => r.pc === 'Pseudo : Salon Gen1'),
    null,
    { timeout: 8000 }
  );
  out.steps.renameB = {
    rowsC: await physicalRows(pageC),
    status: await waitStatus((s) =>
      (s.pad_roster || []).some(
        (e) => e.station_id === stateB.clientStationId && e.pc_name === 'Salon Gen1'
      )
    ),
  };

  // Déconnexion de C : son slot disparaît du roster, B reste jouable.
  await ctxC.close();
  ctxC = null;
  await pageB.waitForFunction(
    () => window.__gshinePadUiState().roster.length === 1,
    null,
    { timeout: 8000 }
  );
  await pageB.evaluate(() => {
    window.__wsLog = [];
    window.__fakeGamepads[0].buttons[2].pressed = true;
  });
  await sleep(250);
  out.steps.afterDisconnect = {
    rowsB: await physicalRows(pageB),
    status: await waitStatus((s) => (s.pad_roster || []).length === 1),
    logB: await pageB.evaluate(() => window.__wsLog.slice()),
  };
  await ctxB.close();
  ctxB = null;
  await waitStatus((s) => (s.pad_roster || []).length === 0);

  out.steps.finalStatus = await status();
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  for (const c of [ctxA, ctxB, ctxC]) {
    try {
      if (c) await c.close();
    } catch (_) {}
  }
  try { await browser.close(); } catch (_) {}
}
console.log('PADS_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
