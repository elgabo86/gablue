// Tests unitaires du contrôleur de qualité adaptative (TK-17), exécutés par
// tests/test_adaptive.py via Node (aucun réseau).
"use strict";

const assert = require("assert");
const A = require("../web/adaptive.js");

const congested = {
  lossRate: 0.15,
  rttMs: 420,
  jitter: 0.08,
  jitterBufferMs: 240,
  availableBitrate: 900000,
};
const stable = {
  lossRate: 0,
  rttMs: 12,
  jitter: 0.003,
  jitterBufferMs: 25,
  availableBitrate: 12000000,
};

function feedMany(c, sample, from, to, step) {
  const out = [];
  for (let t = from; t <= to; t += step) {
    const r = c.sample(sample, t);
    if (r.changed) out.push({ t, bitrate: r.bitrate, effective: r.effective, direction: r.direction });
  }
  return out;
}

function testDefaults() {
  const changes = [];
  const c = A.createController({}, (b, e, d) => changes.push({ b, e, d }));
  const s = c.state();
  assert.strictEqual(s.bitrate, 2500000);
  assert.strictEqual(s.effective, "medium");
  assert.strictEqual(s.scale, 0.75);
  assert.strictEqual(s.floorBitrate, 400000);
  assert.strictEqual(s.maxBitrate, 16000000);
  assert.strictEqual(changes.length, 0);
  assert.strictEqual(A.autoQualityForBitrate(400000), "low");
  assert.strictEqual(A.autoQualityForBitrate(1400000), "medium");
  assert.strictEqual(A.autoQualityForBitrate(6000000), "high");
  assert.strictEqual(A.autoQualityForBitrate(12000000), "veryhigh");
  assert.strictEqual(A.formatBitrate(2500000), "2,5 Mbit/s");
  assert.strictEqual(A.formatBitrate(800000), "800 kbit/s");
}

function testHysteresisBaisse() {
  const changes = [];
  const c = A.createController({}, (b, e, d) => changes.push({ b, e, d }));
  const early = feedMany(c, congested, 0, 1900, 100);
  assert.deepStrictEqual(early, [], "aucune baisse avant ~2 s de congestion");
  const r2000 = c.sample(congested, 2000);
  assert.strictEqual(r2000.changed, true);
  assert.strictEqual(r2000.direction, "down");
  assert.strictEqual(r2000.bitrate, Math.floor(2500000 * 0.7));
  assert.strictEqual(r2000.effective, "medium");
  // Hystérésis : une nouvelle baisse attend ~2 s de congestion persistante.
  const between = feedMany(c, congested, 2100, 3900, 100);
  assert.deepStrictEqual(between, []);
  const r4000 = c.sample(congested, 4000);
  assert.strictEqual(r4000.changed, true);
  assert.strictEqual(r4000.bitrate, Math.floor(r2000.bitrate * 0.7));
  assert.strictEqual(r4000.effective, "low");
  assert.strictEqual(changes.length, 2);
}

function testPlancher() {
  const c = A.createController();
  const downs = feedMany(c, congested, 0, 30000, 100);
  assert.ok(downs.length >= 3, "plusieurs baisses successives");
  assert.strictEqual(c.state().bitrate, 400000, "plancher atteint");
  assert.strictEqual(c.state().effective, "low");
  for (const d of downs) {
    assert.ok(d.bitrate >= 400000, "jamais sous le plancher");
  }
  for (let i = 1; i < downs.length; i++) {
    assert.ok(downs[i].t - downs[i - 1].t >= 1000, "au plus une baisse par seconde");
  }
}

