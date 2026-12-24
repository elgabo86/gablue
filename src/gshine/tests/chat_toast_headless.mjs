// Preuve headless TK-43 (sans jeu/gamescope) : les messages de chat des
// autres joueurs s'affichent en toast quand le panneau chat est caché, pas
// quand il est ouvert, pas pour ses propres messages ni les messages système.
import { createRequire } from 'node:module';
import path from 'node:path';

const pwDir = process.env.PLAYWRIGHT_MODULE_DIR || path.join(process.env.HOME || '', '.cache/opencode/pw');
const require = createRequire(path.join(pwDir, 'package.json'));
const { chromium } = require('playwright-core');
const base = process.env.TEST_BASE;
const shotDir = process.env.CHAT_TOAST_SHOT_DIR || path.join(process.env.HOME || '', '.cache/opencode');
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
const pageErrors = [];
const out = { failures, pageErrors, steps: {}, shots: {} };

async function openClient(pcName) {
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => pageErrors.push(pcName + ': ' + e.message));
  await page.goto(base + '/?transport=ws', { waitUntil: 'domcontentloaded' });
  await page.waitForFunction(
    () => window.__gshineChatState && window.__gshineChatOpen && window.__gshineToastsState,
    null,
    { timeout: 15000 }
  );
  await page.evaluate((name) => window.__gshineSetPcName(name), pcName);
  await page.click('#connectBtn');
  await page.waitForFunction(() => window.__gshineChatState().id, null, { timeout: 10000 });
  await page.waitForFunction(
    () => window.__gshineToastsState().items.every((t) => t.title !== 'Connexion perdue'),
    null,
    { timeout: 3000 }
  ).catch(() => {});
  await page.evaluate(() => window.__gshineClearToasts(true));
  return { ctx, page };
}

async function toasts(page) {
  return page.evaluate(() =>
    Array.from(document.querySelectorAll('#toasts .toast')).map((el) => ({
      title: (el.querySelector('.toast-title') || {}).textContent || '',
      text: (el.querySelector('.toast-text') || {}).textContent || '',
      kind: el.dataset.kind || '',
      hasInjected: !!el.querySelector('b'),
      visible: getComputedStyle(el).display !== 'none',
    }))
  );
}

async function chatState(page) {
  return page.evaluate(() => ({
    chat: window.__gshineChatState(),
    hidden: document.getElementById('chatPanel').hidden,
    badgeHidden: document.getElementById('chatBadge').hidden,
    badge: document.getElementById('chatBadge').textContent,
    messages: Array.from(document.querySelectorAll('#chatMessages .chat-msg')).map((li) => li.textContent),
  }));
}

async function sendFrom(page, text) {
  await page.evaluate((t) => {
    const input = document.getElementById('chatInput');
    input.value = t;
    document.getElementById('chatForm').requestSubmit();
  }, text);
}

