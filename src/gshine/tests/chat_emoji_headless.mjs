// Preuve headless TK-54 (sans jeu) : palette d'emojis du chat sur PC
// uniquement, insertion dans le champ, envoi et affichage de l'emoji.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');
const base = process.env.TEST_BASE;
const shotDir = process.env.CHAT_EMOJI_SHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const failures = [];
function check(cond, msg) {
  console.log((cond ? 'OK   ' : 'FAIL ') + msg);
  if (!cond) failures.push(msg);
}
const browser = await chromium.launch({ headless: true, args: ['--no-sandbox', '--disable-dev-shm-usage'] });
const pageErrors = [];
const out = { failures, pageErrors, steps: {}, shots: {} };
const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
const page = await ctx.newPage();
page.on('pageerror', (e) => pageErrors.push(e.message));
try {
  await page.goto(base + '/?transport=ws', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(() => window.__gshineChatState && window.__gshineChatEmojiState, null, { timeout: 15000 });
  await page.click('#connectBtn');
  await page.waitForFunction(() => window.__gshineChatState().id, null, { timeout: 10000 });
  await page.evaluate(() => window.__gshineChatOpen(true));
  await sleep(150);
  out.steps.initial = await page.evaluate(() => window.__gshineChatEmojiState());
  check(
    out.steps.initial.buttonVisible === true &&
      out.steps.initial.count >= 20 &&
      out.steps.initial.paletteVisible === false &&
      out.steps.initial.expanded === 'false',
    'PC : bouton 🙂 visible, palette fermée avec >=20 emojis : ' + JSON.stringify(out.steps.initial)
  );
  await page.click('#emojiBtn');
  await sleep(120);
  out.steps.open = await page.evaluate(() => window.__gshineChatEmojiState());
  check(
    out.steps.open.open === true && out.steps.open.paletteVisible === true &&
      out.steps.open.expanded === 'true',
    'clic 🙂 ouvre la palette : ' + JSON.stringify(out.steps.open)
  );
  out.shots.palette = path.join(shotDir, 'tk54-chat-emoji-palette.png');
  await page.screenshot({ path: out.shots.palette });

  await page.click('#emojiPalette [data-emoji="😀"]');
  await sleep(120);
  out.steps.inserted = await page.evaluate(() => window.__gshineChatEmojiState());
  check(
    out.steps.inserted.inputValue === '😀' &&
      out.steps.inserted.open === false &&
      out.steps.inserted.paletteVisible === false,
    'clic emoji insère 😀 dans le champ et referme la palette : ' + JSON.stringify(out.steps.inserted)
  );
  // Ajoute un texte puis envoie : le message affiché contient l'emoji.
  await page.evaluate(() => {
    const i = document.getElementById('chatInput');
    i.value = i.value + ' salut';
    document.getElementById('chatForm').requestSubmit();
  });
  await page.waitForFunction(
    () => window.__gshineChatState().messages.some((m) => m.includes('😀 salut')),
    null,
    { timeout: 5000 }
  );
  const chat = await page.evaluate(() => ({
    chat: window.__gshineChatState(),
    dom: document.getElementById('chatMessages').textContent,
    hasImg: document.querySelectorAll('#chatMessages img').length,
  }));
  out.steps.sent = chat;
  check(
    chat.chat.messages.some((m) => m.includes('😀 salut')) && chat.dom.includes('😀') && chat.hasImg === 0,
    'message avec emoji affiché via textContent : ' + JSON.stringify(chat.dom.slice(-80))
  );

  // Échap referme, clic extérieur referme.
  await page.click('#emojiBtn');
  await sleep(80);
  await page.keyboard.press('Escape');
  await sleep(100);
  check((await page.evaluate(() => window.__gshineChatEmojiState())).open === false, 'Échap referme la palette');
  await page.click('#emojiBtn');
  await sleep(80);
  await page.mouse.click(400, 400);
  await sleep(100);
  check((await page.evaluate(() => window.__gshineChatEmojiState())).open === false, 'clic extérieur referme la palette');
  await ctx.close();

  // Mobile : bouton et palette masqués.
  const mctx = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  const mp = await mctx.newPage();
  mp.on('pageerror', (e) => pageErrors.push('mobile: ' + e.message));
  await mp.goto(base + '/', { waitUntil: 'domcontentloaded' });
  await mp.waitForFunction(() => window.__gshineChatEmojiState, null, { timeout: 15000 });
  await mp.evaluate(() => window.__gshineChatOpen(true));
  await sleep(150);
  out.steps.mobile = await mp.evaluate(() => window.__gshineChatEmojiState());
  check(
    out.steps.mobile.buttonVisible === false && out.steps.mobile.paletteVisible === false,
    'mobile : bouton/palette emojis masqués : ' + JSON.stringify(out.steps.mobile)
  );
  await mctx.close();
  check(pageErrors.length === 0, 'aucune pageerror');
  console.log('CHAT_EMOJI_JSON ' + JSON.stringify(out));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
  failures.push('exception: ' + e);
  console.log('CHAT_EMOJI_JSON ' + JSON.stringify(out));
  console.error(out.error);
} finally {
  try { await browser.close(); } catch (_) {}
}
if (failures.length) process.exit(1);