function testRecuperationCubicEtPlafond() {
  const c = A.createController();
  c.sample(congested, 0);
  const down = c.sample(congested, 2000);
  assert.strictEqual(down.changed, true);
  assert.strictEqual(down.bitrate, 1750000);
  // Stable < 1 s : aucune hausse.
  assert.strictEqual(c.sample(stable, 2500).changed, false);
  assert.strictEqual(c.sample(stable, 3000).changed, false);
  // Stable >= 1 s et délai mini écoulé : hausse progressive, pas un saut au max.
  const firstUp = c.sample(stable, 3500);
  assert.strictEqual(firstUp.changed, true);
  assert.strictEqual(firstUp.direction, "up");
  assert.ok(firstUp.bitrate > down.bitrate && firstUp.bitrate < c.config.maxBitrate);
  assert.ok(firstUp.bitrate <= Math.floor(down.bitrate * 1.26), "hausse progressive");
  const ups = [{ t: 3500, bitrate: firstUp.bitrate }];
  ups.push(...feedMany(c, stable, 4000, 60000, 500));
  assert.ok(ups.length >= 3, "plusieurs hausses progressives");
  for (let i = 1; i < ups.length; i++) {
    assert.ok(ups[i].t - ups[i - 1].t >= 1000, "au plus une hausse par seconde");
    assert.ok(ups[i].bitrate > ups[i - 1].bitrate, "hausse strictement croissante");
  }
  assert.strictEqual(c.state().bitrate, 16000000, "plafond max atteint");
  assert.strictEqual(c.state().effective, "veryhigh");
  assert.ok(ups.every((u) => u.bitrate <= 16000000), "jamais au-dessus du cran max");
  // Une fois au plafond, plus rien.
  assert.strictEqual(c.sample(stable, 61000).changed, false);
}

function testRaisonsEtSeuils() {
  const cfg = A.DEFAULT_CONFIG;
  assert.deepStrictEqual(A.congestionReasons(stable, 2500000, cfg), []);
  assert.ok(A.congestionReasons({ lossRate: 0.05 }, 2500000, cfg).includes("pertes"));
  assert.ok(A.congestionReasons({ rttMs: 300 }, 2500000, cfg).includes("rtt"));
  assert.ok(A.congestionReasons({ jitter: 0.06 }, 2500000, cfg).includes("jitter"));
  assert.ok(A.congestionReasons({ jitterBufferMs: 200 }, 2500000, cfg).includes("jitter_buffer"));
  // Le débit disponible estimé côté récepteur seul ne doit pas déclencher de
  // congestion (scène statique/chargement = débit réel bas, pas le réseau).
  assert.deepStrictEqual(
    A.congestionReasons({ availableBitrate: 100000 }, 2500000, cfg),
    []
  );
  // Seuil de changement : pas deux changements à moins d'une seconde.
  const c = A.createController({ congestionPersistMs: 100, stableRecoverMs: 100 });
  c.sample(congested, 0);
  const d = c.sample(congested, 200);
  assert.strictEqual(d.changed, true);
  assert.strictEqual(c.sample(congested, 500).changed, false);
}

function testJitterBufferIntervalle() {
  // Un pic ancien (moyenne cumulée haute) ne doit pas déclencher de congestion
  // si le dernier intervalle est sain.
  // jitterBufferDelay est en secondes dans getStats().
  const prev = { jitterBufferDelay: 0.9, jitterBufferEmittedCount: 10 };
  const healthy = { jitterBufferDelay: 0.92, jitterBufferEmittedCount: 30 };
  const ms = A.intervalJitterBufferMs(prev, healthy);
  assert.ok(Math.abs(ms - 1) < 1e-9, "delta 20 ms / 20 images = 1 ms");
  assert.deepStrictEqual(
    A.congestionReasons({ ...stable, jitterBufferMs: ms }, 2500000, A.DEFAULT_CONFIG),
    []
  );
  // Un vrai pic récent reste détecté.
  const spike = { jitterBufferDelay: 0.92 + 4.0, jitterBufferEmittedCount: 50 };
  const spikeMs = A.intervalJitterBufferMs(healthy, spike);
  assert.ok(Math.abs(spikeMs - 200) < 1e-9, "delta 4000 ms / 20 images = 200 ms");
  assert.ok(
    A.congestionReasons({ jitterBufferMs: spikeMs }, 2500000, A.DEFAULT_CONFIG).includes(
      "jitter_buffer"
    )
  );
  // Sans historique : repli sur la moyenne cumulée.
  assert.ok(Math.abs(A.intervalJitterBufferMs(null, healthy) - (0.92 / 30) * 1000) < 1e-9);
  assert.strictEqual(A.intervalJitterBufferMs(null, null), null);
}

