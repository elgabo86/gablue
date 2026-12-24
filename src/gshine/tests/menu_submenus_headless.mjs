// Preuve headless TK-52 (sans jeu) : sous-menus repliables persistés,
// bouton désactiver/réactiver les notifications, suppression indicateur
// permanent manette / statut texte / Déconnexion, toast connexion/déconnexion
// manette.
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
await ctx.addInitScript(() => {
  window.__fakeGamepads = [];
  navigator.getGamepads = () => window.__fakeGamepads;
});
const page = await ctx.newPage();
const errs = []; page.on('pageerror', (e) => errs.push(e.message));
const snap = () => page.evaluate(() => {
  const vis = (id) => {
    const el = document.getElementById(id);
    if (!el) return null;
    const cs = getComputedStyle(el);
    return { hidden: !!el.hidden, display: cs.display, visible: cs.display !== 'none' && el.getBoundingClientRect().height > 0 };
  };
  const dock = document.getElementById('chatDock');
  const dr = dock ? dock.getBoundingClientRect() : null;
  return {
    menu: window.__gshineMenuState ? window.__gshineMenuState() : null,
    toasts: window.__gshineToastsState ? window.__gshineToastsState() : null,
    statusDisplay: getComputedStyle(document.getElementById('status')).display,
    hasPadIndicator: !!document.getElementById('padIndicator'),
    hasPadIndicatorToggle: !!document.getElementById('padIndicatorToggle'),
    hasLogout: !!document.getElementById('logoutBtn'),
    gamesOpen: !document.getElementById('gamesPanel').hidden,
    gamesExpanded: document.getElementById('toggleGamesBtn')?.getAttribute('aria-expanded'),
    gamesBtnHidden: !!document.getElementById('toggleGamesBtn')?.hidden,
    settingsExpanded: document.getElementById('settingsSubmenuBtn')?.getAttribute('aria-expanded'),
    settingsBtnHidden: !!document.getElementById('settingsSubmenuBtn')?.hidden,
    settingsBodyHidden: document.getElementById('settingsSubmenuBody')?.hidden,
    padsVisible: (() => {
      const el = document.getElementById('padsPanel');
      if (!el) return false;
      const r = el.getBoundingClientRect();
      return !document.getElementById('settingsSubmenuBody').hidden && r.width > 0 && r.height > 0;
    })(),
    padsInSettings: !!document.getElementById('padsPanel')?.closest('#settingsSubmenuBody'),
    rumbleInPads: !!document.getElementById('rumbleToggle')?.closest('#padsPanel'),
    rumbleLabel: document.getElementById('rumbleToggle')?.closest('label')?.textContent.replace(/\s+/g, ' ').trim() || null,
    hasPadsButton: !!document.getElementById('padsSubmenuBtn'),
    chatBtnVisible: !!document.getElementById('chatBtn') && getComputedStyle(document.getElementById('chatDock')).display !== 'none',
    chatDock: dr ? { y: Math.round(dr.y), h: Math.round(dr.height), bottom: Math.round(dr.bottom), vh: window.innerHeight } : null,
    closeButtons: {
      games: !!document.getElementById('gamesCloseBtn'),
      chat: !!document.getElementById('chatCloseBtn'),
      settings: !!document.getElementById('settingsCloseBtn'),
    },
    titles: (() => {
      const pick = (sel) => {
        const el = document.querySelector(sel);
        if (!el) return null;
        const c = getComputedStyle(el);
        return { text: el.textContent.trim(), font: c.fontSize, weight: c.fontWeight, spacing: c.letterSpacing, color: c.color };
      };
      return {
        games: pick('.gamesPanelHead span'),
        chat: pick('.chatHead span'),
        settings: pick('#settingsSubmenuBody > .submenuHead span'),
        pads: pick('#padsSectionTitle'),
        sections: Array.from(document.querySelectorAll('#settingsSubmenuBody .settingsSectionTitle'))
          .map((el) => ({ text: el.textContent.trim(), font: getComputedStyle(el).fontSize })),
      };
    })(),
    storage: {
      games: localStorage.getItem('gshine.panels.games'),
      settings: localStorage.getItem('gshine.submenu.settings'),
      notif: localStorage.getItem('gshine.notifications'),
    },
  };
});
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshineMenuState && window.__gshineNotify && window.__gshineToastsState && window.__gshinePadUiState,
    null,
    { timeout: 15000 }
  );
  await sleep(250);
  out.steps.initial = await snap();
  check(
    out.steps.initial.hasPadIndicator === false && out.steps.initial.hasPadIndicatorToggle === false,
    'indicateur manette permanent retiré du menu'
  );
  check(out.steps.initial.statusDisplay === 'none' && out.steps.initial.hasLogout === false, 'statut texte masqué et Déconnexion retiré');
  check(
    out.steps.initial.gamesOpen === true && out.steps.initial.gamesBtnHidden === true &&
      out.steps.initial.settingsExpanded === 'false' && out.steps.initial.settingsBodyHidden === true &&
      out.steps.initial.settingsBtnHidden === false && out.steps.initial.hasPadsButton === false &&
      out.steps.initial.padsInSettings === true && out.steps.initial.padsVisible === false,
    'initial : liste des jeux ouverte (bouton masqué), Réglages replié avec bouton visible, Manettes dans Réglages'
  );
  const titleKeys = ['games', 'chat', 'settings'];
  const styleKey = (t) => t ? JSON.stringify({ font: t.font, weight: t.weight, spacing: t.spacing, color: t.color }) : null;
  const titleStyles = titleKeys.map((k) => styleKey(out.steps.initial.titles[k]));
  check(
    titleStyles.every((x) => x && x === titleStyles[0]) &&
      out.steps.initial.titles.settings.text === 'Réglages & options' &&
      out.steps.initial.titles.pads.text === 'Manettes' &&
      parseFloat(out.steps.initial.titles.pads.font) < parseFloat(out.steps.initial.titles.settings.font) &&
      out.steps.initial.titles.sections.length === 4 &&
      out.steps.initial.closeButtons.games && out.steps.initial.closeButtons.chat &&
      out.steps.initial.closeButtons.settings,
    'titres principaux identiques, Manettes en sous-titre plus petit + sous-titres de sections : ' + JSON.stringify(out.steps.initial.titles)
  );
  check(
    out.steps.initial.titles.sections.map((s) => s.text).join(',') === 'Flux,Jeu,Options,Manettes',
    'sous-titres des sections Réglages : ' + JSON.stringify(out.steps.initial.titles.sections)
  );
  check(
    out.steps.initial.menu.notificationsEnabled === true && out.steps.initial.menu.notifyButton.pressed === 'true' &&
      out.steps.initial.menu.notifyButton.text === 'Désactiver les notifications',
    'bouton notifications initial textuel : ' + JSON.stringify(out.steps.initial.menu.notifyButton)
  );
  check(
    out.steps.initial.rumbleInPads === true && /Vibrations/.test(out.steps.initial.rumbleLabel || '') &&
      !/Vibration(?!s)/.test(out.steps.initial.rumbleLabel || ''),
    'option Vibrations dans la section Manettes : ' + JSON.stringify(out.steps.initial.rumbleLabel)
  );
  check(
    out.steps.initial.chatBtnVisible === false,
    'chat ouvert : son bouton est masqué'
  );

  // Ouvrir Réglages : la liste des jeux se referme (exclusivité), le bouton
  // Réglages disparaît, ses croix/Manettes sont visibles.
  await page.click('#settingsSubmenuBtn');
  await sleep(160);
  out.steps.settingsOpen = await snap();
  check(
    out.steps.settingsOpen.settingsExpanded === 'true' && out.steps.settingsOpen.settingsBodyHidden === false &&
      out.steps.settingsOpen.settingsBtnHidden === true &&
      out.steps.settingsOpen.gamesOpen === false && out.steps.settingsOpen.gamesBtnHidden === false &&
      out.steps.settingsOpen.padsVisible === true &&
      out.steps.settingsOpen.storage.settings === '1' && out.steps.settingsOpen.storage.games === '0',
    'ouvrir Réglages referme la liste des jeux ; boutons/Manettes cohérents : ' + JSON.stringify(out.steps.settingsOpen.storage)
  );

  // Fermer le chat : son bouton de réouverture apparaît en bas de la barre gauche.
  await page.click('#chatCloseBtn');
  await sleep(160);
  out.steps.chatClosed = await snap();
  const dock = out.steps.chatClosed.chatDock || {};
  check(
    out.steps.chatClosed.menu.chatOpen === false && out.steps.chatClosed.chatBtnVisible === true &&
      dock.h > 20 && Math.abs(dock.bottom - dock.vh) <= 2 && dock.y > dock.vh * 0.75,
    'chat fermé : bouton de réouverture affiché en bas (' + JSON.stringify(dock) + ')'
  );
  await page.click('#chatBtn');
  await sleep(150);
  out.steps.chatReopened = await snap();
  check(
    out.steps.chatReopened.menu.chatOpen === true && out.steps.chatReopened.chatBtnVisible === false,
    'chat rouvert : son bouton disparaît'
  );

  // Ouvrir la liste des jeux referme Réglages (exclusivité inverse).
  await page.click('#toggleGamesBtn');
  await sleep(150);
  out.steps.gamesOpen = await snap();
  check(
    out.steps.gamesOpen.gamesOpen === true && out.steps.gamesOpen.gamesBtnHidden === true &&
      out.steps.gamesOpen.settingsBodyHidden === true && out.steps.gamesOpen.settingsBtnHidden === false &&
      out.steps.gamesOpen.storage.games === '1' && out.steps.gamesOpen.storage.settings === '0',
    'ouvrir la liste des jeux referme Réglages : ' + JSON.stringify(out.steps.gamesOpen.storage)
  );
  await page.click('#gamesCloseBtn');
  await sleep(150);
  out.steps.gamesClosed = await snap();
  check(
    out.steps.gamesClosed.gamesOpen === false && out.steps.gamesClosed.gamesBtnHidden === false &&
      out.steps.gamesClosed.settingsBodyHidden === true && out.steps.gamesClosed.settingsBtnHidden === false &&
      out.steps.gamesClosed.storage.games === '0' && out.steps.gamesClosed.storage.settings === '0',
    'fermer les jeux : tout fermé, boutons réapparus'
  );

  // Persistance : Réglages seul ouvert au rechargement, bouton masqué.
  await page.click('#settingsSubmenuBtn');
  await sleep(120);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineMenuState && window.__gshineToastsState, null, { timeout: 15000 });
  await sleep(220);
  out.steps.reloadedSettings = await snap();
  check(
    out.steps.reloadedSettings.gamesOpen === false && out.steps.reloadedSettings.settingsBodyHidden === false &&
      out.steps.reloadedSettings.gamesBtnHidden === false && out.steps.reloadedSettings.settingsBtnHidden === true &&
      out.steps.reloadedSettings.padsVisible === true,
    'rechargement : Réglages seul ouvert, bouton Réglages masqué'
  );
  // Croix Réglages : referme, son bouton réapparaît, jeux fermés.
  await page.click('#settingsCloseBtn');
  await sleep(150);
  out.steps.settingsClosedByX = await snap();
  check(
    out.steps.settingsClosedByX.settingsExpanded === 'false' && out.steps.settingsClosedByX.settingsBodyHidden === true &&
      out.steps.settingsClosedByX.settingsBtnHidden === false && out.steps.settingsClosedByX.gamesOpen === false &&
      out.steps.settingsClosedByX.gamesBtnHidden === false &&
      out.steps.settingsClosedByX.storage.settings === '0',
    'croix Réglages : referme et son bouton réapparaît : ' + JSON.stringify(out.steps.settingsClosedByX.storage)
  );
  // Rouvrir Réglages pour la suite (bouton notifications visible).
  await page.click('#settingsSubmenuBtn');
  await sleep(120);

  // Notifications : désactiver coupe notifyToast, persiste, réactiver relance.
  await page.evaluate(() => window.__gshineClearToasts(true));
  await page.click('#notifyToggleBtn');
  await sleep(100);
  out.steps.notifOff = await snap();
  const suppressed = await page.evaluate(() => {
    const id = window.__gshineNotify('Ne doit pas apparaître', { title: 'Test off', kind: 'info', duration: 5000 });
    return { id, state: window.__gshineToastsState(), dom: document.querySelectorAll('#toasts .toast').length };
  });
  check(
    out.steps.notifOff.menu.notificationsEnabled === false &&
      out.steps.notifOff.menu.notifyButton.pressed === 'false' &&
      out.steps.notifOff.menu.notifyButton.text === 'Activer les notifications' &&
      out.steps.notifOff.storage.notif === '0',
    'clic bouton désactive les notifications (texte Activer, aria-pressed=false, localStorage)'
  );
  check(suppressed.id == null && suppressed.state.count === 0 && suppressed.dom === 0, 'notifyToast coupé quand notifications désactivées : ' + JSON.stringify(suppressed));
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineMenuState && window.__gshineToastsState, null, { timeout: 15000 });
  await sleep(200);
  out.steps.reloadedOff = await snap();
  check(
    out.steps.reloadedOff.menu.notificationsEnabled === false && out.steps.reloadedOff.menu.notifyButton.text === 'Activer les notifications',
    'notifications coupées conservées au rechargement'
  );

  // Connexion/déconnexion manette : pas de toast si notifications coupées.
  await page.evaluate(() => {
    window.__fakeGamepads = [{
      index: 0, id: '054c-09cc-Wireless Controller', connected: true, mapping: 'standard',
      axes: [0, 0, 0, 0],
      buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })),
    }];
    window.dispatchEvent(new Event('gamepadconnected'));
  });
  await sleep(250);
  out.steps.padConnectedOff = await page.evaluate(() => ({
    toasts: window.__gshineToastsState(),
    padUi: window.__gshinePadUiState(),
  }));
  check(out.steps.padConnectedOff.toasts.count === 0, 'connexion manette sans toast quand notifications coupées');

  // Réactiver les notifications puis déconnecter/reconnecter la manette.
  await page.click('#notifyToggleBtn');
  await sleep(150);
  await page.evaluate(() => window.__gshineClearToasts(true));
  await page.evaluate(() => {
    window.__fakeGamepads = [];
    window.dispatchEvent(new Event('gamepaddisconnected'));
  });
  await sleep(250);
  out.steps.padDisconnected = await page.evaluate(() => ({
    toasts: window.__gshineToastsState(),
    padUi: window.__gshinePadUiState(),
  }));
  check(
    out.steps.padDisconnected.toasts.items.some((t) => t.title === 'Manette déconnectée' && /Wireless|Manette/.test(t.text)),
    'déconnexion manette → toast temporaire : ' + JSON.stringify(out.steps.padDisconnected.toasts.items)
  );
  await page.evaluate(() => window.__gshineClearToasts(true));
  await page.evaluate(() => {
    window.__fakeGamepads = [{
      index: 0, id: '054c-09cc-Wireless Controller', connected: true, mapping: 'standard',
      axes: [0, 0, 0, 0],
      buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })),
    }];
    window.dispatchEvent(new Event('gamepadconnected'));
  });
  await sleep(250);
  out.steps.padConnected = await page.evaluate(() => ({
    toasts: window.__gshineToastsState(),
    padUi: window.__gshinePadUiState(),
  }));
  check(
    out.steps.padConnected.toasts.items.some((t) => t.title === 'Manette connectée' && t.kind === 'success' && /Wireless|Manette/.test(t.text)),
    'connexion manette → toast temporaire : ' + JSON.stringify(out.steps.padConnected.toasts.items)
  );
  check(errs.length === 0, 'aucune pageerror : ' + JSON.stringify(errs));
  console.log('MENU_SUBMENUS_JSON ' + JSON.stringify(out));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e); failures.push('exception');
  console.log('MENU_SUBMENUS_JSON ' + JSON.stringify(out));
  console.error(out.error);
} finally { try { await ctx.close(); } catch (_) {} try { await browser.close(); } catch (_) {} }
if (failures.length) process.exit(1);
