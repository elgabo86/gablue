// Preuve headless TK-48 (sans jeu) : palette sobre par slot manette
// (pastilles/couleurs distinctes), couleurs de qualité et d'état réseau.
import { createRequire } from 'node:module';
import path from 'node:path';
const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');
const base = process.env.TEST_BASE;
const shotDir = process.env.VISUAL_THEME_SHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(c, m) { console.log((c ? 'OK   ' : 'FAIL ') + m); if (!c) failures.push(m); }
const browser = await chromium.launch({ headless: true, args: ['--no-sandbox', '--disable-dev-shm-usage'] });
const out = { failures, steps: {}, shots: {} };
const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
await ctx.addInitScript(() => {
  window.__fakeGamepads = [];
  navigator.getGamepads = () => window.__fakeGamepads;
});
const page = await ctx.newPage();
const errs = []; page.on('pageerror', (e) => errs.push(e.message));
const makePad = (index, id) => ({
  index, id, connected: true, mapping: 'standard', axes: [0, 0, 0, 0],
  buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })),
});
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshinePadUiState && window.__gshineAdaptiveState && window.__gshineAdaptiveFeed && window.__gshineAdaptiveReset,
    null,
    { timeout: 15000 }
  );
  await sleep(250);

  out.steps.palette = await page.evaluate(() => {
    const cs = getComputedStyle(document.documentElement);
    const vars = ['--slot-1', '--slot-2', '--slot-3', '--slot-4', '--quality-low', '--quality-medium', '--quality-high'];
    const map = {};
    for (const v of vars) map[v] = cs.getPropertyValue(v).trim();
    return {
      vars: map,
      touchSlotColor: document.getElementById('touchPad').dataset.slotColor,
      touchHidden: document.getElementById('touchPad').hidden,
      statusSlots: document.getElementById('padStatus').dataset.slots,
    };
  });
  const sv = out.steps.palette.vars;
  check(
    new Set([sv['--slot-1'], sv['--slot-2'], sv['--slot-3'], sv['--slot-4']]).size === 4,
    '4 couleurs de slot distinctes (bleu/turquoise/violet/ambre) : ' + JSON.stringify(sv)
  );
  check(
    new Set([sv['--quality-low'], sv['--quality-medium'], sv['--quality-high']]).size === 3,
    'couleurs de qualité distinctes (Basse/Moyenne/Haute)'
  );
  check(out.steps.palette.touchSlotColor === '1' && out.steps.palette.statusSlots === '0', 'manette tactile initiale colorée slot 1, statut sans manette data-slots=0');

  // 4 manettes simulées → pastilles colorées distinctes par slot.
  await page.click('#settingsSubmenuBtn');
  await page.evaluate((pads) => {
    window.__fakeGamepads = pads;
    window.dispatchEvent(new Event('gamepadconnected'));
  }, [makePad(0, '054c-09cc-Manette Un'), makePad(1, '054c-09cc-Manette Deux'), makePad(2, '054c-09cc-Manette Trois'), makePad(3, '054c-09cc-Manette Quatre')]);
  await page.waitForFunction(() => document.querySelectorAll('#padsList .pad-row').length === 4, null, { timeout: 8000 });
  await sleep(150);
  out.steps.pads = await page.evaluate(() => {
    const rows = Array.from(document.querySelectorAll('#padsList .pad-row')).map((li) => {
      const slot = li.querySelector('.pad-slot');
      const cs = getComputedStyle(li);
      const dot = slot ? getComputedStyle(slot, '::before') : null;
      return {
        color: li.dataset.slotColor,
        slotText: slot ? slot.textContent : null,
        varColor: cs.getPropertyValue('--slot-color').trim(),
        dotBg: dot ? dot.backgroundColor : null,
        pillBg: slot ? getComputedStyle(slot).backgroundColor : null,
      };
    });
    return {
      rows,
      statusSlots: document.getElementById('padStatus').dataset.slots,
      touchHidden: document.getElementById('touchPad').hidden,
    };
  });
  check(out.steps.pads.rows.map((r) => r.color).join(',') === '1,2,3,4', 'rangées manettes : data-slot-color 1..4');
  check(
    new Set(out.steps.pads.rows.map((r) => r.varColor)).size === 4 &&
      new Set(out.steps.pads.rows.map((r) => r.dotBg)).size === 4,
    'pastilles par slot : couleur distincte par joueur : ' + JSON.stringify(out.steps.pads.rows.map((r) => [r.varColor, r.dotBg]))
  );
  check(out.steps.pads.rows.every((r) => r.slotText && r.slotText.startsWith('Joueur ')), 'texte Joueur N conservé dans .pad-slot');
  // TK-65 : nom/pseudo complets sans troncature, ligne d'état masquée.
  await page.evaluate(() => window.__gshineSetPcName('UnPseudoAssezLongPourLaListe'));
  await sleep(150);
  out.steps.padReadability = await page.evaluate(() => {
    const rows = Array.from(document.querySelectorAll('#padsList .pad-row'));
    const status = document.getElementById('padStatus');
    return {
      rows: rows.map((li) => {
        const n = li.querySelector('.pad-name');
        const p = li.querySelector('.pad-pc');
        const r = li.getBoundingClientRect();
        const nr = n.getBoundingClientRect();
        const pr = p.getBoundingClientRect();
        const ncs = getComputedStyle(n);
        const pcs = getComputedStyle(p);
        return {
          name: n.textContent,
          pc: p.textContent,
          nameClipped: n.scrollWidth > n.clientWidth + 1 || n.scrollHeight > n.clientHeight + 1,
          pcClipped: p.scrollWidth > p.clientWidth + 1 || p.scrollHeight > p.clientHeight + 1,
          nameWhite: ncs.whiteSpace,
          pcWhite: pcs.whiteSpace,
          nameInRow: nr.left >= r.left - 1 && nr.right <= r.right + 1 && nr.top >= r.top - 1,
          pcInRow: pr.left >= r.left - 1 && pr.right <= r.right + 1 && pr.bottom <= r.bottom + 1,
          rowHeight: Math.round(r.height),
        };
      }),
      statusDisplay: status ? getComputedStyle(status).display : null,
      statusText: status ? status.textContent : null,
    };
  });
  check(
    out.steps.padReadability.rows.length === 4 &&
      out.steps.padReadability.rows.every((r) => !r.nameClipped && !r.pcClipped && r.nameInRow && r.pcInRow && r.nameWhite === 'normal' && r.pcWhite === 'normal') &&
      out.steps.padReadability.rows.every((r) => r.pc.includes('UnPseudoAssezLongPourLaListe')),
    'TK-65 : nom manette et pseudo complets sur plusieurs lignes sans troncature : ' + JSON.stringify(out.steps.padReadability.rows)
  );
  check(
    out.steps.padReadability.statusDisplay === 'none' && /manette/.test(out.steps.padReadability.statusText || ''),
    'TK-65 : ligne d’état manette masquée (DOM conservé pour hooks) : ' + JSON.stringify([out.steps.padReadability.statusDisplay, out.steps.padReadability.statusText])
  );
  check(out.steps.pads.touchHidden === true && out.steps.pads.statusSlots === '1', 'statut manettes data-slots=1 (tactile auto masquée)');
  out.shots.desktopPads = path.join(shotDir, 'tk48-pads-desktop.png');
  await page.screenshot({ path: out.shots.desktopPads });

  // Qualité fixe : couleur par cran + data-quality (Réglages déjà ouvert).
  const qualityModes = {};
  for (const q of ['low', 'medium', 'high', 'auto']) {
    await page.selectOption('#qualitySelect', q);
    await sleep(80);
    qualityModes[q] = await page.evaluate(() => {
      const sel = document.getElementById('qualitySelect');
      const cs = getComputedStyle(sel);
      return {
        quality: sel.dataset.quality,
        effective: sel.dataset.effective || null,
        border: cs.borderColor,
        bg: cs.backgroundColor,
        color: cs.color,
      };
    });
  }
  out.steps.qualityModes = qualityModes;
  check(
    ['low', 'medium', 'high', 'auto'].every((q) => qualityModes[q].quality === q),
    'sélecteur qualité data-quality suit le cran choisi'
  );
  check(
    new Set([qualityModes.low, qualityModes.medium, qualityModes.high].map((m) => m.border + '|' + m.bg + '|' + m.color)).size === 3,
    'couleurs du sélecteur qualité distinctes par cran : ' + JSON.stringify(qualityModes)
  );

  // Auto : niveau effectif + état réseau lisible par couleur.
  out.steps.autoOk = await page.evaluate(() => {
    window.__gshineAdaptiveReset();
    window.__gshineAdaptiveFeed({}, 1000);
    const st = window.__gshineAdaptiveState();
    const el = document.getElementById('qualityEffective');
    const sel = document.getElementById('qualitySelect');
    return {
      state: st,
      meterHidden: el.hidden,
      meterLevel: el.dataset.level,
      meterHealth: el.dataset.health,
      meterBorder: getComputedStyle(el).borderColor,
      selectEffective: sel.dataset.effective,
      selectHealth: sel.dataset.health,
      barColors: Array.from(el.querySelectorAll('.qBar.on')).map((b) => getComputedStyle(b).backgroundColor),
    };
  });
  check(
    out.steps.autoOk.meterHidden === false && out.steps.autoOk.meterLevel === 'medium' &&
      out.steps.autoOk.state.uiLevel === 'medium' && out.steps.autoOk.state.uiBarsOn === 2 &&
      out.steps.autoOk.state.uiHealth === 'ok' && out.steps.autoOk.selectEffective === 'medium' &&
      out.steps.autoOk.state.selectQuality === 'auto',
    'Auto actif : niveau Moyenne (2 barres) + état ok exposé : ' + JSON.stringify(out.steps.autoOk.state)
  );
  await page.evaluate(() => window.__gshineAdaptiveFeed({ rttMs: 420, lossRate: 0.02 }, 2000));
  await sleep(300);
  out.steps.autoCongested = await page.evaluate(() => {
    const el = document.getElementById('qualityEffective');
    const sel = document.getElementById('qualitySelect');
    return {
      state: window.__gshineAdaptiveState(),
      meterHealth: el.dataset.health,
      reasons: el.dataset.reasons,
      meterBorder: getComputedStyle(el).borderColor,
      barColor: getComputedStyle(el.querySelector('.qBar.on')).backgroundColor,
      selectHealth: sel.dataset.health,
    };
  });
  check(
    out.steps.autoCongested.meterHealth === 'congested' &&
      out.steps.autoCongested.reasons.includes('rtt') &&
      out.steps.autoCongested.state.uiHealth === 'congested' &&
      out.steps.autoCongested.meterBorder !== out.steps.autoOk.meterBorder &&
      out.steps.autoCongested.barColor !== out.steps.autoOk.barColors[0] &&
      out.steps.autoCongested.selectHealth === 'congested',
    'congestion réseau : teinte ambre + data-health=congested : ' + JSON.stringify({ h: out.steps.autoCongested.meterHealth, reasons: out.steps.autoCongested.reasons, border: out.steps.autoCongested.meterBorder, ok: out.steps.autoOk.meterBorder })
  );
  out.steps.autoBackOk = await page.evaluate(() => {
    window.__gshineAdaptiveFeed({}, 2500);
    return { state: window.__gshineAdaptiveState(), health: document.getElementById('qualityEffective').dataset.health };
  });
  check(out.steps.autoBackOk.health === 'ok' && out.steps.autoBackOk.state.uiHealth === 'ok', 'retour stable : état réseau ok');
  out.steps.autoLow = await page.evaluate(() => {
    window.__gshineAdaptiveReset();
    window.__gshineAdaptiveFeed({ lossRate: 0.5 }, 1000);
    window.__gshineAdaptiveFeed({ lossRate: 0.5 }, 3100);
    window.__gshineAdaptiveFeed({ lossRate: 0.5 }, 5200);
    const el = document.getElementById('qualityEffective');
    return {
      state: window.__gshineAdaptiveState(),
      level: el.dataset.level,
      barsOn: el.querySelectorAll('.qBar.on').length,
      barColors: Array.from(el.querySelectorAll('.qBar')).map((b) => getComputedStyle(b).backgroundColor),
    };
  });
  check(
    out.steps.autoLow.level === 'low' && out.steps.autoLow.state.uiLevel === 'low' && out.steps.autoLow.state.uiBarsOn === 1,
    'Auto dégradé : niveau Basse (1 barre) mis à jour en temps réel : ' + JSON.stringify(out.steps.autoLow.state)
  );
  await page.evaluate(() => window.__gshineAdaptiveReset());
  out.shots.desktopQuality = path.join(shotDir, 'tk48-quality-desktop.png');
  await page.screenshot({ path: out.shots.desktopQuality });
  await page.mouse.move(900, 700);
  await sleep(150);
  // Refermer Réglages pour comparer les deux boutons de sous-menus visibles
  // (exclusivité : la liste des jeux est déjà fermée).
  await page.click('#settingsCloseBtn');
  await sleep(150);
  out.steps.gamesButtonStyle = await page.evaluate(() => {
    const styleOf = (id) => {
      const el = document.getElementById(id);
      const cs = getComputedStyle(el);
      return {
        parent: el.parentElement ? el.parentElement.id || el.parentElement.tagName : null,
        width: Math.round(el.getBoundingClientRect().width),
        height: Math.round(el.getBoundingClientRect().height),
        display: cs.display,
        radius: cs.borderRadius,
        fontSize: cs.fontSize,
        bg: cs.backgroundColor,
        border: cs.borderColor,
        chevron: getComputedStyle(el, '::after').content,
        text: el.textContent.trim(),
        expanded: el.getAttribute('aria-expanded'),
      };
    };
    const pp = document.getElementById('padsPanel');
    return {
      games: styleOf('toggleGamesBtn'),
      settings: styleOf('settingsSubmenuBtn'),
      padsInSettings: !!(pp && pp.closest('#settingsSubmenuBody')),
      padsInGamesPanel: !!(pp && pp.closest('#gamesPanel')),
    };
  });
  const gb = out.steps.gamesButtonStyle;
  check(
    gb.games.parent === 'submenuTabs' && gb.settings.parent === 'submenuTabs' &&
      gb.games.width === gb.settings.width &&
      gb.games.height === gb.settings.height && gb.games.display === gb.settings.display &&
      gb.games.radius === gb.settings.radius && gb.games.fontSize === gb.settings.fontSize &&
      gb.games.bg === gb.settings.bg && gb.games.border === gb.settings.border &&
      gb.games.chevron === gb.settings.chevron && gb.games.text.includes('Liste des jeux'),
    'bouton liste des jeux semblable au sous-menu Réglages : ' + JSON.stringify(gb)
  );
  check(
    gb.padsInSettings && gb.padsInGamesPanel === false,
    'section Manettes intégrée dans Réglages & options, plus dans la liste des jeux : ' + JSON.stringify({ inSettings: gb.padsInSettings, inGames: gb.padsInGamesPanel })
  );
  await ctx.close();

  // Vue mobile : manette tactile colorée par slot sans débordement.
  const mctx = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
  await mctx.addInitScript(() => {
    window.__fakeGamepads = [];
    navigator.getGamepads = () => window.__fakeGamepads;
  });
  const mpage = await mctx.newPage();
  const merrs = []; mpage.on('pageerror', (e) => merrs.push(e.message));
  await mpage.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await mpage.waitForFunction(() => window.__gshinePadUiState && window.__gshineTouchPadState, null, { timeout: 15000 });
  await sleep(250);
  out.steps.mobile = await mpage.evaluate(() => {
    const tp = document.getElementById('touchPad');
    const btn = tp.querySelector('.tpBtn');
    return {
      touchSlotColor: tp.dataset.slotColor,
      touchVisible: !tp.hidden,
      btnBorder: getComputedStyle(btn).borderColor,
      overflowX: document.documentElement.scrollWidth > window.innerWidth + 1,
      overflowY: document.documentElement.scrollHeight > window.innerHeight + 1,
      touchState: window.__gshineTouchPadState(),
    };
  });
  check(
    out.steps.mobile.touchVisible === true && out.steps.mobile.touchSlotColor === '1' &&
      !out.steps.mobile.overflowX && !out.steps.mobile.overflowY,
    'mobile : manette tactile visible colorée slot 1, sans débordement : ' + JSON.stringify(out.steps.mobile.touchSlotColor)
  );
  out.shots.mobile = path.join(shotDir, 'tk48-mobile.png');
  await mpage.screenshot({ path: out.shots.mobile });
  await mctx.close();

  check(errs.length === 0 && merrs.length === 0, 'aucune pageerror : ' + JSON.stringify([errs, merrs]));
  console.log('VISUAL_THEME_JSON ' + JSON.stringify(out));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e); failures.push('exception');
  console.log('VISUAL_THEME_JSON ' + JSON.stringify(out));
  console.error(out.error);
} finally { try { await browser.close(); } catch (_) {} }
if (failures.length) process.exit(1);