function testDebitDispoIgnore() {
  // Scène calme prolongée : débit reçu faible mais aucune perte/jitter/RTT.
  const calm = {
    lossRate: 0,
    rttMs: 5,
    jitter: 0.002,
    jitterBufferMs: 12,
    availableBitrate: 80000,
    throughputBps: 80000,
  };
  const c = A.createController();
  const changes = feedMany(c, calm, 0, 60000, 500);
  assert.ok(
    changes.every((c) => c.direction === "up"),
    "aucune baisse due au seul débit reçu faible"
  );
  assert.strictEqual(c.state().bitrate, 16000000, "la montée continue jusqu'au plafond");
  assert.strictEqual(c.state().effective, "veryhigh");
}

function testDecodeurFileEtPlafond() {
  const cfg = A.DEFAULT_CONFIG;
  assert.deepStrictEqual(A.congestionReasons(stable, 2500000, cfg), []);
  assert.ok(
    A.congestionReasons({ ...stable, decodeQueueSize: 7 }, 2500000, cfg).includes("decodeur"),
    "file VideoDecoder élevée = congestion décodeur"
  );
  assert.ok(
    A.congestionReasons({ ...stable, framesDropped: 3 }, 2500000, cfg).includes("decodeur"),
    "trames abandonnées = congestion décodeur"
  );
  // Surcharge décodeur au départ (medium 2,5 Mbit/s) : baisse ×0,5 après ~1 s
  // (plus rapide que le réseau), plafond mémorisé sous le cran medium, puis
  // récupération bloquée sous ce plafond (échelle basse stable).
  const c = A.createController();
  const overload = { ...stable, decodeQueueSize: 7, framesDropped: 3 };
  assert.strictEqual(c.sample(overload, 0).changed, false);
  assert.strictEqual(c.sample(overload, 500).changed, false);
  const drop = c.sample(overload, 1000);
  assert.strictEqual(drop.changed, true);
  assert.strictEqual(drop.direction, "down");
  assert.strictEqual(drop.bitrate, 1250000);
  assert.strictEqual(drop.effective, "low");
  assert.strictEqual(c.state().decodeCeiling, 1399999);
  const ups = [];
  for (let t = 2000; t <= 30000; t += 500) {
    const r = c.sample(stable, t);
    if (r.changed) ups.push({ t, bitrate: r.bitrate, effective: r.effective });
  }
  assert.ok(ups.length >= 1, "récupération possible sous le plafond");
  assert.ok(
    ups.every((u) => u.bitrate <= 1399999 && u.effective === "low"),
    "récupération plafonnée sous le cran medium : " + JSON.stringify(ups)
  );
  assert.strictEqual(c.state().bitrate, 1399999);
  assert.strictEqual(c.state().effective, "low");
  // Re-sondage par paliers (1 min par cran) : le plafond ne reste pas bloqué
  // à vie sous Medium (seuil 1 400 000) après un incident ponctuel ; au bout
  // d'une minute le plafond passe au max Medium et Auto retente Medium.
  const relaxed = [];
  for (let t = 61000; t <= 70000; t += 500) {
    const r = c.sample(stable, t);
    if (r.changed) relaxed.push({ t, bitrate: r.bitrate, effective: r.effective });
  }
  assert.ok(c.state().decodeCeiling > 1400000, "plafond décodeur relâché");
  assert.ok(
    relaxed.some((u) => u.effective === "medium"),
    "Auto retente Medium après re-sondage : " + JSON.stringify(relaxed)
  );
  // Un reset libère le plafond.
  c.reset();
  assert.strictEqual(c.state().decodeCeiling, 16000000);
}

function testAbandonIsoleDemarrageIgnore() {
  // Un resync isolé pendant le chargement du jeu (startup) ne doit pas
  // tomber l'Auto en Basse pour toute la session ; une file décodeur
  // réellement haute pendant startup reste traitée.
  const c = A.createController();
  const loadDrop = { ...stable, framesDropped: 7, startup: true };
  const downs = feedMany(c, loadDrop, 0, 5000, 250).filter((x) => x.direction === "down");
  assert.deepStrictEqual(downs, [], "abandon isolé de démarrage ignoré");
  assert.strictEqual(c.state().decodeCeiling, 16000000);
  const c2 = A.createController({ decodeCongestionPersistMs: 1200 });
  const loadQueue = { ...stable, decodeQueueSize: 7, startup: true };
  c2.sample(loadQueue, 0);
  c2.sample(loadQueue, 500);
  c2.sample(loadQueue, 1000);
  const down = c2.sample(loadQueue, 1500);
  assert.strictEqual(down.changed, true, "file haute soutenue toujours traitée");
  assert.strictEqual(down.direction, "down");
}

