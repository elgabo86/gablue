// Preuve headless TK-49 (sans jeu) : demande de pseudo à la première connexion,
// persistance navigateur et modification ultérieure depuis Manettes.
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
const state = () => page.evaluate(() => ({
  prompt: window.__gshinePseudoPromptState(),
  you: window.__gshineChatState ? window.__gshineChatState().you : null,
  field: document.getElementById('pcNameInput') ? document.getElementById('pcNameInput').value : null,
  inPads: !!document.getElementById('pcNameInput')?.closest('#padsPanel'),
  inChat: !!document.getElementById('pcNameInput')?.closest('#chatPanel'),
}));
try {
  await page.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshinePseudoPromptState && window.__gshinePadUiState, null, { timeout: 15000 });
  await sleep(250);
  out.steps.first = await state();
  check(out.steps.first.prompt.visible === true && out.steps.first.prompt.inputValue.startsWith('Joueur'), 'premier chargement : demande de pseudo visible avec défaut : ' + JSON.stringify(out.steps.first.prompt));
  check(out.steps.first.inPads === false && out.steps.first.inChat === true, 'champ pseudo dans la fenêtre de chat, plus dans Manettes');
  await page.fill('#pseudoInput', 'Alex');
  await page.click('#pseudoForm button[type="submit"]');
  await sleep(200);
  out.steps.chosen = await state();
  check(out.steps.chosen.prompt.visible === false && out.steps.chosen.prompt.storedName === 'Alex' && out.steps.chosen.you === 'Alex' && out.steps.chosen.field === 'Alex', 'pseudo validé, persisté et propagé : ' + JSON.stringify(out.steps.chosen));
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshinePseudoPromptState, null, { timeout: 15000 });
  await sleep(250);
  out.steps.reloaded = await state();
  check(out.steps.reloaded.prompt.visible === false && out.steps.reloaded.you === 'Alex', 'rechargement : pas de nouvelle demande, pseudo conservé : ' + JSON.stringify(out.steps.reloaded));
  await page.evaluate(() => { if (document.getElementById('chatPanel').hidden) document.getElementById('chatBtn').click(); });
  await sleep(120);
  await page.fill('#pcNameInput', 'Sam');
  await sleep(200);
  out.steps.edited = await state();
  check(out.steps.edited.prompt.storedName === 'Sam' && out.steps.edited.you === 'Sam', 'modification depuis Manettes persistée : ' + JSON.stringify(out.steps.edited));
  // Frappe réelle : le champ ne doit ni bloquer l'espace ni se réécrire en vidant.
  const nameInput = page.locator('#pcNameInput');
  await nameInput.click();
  await page.keyboard.press('Control+A');
  await page.keyboard.press('Backspace');
  out.steps.clearedField = await nameInput.inputValue();
  await page.keyboard.type('Jean Pierre', { delay: 10 });
  out.steps.typedField = await nameInput.inputValue();
  out.steps.typedState = await state();
  check(out.steps.clearedField === '' && out.steps.typedField === 'Jean Pierre' && out.steps.typedState.prompt.storedName === 'Jean Pierre' && out.steps.typedState.you === 'Jean Pierre',
    'saisie au clavier avec espace conservée : ' + JSON.stringify({ champ: out.steps.clearedField, tape: out.steps.typedField, etat: out.steps.typedState }));
  await nameInput.blur();
  await sleep(100);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshinePseudoPromptState, null, { timeout: 15000 });
  await sleep(250);
  out.steps.reloaded2 = await state();
  check(out.steps.reloaded2.prompt.visible === false && out.steps.reloaded2.you === 'Jean Pierre', 'rechargement conserve le pseudo modifié');
  // Nouvelle origine (nouveau nom tunnel/local/Tailscale) : localStorage
  // vierge, mais le profil serveur indexé par l'appareil restaure pseudo et
  // station sans redemander le nom.
  await sleep(200);
  const stationBefore = await page.evaluate(() => window.__gshinePadUiState().clientStationId);
  const ctx2 = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page2 = await ctx2.newPage();
  const errs2 = []; page2.on('pageerror', (e) => errs2.push(e.message));
  await page2.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await page2.waitForFunction(() => window.__gshinePseudoPromptState, null, { timeout: 15000 });
  await sleep(400);
  out.steps.newOrigin = await page2.evaluate(() => ({
    prompt: window.__gshinePseudoPromptState(),
    you: window.__gshineChatState().you,
    station: window.__gshinePadUiState().clientStationId,
    localStorage: localStorage.getItem('gshine.pcName'),
    localStorageStation: localStorage.getItem('gshine.stationId'),
  }));
  check(
    out.steps.newOrigin.prompt.visible === false &&
      out.steps.newOrigin.you === 'Jean Pierre' &&
      out.steps.newOrigin.localStorage === 'Jean Pierre' &&
      out.steps.newOrigin.localStorageStation === stationBefore,
    'nouvelle origine : pseudo et station restaurés du profil serveur : ' + JSON.stringify(out.steps.newOrigin)
  );
  check(errs2.length === 0, 'nouvelle origine sans pageerror : ' + JSON.stringify(errs2));
  await ctx2.close();
  await page.evaluate(() => localStorage.removeItem('gshine.pcName'));
  await page.reload({ waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshinePseudoPromptState, null, { timeout: 15000 });
  await sleep(350);
  out.steps.cleared = await state();
  check(
    out.steps.cleared.prompt.visible === false && out.steps.cleared.you === 'Jean Pierre',
    'pseudo effacé du localStorage : restauré depuis le profil serveur : ' + JSON.stringify(out.steps.cleared)
  );
  check(errs.length === 0, 'aucune pageerror : ' + JSON.stringify(errs));
  console.log('PSEUDO_PROMPT_JSON ' + JSON.stringify(out));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e); failures.push('exception');
  console.log('PSEUDO_PROMPT_JSON ' + JSON.stringify(out));
  console.error(out.error);
} finally { try { await ctx.close(); } catch (_) {} try { await browser.close(); } catch (_) {} }
if (failures.length) process.exit(1);
