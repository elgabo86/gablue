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
  assert.strictEqual(s.maxBitrate, 12000000);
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
  assert.strictEqual(c.state().bitrate, 12000000, "plafond max atteint");
  assert.strictEqual(c.state().effective, "veryhigh");
  assert.ok(ups.every((u) => u.bitrate <= 12000000), "jamais au-dessus du cran max");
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
  assert.strictEqual(c.state().bitrate, 12000000, "la montée continue jusqu'au plafond");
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
  // Un reset libère le plafond.
  c.reset();
  assert.strictEqual(c.state().decodeCeiling, 12000000);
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
  assert.strictEqual(c.state().decodeCeiling, 12000000);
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
  assert.strictEqual(c.state().decodeCeiling, 12000000, "aucun plafond décodeur fictif");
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
  assert.strictEqual(c.state().bitrate, 12000000, "plafond atteint en <= 15 s");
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
  assert.strictEqual(c.state().bitrate, 12000000, "montée initiale à 12 Mbit/s");
  assert.ok(ups.length > 0);
  const t0 = 13000;
  const severe = { ...stable, rttMs: 900 };
  assert.strictEqual(c.sample(severe, t0).changed, false);
  assert.strictEqual(c.sample(severe, t0 + 250).changed, false, "pas de baisse avant 0,4 s");
  const r = c.sample(severe, t0 + 500);
  assert.strictEqual(r.changed, true);
  assert.strictEqual(r.direction, "down");
  assert.strictEqual(r.bitrate, 6000000, "baisse franche ×0,5");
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
  assert.strictEqual(c.state().decodeCeiling, 12000000, "pas de plafond décodeur");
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

  // La seule pression de fenêtre (ex. image clé en vol) n'est pas une
  // congestion : aucune baisse sans perte réelle.
  assert.deepStrictEqual(
    A.congestionReasons({ ...stable, serverPressure: 1 }, 2500000, A.DEFAULT_CONFIG),
    [],
    "pression serveur sans perte = pas de congestion"
  );
  // Le serveur jette des deltas (file en retard) : baisse ×0,5 rapide, sans
  // toucher au plafond décodeur.
  const sdrop = { ...stable, serverDropped: 3, serverPressure: 1 };
  assert.ok(A.congestionReasons(sdrop, 2500000, A.DEFAULT_CONFIG).includes("serveur"));
  const c2 = A.createController({ severeHoldMs: 2000 });
  c2.sample(sdrop, 0);
  assert.strictEqual(c2.sample(sdrop, 250).changed, false);
  const d2 = c2.sample(sdrop, 500);
  assert.strictEqual(d2.changed, true);
  assert.strictEqual(d2.direction, "down");
  assert.strictEqual(d2.bitrate, 1250000);
  assert.strictEqual(c2.state().decodeCeiling, 12000000);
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

function testPressionSoutenueConvergeSansPurge() {
  // Tunnel saturé : Auto monté à 12 Mbit/s alors que le lien livre ~8 Mbit/s.
  // La pression continue (serverPressureMs) baisse vite vers 0,9 × débit reçu,
  // sans plafond décodeur ni période de prudence sévère.
  const c = A.createController();
  feedMany(c, stable, 0, 12000, 500);
  assert.strictEqual(c.state().bitrate, 12000000);
  const sat = {
    ...stable,
    throughputBps: 8000000,
    serverPressure: 1,
    serverPressureMs: 0,
  };
  // Première alerte (< 100 ms) : aucune baisse, la montée est gelée.
  const early = c.sample(sat, 12500);
  assert.strictEqual(early.changed, false);
  // 100 ms de pression continue : baisse vers 0,85 × 8 Mbit/s = 6,8 Mbit/s.
  const r = c.sample({ ...sat, serverPressureMs: 100 }, 12750);
  assert.strictEqual(r.changed, true);
  assert.strictEqual(r.direction, "down");
  assert.strictEqual(r.bitrate, 6800000);
  assert.ok(r.reasons.includes("pression"));
  assert.strictEqual(c.state().decodeCeiling, 12000000);
  assert.strictEqual(c.state().pressureCeiling, 6800000);
  // Stabilité : aucune remontée ni changement de débit après la baisse
  // (chaque commande bitrate produit une rafale transitoire côté encodeur).
  assert.strictEqual(
    feedMany(c, stable, 13000, 22000, 250).length,
    0,
    "débit stable après la baisse de pression"
  );
  assert.strictEqual(c.state().bitrate, 6800000, "plafond pression respecté");
  assert.strictEqual(c.state().effective, "high");
  // Re-sondage très prudent : +3 % après 60 s stables (12750 + 60000 = 72750).
  const relax = c.sample(stable, 72750);
  assert.strictEqual(relax.changed, true, "re-sondage après 60 s");
  assert.strictEqual(relax.bitrate, 7004000);
}