function testPlafondAppareilLoopLag() {
  // PC fluide (loop lag ~0) : Auto atteint 16 Mbit/s sans plafond appareil.
  const c = A.createController();
  const clean = feedMany(c, { ...stable, loopLagMs: 4 }, 0, 15000, 250);
  assert.strictEqual(c.state().bitrate, 16000000);
  assert.strictEqual(c.state().deviceCeiling, 16000000);
  assert.ok(clean.length > 0);
  // Appareil chargé (thread principal en retard ~60 ms) au-dessus de High :
  // Auto plafonne à High (11 999 999) après la fenêtre soutenue.
  const loaded = { ...stable, loopLagMs: 60 };
  const changes = [];
  for (let t = 15250; t <= 30000; t += 250) {
    const r = c.sample(loaded, t);
    if (r.changed) changes.push({ t, bitrate: r.bitrate, effective: r.effective, reasons: r.reasons });
  }
  const cap = changes.find((x) => x.reasons.includes("appareil"));
  assert.ok(cap, "baisse appareil déclenchée : " + JSON.stringify(changes));
  assert.ok(cap.bitrate <= 11999999);
  assert.strictEqual(c.state().deviceCeiling, 11999999);
  assert.strictEqual(c.state().effective, "high");
  assert.ok(
    c.state().bitrate <= 11999999,
    "Auto reste plafonné à High : " + c.state().bitrate
  );
  // Aucune hausse au-dessus de High avant le re-sondage (5 min).
  const ups = [];
  for (let t = 31000; t <= 200000; t += 1000) {
    const r = c.sample(loaded, t);
    if (r.changed) ups.push({ t, bitrate: r.bitrate, effective: r.effective });
  }
  assert.ok(
    ups.every((u) => u.bitrate <= 11999999),
    "pas de retour en Très haute avant re-sondage : " + JSON.stringify(ups.slice(0, 5))
  );
  // Un petit retard (< seuil) ne pose pas de plafond.
  const c2 = A.createController();
  feedMany(c2, { ...stable, loopLagMs: 20 }, 0, 20000, 250);
  assert.strictEqual(c2.state().deviceCeiling, 16000000);
}

function testSyncBitrateRespectePlafond() {
  const sent = [];
  const c = A.createController({}, (b, e, d, reasons) => sent.push({ b, e, d, reasons }));
  // La montée atteint 16 Mbit/s puis le plafond appareil se pose.
  feedMany(c, { ...stable, loopLagMs: 60 }, 0, 20000, 250);
  assert.ok(c.state().deviceCeiling !== 16000000);
  sent.length = 0;
  c.syncBitrate(12000000);
  assert.strictEqual(c.state().bitrate, 11999999, "syncBitrate borné par le plafond");
  assert.ok(
    sent.some((m) => m.reasons.includes("plafond")),
    "la cible bornée est renvoyée au serveur"
  );
}

function testDecodeurDropIsoleMemorise() {
  // Un resync isolé (trames abandonnées puis plus rien) doit quand même
  // déclencher la baisse après la persistance, au lieu de laisser l'Auto
  // remonter à 10 Mbit/s entre deux resyncs espacés.
  const c = A.createController();
  const drop = { ...stable, framesDropped: 7 };
  assert.strictEqual(c.sample(drop, 0).changed, false);
  assert.strictEqual(c.sample(stable, 500).changed, false);
  const r = c.sample(stable, 1000);
  assert.strictEqual(r.changed, true);
  assert.strictEqual(r.direction, "down");
  assert.ok(r.reasons.includes("decodeur"));
  assert.strictEqual(c.state().decodeCeiling, 1399999);
  assert.strictEqual(c.state().lastDecodeDropAt, null, "drop consommé par la baisse");
  // Pas de deuxième baisse pour le même drop ; la récupération reste plafonnée.
  const ups = [];
  for (let t = 1500; t <= 30000; t += 500) {
    const up = c.sample(stable, t);
    if (up.changed) ups.push(up);
  }
  assert.ok(ups.every((u) => u.direction === "up"), "une seule baisse par drop");
  assert.ok(ups.length >= 1, "récupération possible sous le plafond");
  assert.ok(ups.every((u) => u.bitrate <= 1399999 && u.effective === "low"));
  c.reset();
  assert.strictEqual(c.state().lastDecodeDropAt, null);
  assert.strictEqual(c.state().decodeCeiling, 16000000);
}