try {
  const alice = await openClient('Alice');
  const bob = await openClient('Bob');
  await sleep(250);
  check((await chatState(alice.page)).hidden === true, 'Alice : chat caché au départ');
  check((await chatState(bob.page)).hidden === true, 'Bob : chat caché au départ');

  // 1) Message de Bob reçu par Alice chat caché → toast (pseudo + message).
  await sendFrom(bob.page, 'salut <b>Alice</b>');
  await alice.page.waitForFunction(
    () => window.__gshineToastsState().items.some((t) => t.title === 'Bob'),
    null,
    { timeout: 5000 }
  );
  out.steps.receivedHidden = {
    toasts: await toasts(alice.page),
    chat: await chatState(alice.page),
    bobToasts: await toasts(bob.page),
  };
  const rec = out.steps.receivedHidden.toasts.find((t) => t.title === 'Bob');
  check(
    !!rec && rec.text === 'salut <b>Alice</b>' && rec.hasInjected === false && rec.visible,
    'chat caché : toast Bob visible, texte échappé : ' + JSON.stringify(rec)
  );
  check(
    out.steps.receivedHidden.chat.hidden &&
      out.steps.receivedHidden.chat.badgeHidden === false &&
      out.steps.receivedHidden.chat.chat.unread >= 1,
    'chat caché : badge non-lus toujours incrémenté : ' + JSON.stringify(out.steps.receivedHidden.chat.chat)
  );
  check(
    out.steps.receivedHidden.bobToasts.length === 0,
    'message propre (Bob) : aucun toast : ' + JSON.stringify(out.steps.receivedHidden.bobToasts)
  );
  out.shots.toast = path.join(shotDir, 'tk43-chat-toast.png');
  await alice.page.screenshot({ path: out.shots.toast });

  // 2) Alice ouvre le chat : message de Bob → pas de toast, message affiché.
  await alice.page.evaluate(() => {
    window.__gshineClearToasts(true);
    window.__gshineChatOpen(true);
  });
  check((await chatState(alice.page)).hidden === false, 'Alice : chat ouvert');
  await sendFrom(bob.page, 'message chat ouvert');
  await alice.page.waitForFunction(
    () => window.__gshineChatState().messages.some((m) => m.includes('message chat ouvert')),
    null,
    { timeout: 5000 }
  ).catch(() => {});
  await sleep(200);
  out.steps.receivedOpen = {
    toasts: await toasts(alice.page),
    chat: await chatState(alice.page),
  };
  check(
    out.steps.receivedOpen.toasts.length === 0,
    'chat ouvert : aucun toast pour le message reçu : ' + JSON.stringify(out.steps.receivedOpen.toasts)
  );
  check(
    out.steps.receivedOpen.chat.messages.some((m) => m.includes('message chat ouvert')) &&
      out.steps.receivedOpen.chat.badgeHidden === true,
    'chat ouvert : message affiché, badge à zéro'
  );

  // 3) Message propre envoyé par Alice chat caché → pas de toast, badge +1.
  await alice.page.evaluate(() => {
    window.__gshineChatOpen(false);
    window.__gshineClearToasts(true);
  });
  await sendFrom(alice.page, 'mon propre message');
  await alice.page.waitForFunction(
    () => window.__gshineChatState().messages.some((m) => m.includes('mon propre message')),
    null,
    { timeout: 5000 }
  );
  await sleep(250);
  out.steps.ownHidden = {
    toasts: await toasts(alice.page),
    chat: await chatState(alice.page),
  };
  check(
    out.steps.ownHidden.toasts.length === 0,
    'message propre chat caché : aucun toast : ' + JSON.stringify(out.steps.ownHidden.toasts)
  );
  check(
    out.steps.ownHidden.chat.chat.unread >= 1 && out.steps.ownHidden.chat.badgeHidden === false,
    'message propre chat caché : badge incrémenté'
  );

  // 4) Message système (départ de Bob) → pas de toast même chat caché.
  await alice.page.evaluate(() => window.__gshineClearToasts(true));
  await bob.ctx.close();
  await alice.page.waitForFunction(
    () => document.querySelectorAll('#chatMessages .chat-system').length > 0,
    null,
    { timeout: 5000 }
  );
  await sleep(250);
  out.steps.systemHidden = {
    toasts: await toasts(alice.page),
    chat: await chatState(alice.page),
  };
  check(
    out.steps.systemHidden.toasts.length === 0,
    'message système chat caché : aucun toast : ' + JSON.stringify(out.steps.systemHidden.toasts)
  );
  check(pageErrors.length === 0, 'aucune pageerror');
  await alice.ctx.close();

  console.log('CHAT_TOAST_JSON ' + JSON.stringify(out));
} catch (e) {
  out.error = String(e && e.stack ? e.stack : e);
  failures.push('exception: ' + e);
  console.log('CHAT_TOAST_JSON ' + JSON.stringify(out));
  console.error(out.error);
} finally {
  try { await browser.close(); } catch (_) {}
}
if (failures.length) process.exit(1);
