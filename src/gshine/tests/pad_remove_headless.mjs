// Preuve headless TK-33 : retrait/réattribution d'une manette depuis l'UI.
// Deux postes simulés (Gen1 Joueur 1, Gigafed Joueur 2) : retrait distant du
// Joueur 1, réattribution, retrait local, puis nouveau poste Pote -> Joueur 1.
// Vérifie aussi le retrait/réattribution de la manette tactile.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');

const base = process.env.TEST_BASE;
const shotDir = process.env.PAD_REMOVE_SCREENSHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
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
  // Postes distincts : écran différent -> empreinte clientDeviceKey différente
  // (sinon le profil serveur TK-88 restaure le même station_id).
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
            if (window.__wsLog.length > 300) window.__wsLog.splice(0, 150);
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

async function openStation(browser, pads, pcName, pageErrors) {
  const made = await makeContext(browser, pads, pageErrors);
  const { ctx, page } = made;
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshinePadUiState && window.__gshineState,
    null,
    { timeout: 15000 }
  );
  await page.click('#settingsSubmenuBtn');
  await page.evaluate(() => { if (document.getElementById('chatPanel').hidden) document.getElementById('chatBtn').click(); });
  await sleep(80);
  await page.fill('#pcNameInput', pcName);
  await page.click('#connectBtn');
  await page.waitForFunction(
    () => window.__gshineState().ws === 1 && window.__gshinePadUiState().order.length === 1,
    null,
    { timeout: 12000 }
  );
  await page.waitForFunction(
    () => window.__gshinePadUiState().roster.some((e) => e.name === 'Wireless Controller'),
    null,
    { timeout: 12000 }
  );
  // Le pseudo est édité dans le chat (sous-menu exclusif) : rouvrir Manettes
  // pour rendre la liste et ses boutons Retirer cliquables.
  await page.evaluate(() => {
    const b = document.getElementById('settingsSubmenuBtn');
    if (b && b.getAttribute('aria-expanded') !== 'true') b.click();
  });
  await sleep(320);
  return made;
}

async function padState(page) {
  return page.evaluate(() => window.__gshinePadUiState());
}