function testPicQueueIsoleNeBaissePas() {
  // Un pic transitoire de decodeQueueSize (sans trame abandonnée) ne doit pas
  // être mémorisé 4 s et provoquer une baisse/plafond décodeur fictif.
  const c = A.createController();
  const peak = { ...stable, decodeQueueSize: 7, framesDropped: 0 };
  assert.strictEqual(c.sample(peak, 0).changed, false);
  assert.strictEqual(c.state().lastDecodeDropAt, null);
  for (let t = 250; t <= 5000; t += 250) {
    const r = c.sample(stable, t);
    assert.notStrictEqual(r.direction, "down", "aucune baisse pour un pic isolé t=" + t);
    assert.ok(!r.reasons.includes("decodeur"), "pas de congestion décodeur fictive t=" + t);
    if (!r.changed) assert.deepStrictEqual(r.reasons, []);
  }
  assert.ok(c.state().bitrate >= 2500000, "la montée Auto reste possible");
  assert.strictEqual(c.state().decodeCeiling, 16000000, "aucun plafond décodeur fictif");
  // Une file réellement soutenue (>= 1,2 s, seuil de la page) baisse toujours.
  const c2 = A.createController({ decodeCongestionPersistMs: 1200 });
  const overload = { ...stable, decodeQueueSize: 7, framesDropped: 0 };
  assert.strictEqual(c2.sample(overload, 0).changed, false);
  assert.strictEqual(c2.sample(overload, 500).changed, false);
  assert.strictEqual(c2.sample(overload, 1000).changed, false);
  const drop = c2.sample(overload, 1500);
  assert.strictEqual(drop.changed, true);
  assert.strictEqual(drop.direction, "down");
}

function testMonteeAutoRapideSansBaissePrealable() {
  // Avant toute baisse, l'horloge CUBIC part du début de session : Auto ne
  // doit plus rester bloqué à +5 %/s (~29 s pour High).
  const c = A.createController();
  const ups = feedMany(c, stable, 0, 15000, 500);
  const firstHigh = ups.find((u) => u.effective === "high");
  assert.ok(firstHigh, "passe en High : " + JSON.stringify(ups));
  assert.ok(firstHigh.t <= 8000, "High atteint rapidement: " + JSON.stringify(firstHigh));
  assert.strictEqual(ups[0].bitrate, 2675000, "première hausse ~7 % après 1 s stable");
  assert.strictEqual(c.state().bitrate, 16000000, "plafond atteint en <= 15 s");
  // Le reset rebascule l'horloge de montée.
  c.reset();
  const again = feedMany(c, stable, 0, 15000, 500);
  assert.ok(again.some((u) => u.effective === "high"));
}

function testReset() {
  const c = A.createController();
  c.sample(congested, 0);
  c.sample(congested, 2000);
  assert.notStrictEqual(c.state().bitrate, 2500000);
  const s = c.reset();
  assert.strictEqual(s.bitrate, 2500000);
  assert.strictEqual(s.effective, "medium");
  assert.strictEqual(s.changes.length, 0);
  assert.strictEqual(s.samples, 0);
}