function testPressionUneSeuleBaisseParEpisode() {
  // La file met du temps à se vider : une fois la baisse appliquée, la
  // pression encore signalée ne doit pas déclencher de baisse en cascade.
  const c = A.createController();
  feedMany(c, stable, 0, 12000, 500);
  assert.strictEqual(c.state().bitrate, 12000000);
  const sat = {
    ...stable,
    throughputBps: 8000000,
    serverPressure: 1,
    serverPressureMs: 200,
  };
  const first = c.sample(sat, 12500);
  assert.strictEqual(first.changed, true);
  assert.strictEqual(first.bitrate, 6800000);
  assert.strictEqual(c.state().pressureConsumed, true);
  // Pression soutenue < 2 s : aucune nouvelle baisse (ni remontée).
  const changes = feedMany(c, sat, 12750, 14000, 250);
  assert.deepStrictEqual(changes, [], "pas de cascade pendant l'épisode");
  assert.strictEqual(c.state().bitrate, 6800000);
  // Pression levée >= 1,5 s : réarmement.
  feedMany(c, stable, 15750, 17500, 250);
  assert.strictEqual(c.state().pressureConsumed, false);
  // Nouvel épisode réel (capacité tombée à 4 Mbit/s) : peut baisser.
  const second = c.sample(
    { ...stable, throughputBps: 4000000, serverPressure: 1, serverPressureMs: 200 },
    17750
  );
  assert.strictEqual(second.changed, true);
  assert.strictEqual(second.direction, "down");
  assert.strictEqual(second.bitrate, 3400000);
}

function testPressionRetrySiSature() {
  // Si la pression persiste après la baisse (cible encore au-dessus de la
  // capacité réelle), une nouvelle baisse est autorisée après 2 s au lieu de
  // rester bloqué avec une file qui stagne à 100–300 ms.
  const c = A.createController();
  feedMany(c, stable, 0, 12000, 500);
  const sat = {
    ...stable,
    throughputBps: 8000000,
    serverPressure: 1,
    serverPressureMs: 200,
  };
  const first = c.sample(sat, 12500);
  assert.strictEqual(first.changed, true);
  assert.strictEqual(first.bitrate, 6800000);
  // Avant 2 s : aucune nouvelle baisse.
  assert.deepStrictEqual(
    feedMany(c, { ...sat, throughputBps: 9300000 }, 12750, 14250, 250),
    []
  );
  // Après 2 s de pression continue : baisse suivante (×0,85 du débit courant).
  const retry = c.sample(sat, 14500);
  assert.strictEqual(retry.changed, true);
  assert.strictEqual(retry.direction, "down");
  assert.strictEqual(retry.bitrate, Math.floor(6800000 * 0.85));
}

