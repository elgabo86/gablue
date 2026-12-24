// Preuve headless TK-66 (sans jeu) : indicateur qualité dans la rangée du logo
// Gshine, sélecteur Qualité resté dans Réglages, compteur d'utilisateurs
// connectés en direct (2 clients puis 1), desktop + mobile + plein écran.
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
const errs = [];
async function open(viewport, mobile, padCount = 0) {
  const ctx = await browser.newContext({ viewport, isMobile: mobile, hasTouch: mobile });
  // Manettes simulées déterministes (ne pas dépendre d'une manette de l'hôte).
  await ctx.addInitScript((n) => {
    window.__fakeGamepads = Array.from({ length: n }, (_, i) => ({
      index: i,
      id: '054c-09cc-Wireless Controller',
      connected: true,
      mapping: 'standard',
      axes: [0, 0, 0, 0],
      buttons: Array.from({ length: 17 }, () => ({ pressed: false, value: 0 })),
      vibrationActuator: { playEffect: () => Promise.resolve('complete'), reset: () => Promise.resolve('complete') },
    }));
    navigator.getGamepads = () => window.__fakeGamepads;
  }, padCount);
  const page = await ctx.newPage();
  page.on('pageerror', (e) => errs.push(e.message));
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineOnlineState && window.__gshineAdaptiveFeed && window.__gshineState, null, { timeout: 15000 });
  await sleep(250);
  await page.evaluate(() => {
    const sel = document.getElementById('qualitySelect');
    if (sel) { sel.value = 'auto'; sel.dispatchEvent(new Event('change', { bubbles: true })); }
    window.__gshineAdaptiveFeed({}, 1000);
  });
  await sleep(100);
  return { ctx, page };
}
async function brandInfo(page) {
  return page.evaluate(() => {
    const row = document.querySelector('.brandRow');
    const h1 = row ? row.querySelector('h1') : null;
    const q = document.getElementById('qualityEffective');
    const o = document.getElementById('onlineCount');
    const p = document.getElementById('padCount');
    const qr = q ? q.getBoundingClientRect() : null;
    const or = o ? o.getBoundingClientRect() : null;
    const pr = p ? p.getBoundingClientRect() : null;
    const pcs = p ? getComputedStyle(p) : null;
    const hr = h1 ? h1.getBoundingClientRect() : null;
    const qcs = q ? getComputedStyle(q) : null;
    return {
      h1Text: h1 ? h1.textContent : null,
      rowParent: row && row.parentElement ? row.parentElement.tagName : null,
      qualityInRow: !!(q && q.closest('.brandRow')),
      onlineInRow: !!(o && o.closest('.brandRow')),
      padInRow: !!(p && p.closest('.brandRow')),
      padVisible: !!p && pcs.display !== 'none' && pcs.visibility !== 'hidden' && pr.width > 0,
      padRect: pr ? { x: Math.round(pr.x), y: Math.round(pr.y), w: Math.round(pr.width), h: Math.round(pr.height) } : null,
      padText: p ? p.textContent : null,
      qualitySelectInRow: !!(row && row.querySelector('#qualitySelect')),
      qualitySelectInLive: !!document.querySelector('[data-settings-group="live"] #qualitySelect'),
      qualityVisible: !!q && !q.hidden && qcs.display !== 'none' && qr.width > 0,
      qualityRect: qr ? { x: Math.round(qr.x), y: Math.round(qr.y), w: Math.round(qr.width), h: Math.round(qr.height) } : null,
      onlineRect: or ? { x: Math.round(or.x), y: Math.round(or.y), w: Math.round(or.width), h: Math.round(or.height) } : null,
      h1Rect: hr ? { x: Math.round(hr.x), y: Math.round(hr.y), w: Math.round(hr.width), h: Math.round(hr.height) } : null,
      qualityLevel: q ? q.dataset.level : null,
      qualityBarsOn: q ? q.querySelectorAll('.qBar.on').length : 0,
      onlineText: o ? o.textContent : null,
      onlineState: window.__gshineOnlineState(),
      brandVisible: !!row && row.getBoundingClientRect().width > 0 && row.getBoundingClientRect().height > 0,
      overflowX: document.documentElement.scrollWidth > window.innerWidth + 1,
      primaryLeft: Math.min(
        ...Array.from(document.querySelectorAll('.headerPrimary button'))
          .filter((b) => {
            const cs = getComputedStyle(b);
            return cs.display !== 'none' && cs.visibility !== 'hidden' && !b.hidden;
          })
          .map((b) => b.getBoundingClientRect().left)
      ),
      controlsInViewport: Array.from(document.querySelectorAll('.headerPrimary button'))
        .filter((b) => {
          const cs = getComputedStyle(b);
          return cs.display !== 'none' && cs.visibility !== 'hidden' && !b.hidden;
        })
        .every((b) => {
          const r = b.getBoundingClientRect();
          return r.left >= 0 && r.right <= window.innerWidth + 1 && r.width > 0;
        }),
    };
  });
}
try {
  const d1 = await open({ width: 1280, height: 800 }, false);
  const m2 = await open({ width: 390, height: 844 }, true, 1);
  out.steps.desktop = await brandInfo(d1.page);
  out.steps.mobile = await brandInfo(m2.page);

  const d = out.steps.desktop, m = out.steps.mobile;
  check(
    d.h1Text === 'Gshine' && d.qualityInRow && d.onlineInRow && d.padInRow && d.padVisible &&
      d.rowParent === 'HEADER' && !d.qualitySelectInRow && d.qualitySelectInLive && d.brandVisible,
    'desktop : qualité et compteur dans la rangée du logo Gshine, sélecteur Qualité resté dans Réglages : ' + JSON.stringify(d)
  );
  check(
    d.qualityVisible && d.qualityRect && d.h1Rect &&
      d.qualityRect.x >= d.h1Rect.x + d.h1Rect.w - 1 && d.qualityRect.y < d.h1Rect.y + d.h1Rect.h + 8 &&
      d.onlineRect.x >= d.qualityRect.x + d.qualityRect.w - 1 &&
      d.padRect.x >= d.onlineRect.x + d.onlineRect.w - 1 && d.qualityLevel === 'medium' && d.qualityBarsOn === 2,
    'desktop : indicateur qualité visible juste à droite du logo (barres), puis compteur : ' + JSON.stringify([d.h1Rect, d.qualityRect, d.onlineRect])
  );
  check(
    m.brandVisible && m.qualityInRow && m.onlineInRow && m.padInRow && m.qualityVisible &&
      m.onlineState.visible && m.onlineState.padVisible && !m.overflowX && m.controlsInViewport &&
      m.padRect.x + m.padRect.w <= m.primaryLeft + 1,
    'mobile : qualité + compteurs visibles dans l’en-tête sans débordement ni chevauchement : ' + JSON.stringify({ q: m.qualityRect, o: m.onlineRect, p: m.padRect, primaryLeft: m.primaryLeft, overflowX: m.overflowX, controls: m.controlsInViewport })
  );

  const small = await open({ width: 360, height: 740 }, true, 0);
  out.steps.mobile360 = await brandInfo(small.page);
  const s360 = out.steps.mobile360;
  check(
    s360.padInRow && s360.padVisible && !s360.overflowX && s360.controlsInViewport &&
      s360.padRect.x + s360.padRect.w <= s360.primaryLeft + 1,
    'mobile 360 : compteurs visibles sans chevauchement des boutons : ' +
      JSON.stringify({ q: s360.qualityRect, o: s360.onlineRect, p: s360.padRect, primaryLeft: s360.primaryLeft })
  );
  await small.ctx.close();

  // 2 clients connectés → compteur 2 en direct sur les deux pages.
  await d1.page.click('#connectBtn');
  await m2.page.click('#connectBtn');
  await d1.page.waitForFunction(() => window.__gshineState().ws === 1, null, { timeout: 10000 });
  await m2.page.waitForFunction(() => window.__gshineState().ws === 1, null, { timeout: 10000 });
  await d1.page.waitForFunction(() => window.__gshineOnlineState().count === 2, null, { timeout: 8000 });
  await m2.page.waitForFunction(() => window.__gshineOnlineState().count === 2, null, { timeout: 8000 });
  out.steps.two = {
    desktop: await d1.page.evaluate(() => window.__gshineOnlineState()),
    mobile: await m2.page.evaluate(() => window.__gshineOnlineState()),
  };
  check(
    out.steps.two.desktop.count === 2 && out.steps.two.desktop.text === '👥 2' &&
      out.steps.two.desktop.label.includes('2') && out.steps.two.desktop.title.includes('2') &&
      out.steps.two.mobile.count === 2 && out.steps.two.mobile.visible,
    '2 clients connectés : compteur 👥 2 + aria-label/tooltip mis à jour en direct : ' + JSON.stringify(out.steps.two)
  );
  await d1.page.waitForFunction(() => window.__gshineOnlineState().pads === 1, null, { timeout: 8000 });
  await m2.page.waitForFunction(() => window.__gshineOnlineState().pads === 1, null, { timeout: 8000 });
  out.steps.pads = {
    desktop: await d1.page.evaluate(() => window.__gshineOnlineState()),
    mobile: await m2.page.evaluate(() => window.__gshineOnlineState()),
    status: await (await fetch(base + '/api/status')).json(),
  };
  check(
    out.steps.pads.desktop.pads === 1 && out.steps.pads.desktop.padText === '🎮 1' &&
      out.steps.pads.desktop.padLabel.includes('1') && out.steps.pads.desktop.padTitle.includes('1') &&
      out.steps.pads.mobile.pads === 1 && out.steps.pads.mobile.padText === '🎮 1' &&
      out.steps.pads.mobile.padVisible && out.steps.pads.mobile.padInBrandRow &&
      (out.steps.pads.status.pad_roster || []).length === 1,
    '1 manette connectée (poste mobile) : compteur 🎮 1 en direct sur les deux pages : ' + JSON.stringify(out.steps.pads)
  );
  // Déconnexion du mobile → le desktop revient à 1 en direct.
  await m2.ctx.close();
  await d1.page.waitForFunction(() => window.__gshineOnlineState().count === 1, null, { timeout: 8000 });
  await d1.page.waitForFunction(() => window.__gshineOnlineState().pads === 0, null, { timeout: 8000 });
  out.steps.one = await d1.page.evaluate(() => window.__gshineOnlineState());
  check(
    out.steps.one.count === 1 && out.steps.one.text === '👥 1' &&
      out.steps.one.pads === 0 && out.steps.one.padText === '🎮 0',
    'déconnexion d’un client : compteurs 👥 1 et 🎮 0 en direct : ' + JSON.stringify(out.steps.one)
  );

  // Plein écran PC : la rangée du logo (qualité + compteur) reste lisible dans le menu escamotable.
  await d1.page.click('#fsBtn');
  await d1.page.waitForFunction(() => window.__gshineFullscreenState && window.__gshineFullscreenState().active === true, null, { timeout: 5000 });
  await d1.page.mouse.move(2, 120);
  await d1.page.waitForFunction(() => window.__gshineFullscreenState().menuRevealed === true, null, { timeout: 4000 });
  await sleep(120);
  out.steps.fullscreen = await d1.page.evaluate(() => {
    const row = document.querySelector('.brandRow');
    const r = row ? row.getBoundingClientRect() : null;
    const q = document.getElementById('qualityEffective');
    const o = document.getElementById('onlineCount');
    const p = document.getElementById('padCount');
    const qr = q ? q.getBoundingClientRect() : null;
    const or = o ? o.getBoundingClientRect() : null;
    const pr = p ? p.getBoundingClientRect() : null;
    const pcs = p ? getComputedStyle(p) : null;
    return {
      menuRevealed: window.__gshineFullscreenState().menuRevealed,
      rowVisible: !!r && r.width > 0 && r.height > 0 && getComputedStyle(row).display !== 'none',
      qualityVisible: !!q && !q.hidden && qr.width > 0,
      onlineVisible: !!o && or.width > 0,
      padVisible: !!p && pcs.display !== 'none' && pcs.visibility !== 'hidden' && pr.width > 0,
    };
  });
  check(
    out.steps.fullscreen.menuRevealed && out.steps.fullscreen.rowVisible &&
      out.steps.fullscreen.qualityVisible && out.steps.fullscreen.onlineVisible &&
      out.steps.fullscreen.padVisible,
    'plein écran PC : qualité + compteurs lisibles dans le menu escamotable : ' + JSON.stringify(out.steps.fullscreen)
  );
  await d1.page.keyboard.press('Escape');
  await d1.ctx.close();
  check(errs.length === 0, 'aucune pageerror : ' + JSON.stringify(errs));
  console.log('ONLINE_QUALITY_JSON ' + JSON.stringify(out));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e); failures.push('exception');
  console.log('ONLINE_QUALITY_JSON ' + JSON.stringify(out));
  console.error(out.error);
} finally { try { await browser.close(); } catch (_) {} }
if (failures.length) process.exit(1);