const browser = await chromium.launch({
  headless: true,
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const pageErrors = [];
const out = { pageErrors, shots: {}, steps: {} };
const contexts = [];
try {
  // Poste B (Gen1) -> Joueur 1 ; poste C (Gigafed) -> Joueur 2.
  const B = await openStation(
    browser,
    [{ index: 0, id: '054c-09cc-Wireless Controller' }],
    'Gen1',
    pageErrors
  );
  contexts.push(B.ctx);
  const pageB = B.page;
  const C = await openStation(
    browser,
    [{ index: 0, id: '054c-09cc-Wireless Controller' }],
    'Gigafed',
    pageErrors
  );
  contexts.push(C.ctx);
  const pageC = C.page;

  await pageB.waitForFunction(
    () => window.__gshinePadUiState().roster.length === 2,
    null,
    { timeout: 12000 }
  );
  await pageC.waitForFunction(
    () => window.__gshinePadUiState().roster.length === 2,
    null,
    { timeout: 12000 }
  );
  await sleep(250);
  const st2 = await waitStatus(
    (s) => (s.pad_roster || []).length === 2 && (s.pad_roster || []).every((e) => e.key !== 'touchpad')
  );
  const stateB0 = await padState(pageB);
  const stateC0 = await padState(pageC);
  out.steps.initial = {
    status: st2,
    b: {
      station: stateB0.clientStationId,
      rows: stateB0.rows,
      removeButtons: stateB0.removeButtons,
      order: stateB0.order,
      indicator: await pageB.locator('#padStatus').textContent(),
    },
    c: {
      station: stateC0.clientStationId,
      rows: stateC0.rows,
      removeButtons: stateC0.removeButtons,
    },
  };

  // Retrait distant du Joueur 1 depuis la page de Gigafed.
  const removeJ1 = pageC.locator('#padsList .pad-remove-btn[data-slot="1"]');
  out.steps.removeJ1Button = {
    count: await removeJ1.count(),
    label: await removeJ1.first().getAttribute('aria-label'),
  };
  out.steps.wsBeforeRemove = await pageC.evaluate(() => window.__wsLog.slice());
  await removeJ1.first().click();
  await pageC.waitForFunction(
    () => window.__gshinePadUiState().roster.length === 1,
    null,
    { timeout: 8000 }
  );
  await pageB.waitForFunction(
    () => window.__gshinePadUiState().removedKeys.length === 1 && window.__gshinePadUiState().readdButtons.length === 1,
    null,
    { timeout: 8000 }
  );
  await sleep(150);
  const stAfterRemove = await waitStatus(
    (s) =>
      (s.pad_roster || []).length === 1 &&
      (s.pad_roster || [])[0].slot === 2 &&
      Object.keys(s.pads || {}).join(',') === '2'
  );
  const stateB1 = await padState(pageB);
  const stateC1 = await padState(pageC);
  await pageB.evaluate(() => {
    window.__wsLog = [];
  });
  await pageB.evaluate(() => {
    window.__fakeGamepads[0].buttons[0].pressed = true;
  });
  await sleep(350);
  const logBAfterRemove = await pageB.evaluate(() => window.__wsLog.slice());
  await pageB.evaluate(() => {
    window.__fakeGamepads[0].buttons[0].pressed = false;
  });
  await sleep(150);
  out.steps.afterRemoteRemove = {
    status: stAfterRemove,
    c: {
      roster: stateC1.roster,
      rows: stateC1.rows,
      wsLog: await pageC.evaluate(() => window.__wsLog.slice()),
    },
    b: {
      station: stateB1.clientStationId,
      removedKeys: stateB1.removedKeys,
      removedPads: stateB1.removedPads,
      order: stateB1.order,
      rows: stateB1.rows,
      readdButtons: stateB1.readdButtons,
      logAfterPress: logBAfterRemove,
      indicator: await pageB.locator('#padStatus').textContent(),
    },
    statusAfterPress: await status(),
  };
  out.shots.removed = path.join(shotDir, 'tk33-removed.png');
  await pageB.screenshot({ path: out.shots.removed });

  // Réattribution depuis le poste B : le plus petit slot libre (1) est repris.
  await pageB.locator('#padsList .pad-readd-btn').first().click();
  await pageB.waitForFunction(
    () => {
      const s = window.__gshinePadUiState();
      return (
        s.roster.length === 2 &&
        s.rows.some((r) => r.station === s.clientStationId && r.slot === 'Joueur 1') &&
        s.readdButtons.length === 0
      );
    },
    null,
    { timeout: 8000 }
  );
  await sleep(150);
  const stReadded = await waitStatus(
    (s) =>
      (s.pad_roster || []).length === 2 &&
      (s.pad_roster || []).some((e) => e.station_id === stateB1.clientStationId && e.slot === 1) &&
      Object.keys(s.pads || {}).sort().join(',') === '1,2'
  );
  const stateB2 = await padState(pageB);
  out.steps.readded = {
    status: stReadded,
    b: {
      order: stateB2.order,
      removedKeys: stateB2.removedKeys,
      rows: stateB2.rows,
      readdButtons: stateB2.readdButtons,
      indicator: await pageB.locator('#padStatus').textContent(),
    },
    wsLog: await pageB.evaluate(() =>
      window.__wsLog.filter((m) => m.t === 'pads' || m.t === 'pad_remove').slice(-6)
    ),
  };

  // Retrait local du Joueur 1 de B (bouton sur sa propre ligne).
  await pageB.locator('#padsList .pad-remove-btn[data-slot="1"]').first().click();
  await pageB.waitForFunction(
    () => window.__gshinePadUiState().readdButtons.length === 1,
    null,
    { timeout: 8000 }
  );
  await sleep(150);
  const stAfterLocalRemove = await waitStatus(
    (s) =>
      (s.pad_roster || []).length === 1 &&
      (s.pad_roster || [])[0].station_id === stateC0.clientStationId &&
      Object.keys(s.pads || {}).join(',') === '2'
  );
  const stateB3 = await padState(pageB);
  out.steps.localRemove = {
    status: stAfterLocalRemove,
    removedKeys: stateB3.removedKeys,
    readdButtons: stateB3.readdButtons,
    rows: stateB3.rows,
    wsLast: await pageB.evaluate(() =>
      window.__wsLog.filter((m) => m.t === 'pad_remove' || m.t === 'pads').slice(-4)
    ),
  };

  // Nouveau poste Pote : récupère le Joueur 1 libéré, Gigafed reste Joueur 2.
  const D = await openStation(
    browser,
    [{ index: 0, id: '054c-09cc-Wireless Controller' }],
    'Pote',
    pageErrors
  );
  contexts.push(D.ctx);
  const pageD = D.page;
  await pageD.waitForFunction(
    () => window.__gshinePadUiState().roster.length === 2,
    null,
    { timeout: 12000 }
  );
  await pageC.waitForFunction(
    () =>
      window.__gshinePadUiState().roster.length === 2 &&
      window.__gshinePadUiState().roster.some(
        (e) => e.pc_name === 'Pote' && e.slot === 1
      ),
    null,
    { timeout: 12000 }
  );
  await sleep(200);
  const stPote = await waitStatus(
    (s) =>
      (s.pad_roster || []).length === 2 &&
      (s.pad_roster || []).some((e) => e.pc_name === 'Pote' && e.slot === 1) &&
      (s.pad_roster || []).some((e) => e.pc_name === 'Gigafed' && e.slot === 2) &&
      Object.keys(s.pads || {}).sort().join(',') === '1,2'
  );
  const stateD = await padState(pageD);
  const stateC2 = await padState(pageC);
  out.steps.newStation = {
    status: stPote,
    d: {
      station: stateD.clientStationId,
      roster: stateD.roster,
      rows: stateD.rows,
      indicator: await pageD.locator('#padStatus').textContent(),
    },
    c: {
      rows: stateC2.rows,
      removeButtons: stateC2.removeButtons,
    },
    b: {
      rows: stateB3.rows,
      readdButtons: stateB3.readdButtons,
    },
  };
  out.shots.newStation = path.join(shotDir, 'tk33-new-station.png');
  await pageC.screenshot({ path: out.shots.newStation });

  // Manette tactile de Pote : activation -> slot 3, retrait -> libère 3,
  // réattribution -> reprend 3 ; le flux tactile envoie bien un pad au serveur.
  await pageD.evaluate(() => window.__gshineTouchPadSet(true));
  await pageD.waitForFunction(
    () =>
      window.__gshinePadUiState().roster.some(
        (e) => e.key === 'touchpad' && e.slot === 3 && e.station_id === window.__gshinePadUiState().clientStationId
      ),
    null,
    { timeout: 8000 }
  );
  await pageD.evaluate(() => {
    const el = document.querySelector('#touchPad [data-tp-btn="0"]');
    const r = el.getBoundingClientRect();
    const opts = {
      bubbles: true,
      cancelable: true,
      pointerId: 41,
      pointerType: 'touch',
      clientX: r.left + r.width / 2,
      clientY: r.top + r.height / 2,
    };
    el.dispatchEvent(new PointerEvent('pointerdown', opts));
    el.dispatchEvent(new PointerEvent('pointerup', opts));
  });
  const stTouchOn = await waitStatus(
    (s) =>
      (s.pad_roster || []).some((e) => e.key === 'touchpad' && e.slot === 3) &&
      Object.keys(s.pads || {}).sort().join(',') === '1,2,3'
  );
  await pageD.locator('#padsList .pad-remove-btn[data-pad-key="touchpad"]').first().click();
  await pageD.waitForFunction(
    () => {
      const t = window.__gshineTouchPadState();
      const s = window.__gshinePadUiState();
      return t.visible === false && t.removed === true && s.readdButtons.some((b) => b.key === 'touchpad');
    },
    null,
    { timeout: 8000 }
  );
  await sleep(150);
  const stTouchOff = await waitStatus(
    (s) =>
      !(s.pad_roster || []).some((e) => e.key === 'touchpad') &&
      Object.keys(s.pads || {}).sort().join(',') === '1,2'
  );
  const stateDoff = await padState(pageD);
  const touchOffState = await pageD.evaluate(() => window.__gshineTouchPadState());
  await pageD.locator('#padsList .pad-readd-btn[data-pad-key="touchpad"]').first().click();
  await pageD.waitForFunction(
    () => {
      const t = window.__gshineTouchPadState();
      const s = window.__gshinePadUiState();
      return (
        t.visible === true &&
        t.removed === false &&
        s.roster.some(
          (e) => e.key === 'touchpad' && e.slot === 3 && e.station_id === s.clientStationId
        ) &&
        !s.readdButtons.some((b) => b.key === 'touchpad')
      );
    },
    null,
    { timeout: 8000 }
  );
  await sleep(150);
  const stTouchReadd = await waitStatus(
    (s) => (s.pad_roster || []).some((e) => e.key === 'touchpad' && e.slot === 3)
  );
  const stateDreadd = await padState(pageD);
  const touchReaddState = await pageD.evaluate(() => window.__gshineTouchPadState());
  out.steps.touchpad = {
    statusOn: stTouchOn,
    statusOff: stTouchOff,
    statusReadd: stTouchReadd,
    off: {
      touch: touchOffState,
      removedKeys: stateDoff.removedKeys,
      readdButtons: stateDoff.readdButtons,
      rows: stateDoff.rows,
    },
    readd: {
      touch: touchReaddState,
      readdButtons: stateDreadd.readdButtons,
      rows: stateDreadd.rows,
    },
    wsLog: await pageD.evaluate(() =>
      window.__wsLog.filter((m) => m.t === 'pad_remove' || m.t === 'pads').slice(-8)
    ),
  };

  out.steps.finalStatus = await status();
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
} finally {
  for (const c of contexts) {
    try {
      if (c) await c.close();
    } catch (_) {}
  }
  try { await browser.close(); } catch (_) {}
}
console.log('PAD_REMOVE_JSON ' + JSON.stringify(out));
if (out.error) process.exit(1);