function testPressionCourteIgnoree() {
  // Pression très brève (image clé en vol) : jamais de congestion ni de baisse.
  const c = A.createController();
  const brief = { ...stable, serverPressure: 1, serverPressureMs: 20 };
  assert.strictEqual(c.sample(brief, 0).changed, false);
  const plain = { ...stable };
  assert.strictEqual(c.sample(plain, 250).changed, false);
  assert.ok(!c.state().lastReasons.includes("pression"));
  assert.strictEqual(c.state().lastPressureAt, 0);
  // Gigue tunnel de 80 ms (< 100 ms) : ignorée elle aussi.
  const cj = A.createController();
  const jitter = { ...stable, serverPressure: 1, serverPressureMs: 80 };
  assert.strictEqual(cj.sample(jitter, 0).changed, false);
  assert.ok(!cj.state().lastReasons.includes("pression"));
  // Pression pendant le démarrage du jeu (rafale/acquittements irréguliers) :
  // ignorée, aucune chute au plancher.
  const c2 = A.createController();
  const boot = {
    ...stable,
    throughputBps: 300000,
    serverPressure: 1,
    serverPressureMs: 400,
    startup: true,
  };
  const changes = feedMany(c2, boot, 0, 3000, 250);
  assert.deepStrictEqual(changes.filter((x) => x.direction === "down"), []);
  assert.strictEqual(c2.state().lastPressureAt, null);
}

function testPressionBaisseMalgréMontéeRécente() {
  // Une montée vient d'avoir lieu (dernier changement < 1 s) : la pression
  // doit quand même pouvoir baisser tout de suite (cooldown 250 ms), sinon
  // la file serveur vieillit jusqu'à 300 ms et purge des trames.
  const c = A.createController();
  c.sample(stable, 0);
  const up = c.sample(stable, 1000);
  assert.strictEqual(up.changed, true);
  assert.strictEqual(up.direction, "up");
  const sat = {
    ...stable,
    throughputBps: 7000000,
    serverPressure: 1,
    serverPressureMs: 200,
  };
  const down = c.sample(sat, 1300);
  assert.strictEqual(down.changed, true);
  assert.strictEqual(down.direction, "down");
  assert.ok(down.bitrate <= Math.floor(7000000 * 0.85) + 1);
}

function testPressionCourteGeleMonteeSansBaisser() {
  // Pression de file < 100 ms (55-99 ms, gigue tunnel ou approche de la
  // capacité) : gèle la montée Auto (aucune image clé IDR) mais ne baisse
  // jamais le débit, même soutenue plusieurs secondes.
  const c = A.createController();
  feedMany(c, stable, 0, 3000, 500);
  const b0 = c.state().bitrate;
  assert.ok(b0 > 2500000);
  const mild = { ...stable, serverPressure: 1, serverPressureMs: 60 };
  const changes = feedMany(c, mild, 3500, 6000, 250);
  assert.deepStrictEqual(changes, [], "pression < 100 ms : ni baisse ni hausse");
  assert.strictEqual(c.state().bitrate, b0);
  assert.ok(!c.state().lastReasons.includes("pression"));
  // Pression levée : la montée reprend après ~1 s stable.
  const up = feedMany(c, stable, 6250, 9000, 250);
  assert.ok(up.some((x) => x.direction === "up"), "la montée reprend après la pression");
}

function testPressionDemarrageGeleSansBaisser() {
  // Pendant les 7 s de démarrage, la pression gèle la montée (Auto ne file
  // plus à 16 Mbit/s avant que la partie commence) mais ne baisse pas le
  // débit et ne démarre pas d'horloge de persistance.
  const c = A.createController();
  const boot = {
    ...stable,
    serverPressure: 1,
    serverPressureMs: 400,
    startup: true,
    throughputBps: 300000,
  };
  const changes = feedMany(c, boot, 0, 3000, 250);
  assert.deepStrictEqual(changes.filter((x) => x.direction === "down"), []);
  assert.strictEqual(c.state().bitrate, 2500000, "montée gelée pendant la pression de démarrage");
  assert.ok(!c.state().lastReasons.includes("pression"));
  assert.strictEqual(c.state().pressureSince, null);
}

testPressionSoutenueConvergeSansPurge();
testPressionUneSeuleBaisseParEpisode();
testPressionRetrySiSature();
testPressionCourteIgnoree();
testPressionBaisseMalgréMontéeRécente();
testPressionCourteGeleMonteeSansBaisser();
testPressionDemarrageGeleSansBaisser();
console.log("adaptive_controller_test: OK");