function testPicSevereBaisseRapideEtPrudence() {
  // RTT sévère (>= 800 ms) : baisse ×0,5 après 0,4 s (au lieu de 2 s), puis
  // aucune remontée pendant la période de prudence (6 s).
  const c = A.createController();
  const ups = feedMany(c, stable, 0, 12000, 500);
  assert.strictEqual(c.state().bitrate, 16000000, "montée initiale à 16 Mbit/s");
  assert.ok(ups.length > 0);
  const t0 = 13000;
  const severe = { ...stable, rttMs: 900 };
  assert.strictEqual(c.sample(severe, t0).changed, false);
  assert.strictEqual(c.sample(severe, t0 + 250).changed, false, "pas de baisse avant 0,4 s");
  const r = c.sample(severe, t0 + 500);
  assert.strictEqual(r.changed, true);
  assert.strictEqual(r.direction, "down");
  assert.strictEqual(r.bitrate, 8000000, "baisse franche ×0,5");
  assert.ok(r.reasons.includes("rtt"));
  // stable prolongé : aucune hausse tant que la prudence est active.
  const between = feedMany(c, stable, t0 + 1000, t0 + 6000, 500);
  assert.deepStrictEqual(between, [], "remontée bloquée pendant 6 s après un pic grave");
  const up = c.sample(stable, t0 + 6500);
  assert.strictEqual(up.changed, true);
  assert.strictEqual(up.direction, "up");
}

function testPicIsoleMemoriseUneSeuleBaisse() {
  // Un gel vu sur un seul échantillon (RTT 1000 puis stable) déclenche quand
  // même la baisse après 0,4 s, une seule fois, sans plafond décodeur.
  const c = A.createController({ severeHoldMs: 2000 });
  c.sample(stable, 0);
  const r0 = c.sample({ ...stable, rttMs: 1000 }, 1000);
  assert.strictEqual(r0.changed, false);
  assert.strictEqual(c.sample(stable, 1250).changed, false, "persistance sévère pas encore atteinte");
  const down = c.sample(stable, 1500);
  assert.strictEqual(down.changed, true);
  assert.strictEqual(down.direction, "down");
  assert.strictEqual(down.bitrate, Math.floor(2500000 * 0.5));
  assert.strictEqual(c.state().decodeCeiling, 16000000, "pas de plafond décodeur");
  for (let t = 1750; t <= 5000; t += 250) {
    const r = c.sample(stable, t);
    assert.notStrictEqual(r.direction, "down", "une seule baisse pour le même pic t=" + t);
  }
  assert.ok(c.state().bitrate < 2500000, "le débit reste baissé");
}

function testGelEtPertesServeur() {
  // Gel de réception vidéo (stallMs) : raison "gel", baisse sévère rapide.
  const stall = { ...stable, stallMs: 900 };
  assert.ok(A.congestionReasons(stall, 2500000, A.DEFAULT_CONFIG).includes("gel"));
  const c = A.createController();
  c.sample(stall, 0);
  const drop = c.sample(stall, 500);
  assert.strictEqual(drop.changed, true);
  assert.strictEqual(drop.direction, "down");
  assert.strictEqual(drop.bitrate, 1250000);
  assert.ok(drop.reasons.includes("gel"));

  // Pression sans durée mesurée (ancien champ seul) : pas de congestion.
  assert.deepStrictEqual(
    A.congestionReasons({ ...stable, serverPressure: 1 }, 2500000, A.DEFAULT_CONFIG),
    [],
    "pression serveur sans durée = pas de congestion"
  );
  // Le serveur jette des deltas (file en retard) : baisse modérée ×0,75
  // rapide, sans toucher au plafond décodeur, et plafond de débit mémorisé.
  const sdrop = { ...stable, serverDropped: 3, serverPressure: 1 };
  assert.ok(A.congestionReasons(sdrop, 2500000, A.DEFAULT_CONFIG).includes("serveur"));
  const c2 = A.createController({ severeHoldMs: 2000 });
  c2.sample(sdrop, 0);
  assert.strictEqual(c2.sample(sdrop, 250).changed, false);
  const d2 = c2.sample(sdrop, 500);
  assert.strictEqual(d2.changed, true);
  assert.strictEqual(d2.direction, "down");
  assert.strictEqual(d2.bitrate, Math.floor(2500000 * 0.75));
  assert.strictEqual(c2.state().decodeCeiling, 16000000);
  assert.strictEqual(c2.state().rateCeiling, Math.floor(2500000 * 0.75));
  // Un drop isolé (une seule mesure) reste mémorisé et ne baisse qu'une fois.
  const c3 = A.createController();
  c3.sample({ ...stable, serverDropped: 2 }, 0);
  assert.strictEqual(c3.sample(stable, 250).changed, false);
  const d3 = c3.sample(stable, 500);
  assert.strictEqual(d3.changed, true);
  assert.strictEqual(d3.direction, "down");
  assert.ok(d3.reasons.includes("serveur"));
  for (let t = 750; t <= 5000; t += 250) {
    const rr = c3.sample(stable, t);
    assert.notStrictEqual(rr.direction, "down", "un drop serveur = une baisse t=" + t);
  }
}

function testDemarrageIgnoreCadence() {
  // Gel/jitter de chargement du jeu (première image, marqueur startup) :
  // aucune baisse, la montée Auto continue normalement.
  const c = A.createController();
  const load = { ...stable, stallMs: 1200, jitter: 0.4, startup: true };
  const changes = feedMany(c, load, 0, 6000, 250);
  assert.deepStrictEqual(
    changes.filter((x) => x.direction === "down"),
    [],
    "gel/jitter de démarrage ignorés"
  );
  assert.ok(c.state().bitrate > 2500000, "la montée continue pendant le démarrage");
  // Un vrai RTT réseau dégradé reste traité même pendant le démarrage.
  const c2 = A.createController();
  c2.sample({ ...stable, rttMs: 900, startup: true }, 0);
  assert.strictEqual(c2.sample({ ...stable, rttMs: 900, startup: true }, 250).changed, false);
  const down = c2.sample({ ...stable, rttMs: 900, startup: true }, 500);
  assert.strictEqual(down.changed, true, "RTT sévère toujours traité");
  assert.strictEqual(down.direction, "down");
  assert.ok(down.reasons.includes("rtt"));
}

testDefaults();
testHysteresisBaisse();
testPlancher();
testRecuperationCubicEtPlafond();
testRaisonsEtSeuils();
testJitterBufferIntervalle();
testDebitDispoIgnore();
testDecodeurFileEtPlafond();
testDecodeurDropIsoleMemorise();
testPicQueueIsoleNeBaissePas();
testMonteeAutoRapideSansBaissePrealable();
testReset();
testPicSevereBaisseRapideEtPrudence();
testPicIsoleMemoriseUneSeuleBaisse();
testGelEtPertesServeur();
testDemarrageIgnoreCadence();

function testPressionEtSaccadesTelemetrieIgnoree() {
  // Pression de file et trous de présentation restent des télémétries : test
  // réel sur tunnel 18h — hoquets ~100 ms à 8 Mbit/s (16 Ko/trame) alors que
  // le client direct local était fluide (<25 ms max) = gigue du tunnel, pas
  // la bande passante. Baisser le débit n'apportait rien et bloquait Auto en
  // Haute/Moyenne ; seule la vraie perte serveur (`serverDropped`) baisse.
  const pressure = { ...stable, serverPressure: 1, serverPressureMs: 400 };
  assert.deepStrictEqual(
    A.congestionReasons(pressure, 16000000, A.DEFAULT_CONFIG),
    [],
    "pression serveur ignorée"
  );
  assert.deepStrictEqual(
    A.congestionReasons(
      { ...stable, stutterMaxMs: 180, stutterAgeMs: 170, stutterCount: 2 },
      16000000,
      A.DEFAULT_CONFIG
    ),
    [],
    "trous de présentation ignorés"
  );
  const c = A.createController();
  const sat = { ...pressure, throughputBps: 12000000 };
  const boot = feedMany(c, sat, 0, 30000, 500);
  assert.deepStrictEqual(boot.filter((x) => x.direction === "down"), []);
  assert.strictEqual(c.state().bitrate, 16000000, "Auto atteint 16 Mbit/s");
  assert.strictEqual(c.state().effective, "veryhigh");
  assert.ok(!c.state().lastReasons.includes("pression"));
  assert.ok(!c.state().lastReasons.includes("saccades"));
}

function testSyncBitrateRecaleSansCascade() {
  // Changement de réglage serveur (ex. mangohud) : la page reçoit un
  // message quality avec le débit serveur et doit recaler son contrôleur
  // au lieu de rester figée sur 16 Mbit/s pendant que l'encodeur est à 2,5.
  const c = A.createController();
  feedMany(c, stable, 0, 30000, 500);
  assert.strictEqual(c.state().bitrate, 16000000);
  c.syncBitrate(2500000);
  assert.strictEqual(c.state().bitrate, 2500000);
  assert.strictEqual(c.state().effective, "medium");
  // La remontée Auto repart normalement derrière.
  const up = feedMany(c, stable, 30250, 50000, 500);
  assert.strictEqual(c.state().bitrate, 16000000);
  assert.ok(up.some((x) => x.direction === "up"));
  // Valeurs hors bornes/ineptes ignorées.
  c.syncBitrate(NaN);
  c.syncBitrate(0);
  assert.strictEqual(c.state().bitrate, 16000000);
  c.syncBitrate(999000000);
  assert.strictEqual(c.state().bitrate, 16000000);
}

function testPertesServeurReellesPlafonnentEtResondentLentement() {
  // Vraie perte serveur (trames jetées par la purge de file) : baisse
  // modérée ×0,75 vers le débit livré, plafond mémorisé ; la remontée ne
  // repart qu'au re-sondage lent (+5 %/min), pas 6 s après (sinon boucle
  // saturation → baisse → saturation à chaque scène en mouvement).
  const c = A.createController();
  c.sample(stable, 0);
  assert.strictEqual(c.sample({ ...stable, serverDropped: 2 }, 1000).changed, false);
  const drop = c.sample({ ...stable, serverDropped: 2 }, 1500);
  assert.strictEqual(drop.changed, true);
  assert.strictEqual(drop.direction, "down");
  assert.strictEqual(drop.bitrate, Math.floor(2500000 * 0.75));
  assert.ok(drop.reasons.includes("serveur"));
  assert.strictEqual(c.state().rateCeiling, drop.bitrate);
  // Après prudence (6 s) et stabilité : aucune remontée avant le re-sondage.
  const ups = feedMany(c, stable, 2000, 60000, 500).filter((x) => x.direction === "up");
  assert.deepStrictEqual(ups, [], "plafond tenu pendant 60 s");
  assert.strictEqual(c.state().bitrate, drop.bitrate);
  // Re-sondage : le plafond monte de 5 %, puis le débit suit.
  const relaxed = feedMany(c, stable, 61000, 64000, 500).filter((x) => x.direction === "up");
  assert.ok(relaxed.length > 0, "re-sondage +5 % après 60 s");
  assert.ok(c.state().rateCeiling > drop.bitrate);
  assert.ok(c.state().bitrate <= c.state().rateCeiling);

  // À 16 Mbit/s sur tunnel livrant ~13 Mbit/s : la baisse vise le débit
  // livré ×0,9 et le plafond s'y tient (pas de 16→8→16 en boucle).
  const c2 = A.createController();
  feedMany(c2, { ...stable, throughputBps: 13000000 }, 0, 12000, 500);
  assert.strictEqual(c2.state().bitrate, 16000000);
  const sd = { ...stable, serverDropped: 2, throughputBps: 13000000 };
  c2.sample(sd, 13000);
  const d2 = c2.sample(sd, 13500);
  assert.strictEqual(d2.changed, true);
  assert.strictEqual(d2.bitrate, Math.floor(13000000 * 0.9));
  assert.strictEqual(c2.state().rateCeiling, d2.bitrate);
  const ups2 = feedMany(
    c2,
    { ...stable, throughputBps: 13000000 },
    14000,
    60000,
    500
  ).filter((x) => x.direction === "up");
  assert.deepStrictEqual(ups2, [], "aucune remontée vers 16 Mbit/s avant re-sondage");
}

testPressionEtSaccadesTelemetrieIgnoree();
testSyncBitrateRecaleSansCascade();
testPertesServeurReellesPlafonnentEtResondentLentement();
testAbandonIsoleDemarrageIgnore();
testPlafondAppareilLoopLag();
testSyncBitrateRespectePlafond();
console.log("adaptive_controller_test: OK");
