/* Contrôleur de qualité adaptative Gshine (TK-17), inspiré RTT/MACCA de Sunshine.
 *
 * Module autonome (navigateur + tests Node) : échantillonne des métriques
 * réseau/lecture et ajuste un débit cible entre un plancher et un plafond,
 * avec hystérésis :
 * - baisse ×0,7 après ~2 s de congestion persistante (pertes, RTT, jitter,
 *   délai du jitter buffer — pas le débit disponible estimé côté récepteur) ;
 * - baisse ×0,5 après ~1 s de surcharge du décodeur WS (decodeQueueSize ou
 *   framesDropped), avec mémorisation d'un plafond sous le cran saturé ;
 * - hausse progressive (type CUBIC) après ~1 s stable, plafonnée par ce
 *   plafond décodeur ;
 * - au plus un changement par seconde ; borné [plancher, plafond].
 */
(function (root, factory) {
  if (typeof module === "object" && module.exports) {
    module.exports = factory();
  } else {
    root.GshineAdaptive = factory();
  }
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  const QUALITY_SCALES = { low: 0.5, medium: 0.75, high: 1.0, veryhigh: 1.0 };
  const QUALITY_BITRATES = {
    low: 800000,
    medium: 2500000,
    high: 12000000,
    veryhigh: 16000000,
  };
  const DEFAULT_CONFIG = {
    floorBitrate: 400000,
    // Même plafond que le cran fixe « Très haute » (16 Mbit/s) : en manuel
    // Très haute tient très bien sur tunnel, Auto doit pouvoir l'atteindre et
    // y rester (constat 26/12 sur Mario Kart : 16 Mbit/s fixe sans saccade).
    maxBitrate: QUALITY_BITRATES.veryhigh,
    startBitrate: QUALITY_BITRATES.medium,
    decreaseFactor: 0.7,
    minChangeIntervalMs: 1000,
    congestionPersistMs: 2000,
    stableRecoverMs: 1000,
    lossThreshold: 0.04,
    rttThresholdMs: 250,
    jitterThreshold: 0.05,
    jitterBufferThresholdMs: 180,
    // Décodage (WS+WebCodecs) : file du VideoDecoder ou trames abandonnées.
    decodeQueueThreshold: 4,
    framesDroppedThreshold: 0,
    decodeCongestionPersistMs: 1000,
    // Un abandon isolé (resync après file haute soutenue) reste mémorisé
    // quelques secondes pour que l'Auto baisse au lieu de remonter à 12 Mbit/s
    // entre deux resyncs espacés.
    decodeDropWindowMs: 4000,
    decodeDecreaseFactor: 0.5,
    // Re-sondage du plafond décodeur par paliers (1 min par cran) : un
    // incident ponctuel (resync au chargement) ne doit pas bloquer Auto sous
    // Medium pour toute la session (vécu 26/12 : decodeCeiling = 1 399 999
    // posé 2 s après la connexion, seuil Medium à 1 400 000, plus jamais
    // remonté). Une simple croissance +3 %/min mettait ~48 min à repasser
    // Medium et ne retentait jamais High.
    decodeCeilingRelaxMs: 60000,
    // Plafond « appareil » : retard moyen du timer adaptatif (thread principal
    // saturé, mesuré par la page sur les 250 ms) en Très haute pendant
    // plusieurs secondes → Auto plafonne à High (11 999 999, max du cran
    // High [6 M, 12 M[). Les PC, dont le
    // thread principal ne dérive pas, ne sont jamais concernés. Re-sondage
    // très lent (5 min) pour retenter Très haute si l'appareil se libère.
    deviceLoopLagMs: 30,
    deviceLagWindowSamples: 12,
    deviceLagPersistMs: 2000,
    deviceCeilingRelaxMs: 300000,
    deviceCeilingRelaxStep: 0.03,
    // Indices de congestion franche (ralentissement réseau, gel vidéo, pertes
    // ou ralentissement signalés par le serveur) : baisse rapide et franche
    // (×0,5 après 0,4 s) puis prudence avant de remonter, au lieu d'attendre
    // 2 s de congestion continue (déjà trop tard : le son a sauté).
    severeRttThresholdMs: 800,
    severeJitterThreshold: 0.25,
    severeStallMs: 800,
    severePersistMs: 400,
    severeDecreaseFactor: 0.5,
    // Vraie perte serveur (file vidéo en retard purgée) : baisse plus douce
    // que les pics sévères et plafond mémorisé sous le débit qui a saturé.
    // Sans ce plafond, Auto refaisait 16 → 8 → 16 en boucle à chaque scène
    // en mouvement (chaque baisse force un IDR et chaque remontée resature le
    // tunnel) : ~12 Mbit/s tient avec de la marge pour les images clés. Le
    // plafond est re-sondé très lentement (+5 %/min) pour suivre le réseau.
    serverDropFactor: 0.75,
    serverDropTargetFactor: 0.9,
    serverCeilingRelaxMs: 60000,
    serverCeilingRelaxStep: 0.03,
    severeSpikeWindowMs: 3000,
    severeHoldMs: 6000,
    // Gel de réception vidéo (aucune trame reçue) : signe de congestion.
    stallThresholdMs: 500,
    // Pertes/ralentissement signalés par le serveur (fenêtre en vol pleine) :
    // mémorisés le temps que la baisse puisse s'appliquer.
    serverDropWindowMs: 2000,
    cubicGainMin: 0.05,
    cubicGainMax: 0.25,
    cubicGainK: 0.02,
    cubicGainPower: 1.5,
    cubicMinStep: 50000,
  };

  const MEDIUM_THRESHOLD = 1400000;
  const HIGH_THRESHOLD = 6000000;
  const VERYHIGH_THRESHOLD = 12000000;

  function autoQualityForBitrate(bitrate) {
    const b = Number(bitrate) || 0;
    if (b >= VERYHIGH_THRESHOLD) return "veryhigh";
    if (b >= HIGH_THRESHOLD) return "high";
    if (b >= MEDIUM_THRESHOLD) return "medium";
    return "low";
  }

  function scaleForBitrate(bitrate) {
    return QUALITY_SCALES[autoQualityForBitrate(bitrate)];
  }

  // Relève le plafond décodeur d'un cran pour re-sonder : depuis Low
  // (plafond sous Medium) → max Medium (5 999 999), depuis Medium (sous
  // High) → max High (11 999 999), puis maxBitrate (Très haute). Borné par
  // le plafond de la session (12 Mbit/s en accès distant).
  function retryDecodeCeiling(ceiling, maxBitrate) {
    if (ceiling < MEDIUM_THRESHOLD) {
      return Math.min(maxBitrate, HIGH_THRESHOLD - 1);
    }
    if (ceiling < HIGH_THRESHOLD) {
      return Math.min(maxBitrate, VERYHIGH_THRESHOLD - 1);
    }
    return maxBitrate;
  }

  function formatBitrate(bitrate) {
    const b = Math.max(0, Number(bitrate) || 0);
    if (b >= 1000000) {
      return (b / 1000000).toFixed(1).replace(".", ",") + " Mbit/s";
    }
    return Math.round(b / 1000) + " kbit/s";
  }

  function congestionReasons(metrics, bitrate, cfg) {
    const m = metrics || {};
    const reasons = [];
    const loss = Number(m.lossRate);
    if (Number.isFinite(loss) && loss > cfg.lossThreshold) reasons.push("pertes");
    const rtt = Number(m.rttMs);
    if (Number.isFinite(rtt) && rtt > cfg.rttThresholdMs) reasons.push("rtt");
    const jitter = Number(m.jitter);
    if (Number.isFinite(jitter) && jitter > cfg.jitterThreshold) reasons.push("jitter");
    const jb = Number(m.jitterBufferMs);
    if (Number.isFinite(jb) && jb > cfg.jitterBufferThresholdMs) reasons.push("jitter_buffer");
    // Le décodeur ne suit pas la cadence d'envoi (WS+WebCodecs) : la file
    // grossit ou le client abandonne des trames pour rester sur l'image
    // récente. Ce n'est pas un symptôme réseau mais il faut baisser
    // débit/échelle pour alléger le décodage.
    const dq = Number(m.decodeQueueSize);
    const fd = Number(m.framesDropped);
    if (
      (Number.isFinite(dq) && dq > cfg.decodeQueueThreshold) ||
      (Number.isFinite(fd) && fd > cfg.framesDroppedThreshold)
    ) {
      reasons.push("decodeur");
    }
    // Gel de réception vidéo (plus aucune trame reçue alors que le flux est
    // actif) : réseau bloqué ou serveur en attente d'image clé.
    const stall = Number(m.stallMs);
    if (Number.isFinite(stall) && stall > cfg.stallThresholdMs) reasons.push("gel");
    // Le serveur a jeté des deltas (file en retard) : le lien ne tient pas le
    // débit demandé. La simple pression de fenêtre (`serverPressure`) n'est
    // pas une congestion : une image clé plus grosse que la fenêtre la
    // provoque brièvement sans perte ; ne compter que les pertes réelles
    // évite de baisser la qualité à chaque keyframe.
    const sdrop = Number(m.serverDropped);
    if (Number.isFinite(sdrop) && sdrop > 0) reasons.push("serveur");
    // La pression de file (`serverPressure`/`serverPressureMs`) et les trous
    // de présentation avec âge (`stutterCount/stutterMaxMs/stutterAgeMs`)
    // restent des télémétries (journal STUTTER) : test réel 18h sur tunnel
    // Cloudflare — même à 8 Mbit/s sur flux à 16 Ko/trame, les hoquets de
    // ~100 ms (âge ≈ trou) persistaient alors qu'un client direct local sur
    // le même flux n'avait aucun trou >60 ms : c'est la gigue du tunnel, pas
    // la bande passante ; baisser le débit n'apportait rien et bloquait Auto
    // en Haute/Moyenne (retour utilisateur). Seules les vraies pertes
    // serveur (`serverDropped`, purge de file) pilotent encore la baisse.
    // `availableIncomingBitrate` n'est pas utilisé : selon le navigateur il
    // reflète le débit réellement reçu (qui chute sur une scène calme/statique
    // ou pendant un chargement) plutôt que la capacité du lien. Le prendre pour
    // une congestion faisait cascader le débit jusqu'au plancher (400 kbit/s,
    // image très floue) sans perte ni latence. Les vrais symptômes réseau
    // restent couverts par pertes/RTT/jitter/jitter buffer.
    return reasons;
  }

  // Délai du jitter buffer sur le dernier intervalle d'échantillonnage.
  // jitterBufferDelay/jitterBufferEmittedCount sont cumulés sur la session :
  // leur quotient est une moyenne qui reste haute longtemps après un pic et
  // déclenche des baisses de qualité en boucle. On calcule plutôt le delta
  // entre deux échantillons (repli sur la moyenne si le delta est indisponible).
  function intervalJitterBufferMs(prev, video) {
    if (!video) return null;
    const emitted = Number(video.jitterBufferEmittedCount) || 0;
    const delay = Number(video.jitterBufferDelay);
    if (!Number.isFinite(delay) || emitted <= 0) return null;
    if (
      prev &&
      Number.isFinite(prev.jitterBufferDelay) &&
      Number.isFinite(prev.jitterBufferEmittedCount) &&
      emitted > prev.jitterBufferEmittedCount
    ) {
      const dd = delay - prev.jitterBufferDelay;
      const de = emitted - prev.jitterBufferEmittedCount;
      if (dd >= 0 && de > 0) return (dd / de) * 1000;
    }
    return (delay / emitted) * 1000;
  }

  function createController(options, onChange) {
    if (typeof options === "function") {
      onChange = options;
      options = {};
    }
    const cfg = Object.assign({}, DEFAULT_CONFIG, options || {});
    const state = {
      bitrate: cfg.startBitrate,
      effective: autoQualityForBitrate(cfg.startBitrate),
      lastChangeAt: -Infinity,
      congestionSince: null,
      goodSince: null,
      lastDecreaseAt: null,
      startedAt: null,
      samples: 0,
      lastMetrics: null,
      lastReasons: [],
      lastDirection: null,
      changes: [],
      decodeCeiling: cfg.maxBitrate,
      decodeCeilingRelaxAt: 0,
      rateCeiling: cfg.maxBitrate,
      rateCeilingRelaxAt: 0,
      deviceCeiling: cfg.maxBitrate,
      deviceCeilingRelaxAt: 0,
      deviceLagSince: null,
      loopLagSamples: [],
      lastDecodeDropAt: null,
      severeSince: null,
      lastSevereSpikeAt: null,
      lastServerDropAt: null,
      holdUntil: 0,
    };

    function ceilingBelowEffective(effective) {
      if (effective === "veryhigh") return VERYHIGH_THRESHOLD - 1;
      if (effective === "high") return HIGH_THRESHOLD - 1;
      if (effective === "medium") return MEDIUM_THRESHOLD - 1;
      return null;
    }

    function snapshot() {
      return {
        bitrate: state.bitrate,
        effective: state.effective,
        scale: QUALITY_SCALES[state.effective],
        floorBitrate: cfg.floorBitrate,
        maxBitrate: cfg.maxBitrate,
        decodeCeiling: state.decodeCeiling,
        decodeCeilingRelaxAt: state.decodeCeilingRelaxAt,
        rateCeiling: state.rateCeiling,
        rateCeilingRelaxAt: state.rateCeilingRelaxAt,
        deviceCeiling: state.deviceCeiling,
        deviceCeilingRelaxAt: state.deviceCeilingRelaxAt,
        deviceLagSince: state.deviceLagSince,
        loopLagAvg: state.loopLagSamples.length
          ? state.loopLagSamples.reduce((a, b) => a + b, 0) /
            state.loopLagSamples.length
          : null,
        lastDecodeDropAt: state.lastDecodeDropAt,
        severeSince: state.severeSince,
        lastSevereSpikeAt: state.lastSevereSpikeAt,
        lastServerDropAt: state.lastServerDropAt,
        holdUntil: state.holdUntil,
        lastChangeAt: state.lastChangeAt,
        congestionSince: state.congestionSince,
        goodSince: state.goodSince,
        lastDecreaseAt: state.lastDecreaseAt,
        samples: state.samples,
        lastMetrics: state.lastMetrics ? Object.assign({}, state.lastMetrics) : null,
        lastReasons: state.lastReasons.slice(),
        lastDirection: state.lastDirection,
        changes: state.changes.map((c) => Object.assign({}, c)),
      };
    }

    function sample(metrics, nowMs) {
      const now = Number.isFinite(nowMs) ? nowMs : Date.now();
      if (state.startedAt == null) state.startedAt = now;
      state.samples += 1;
      state.lastMetrics = Object.assign({}, metrics || {});
      const reasons = congestionReasons(metrics, state.bitrate, cfg);
      // Démarrage d'un flux (première image d'un jeu) : pendant le chargement
      // du jeu, les images peuvent geler ou arriver irrégulièrement sans
      // aucune congestion réseau (le ping/pong WS reste rapide). La page
      // marque ces échantillons `startup` pour ne pas interpréter cette
      // cadence comme une congestion et ne pas tomber en Basse à chaque
      // lancement ; les vrais signaux (RTT, pertes serveur, décodeur) restent
      // traités.
      const inStartupGrace = !!(metrics && metrics.startup);
      // Seul un abandon réel de trames (resync) est mémorisé 4 s. Un simple
      // pic transitoire de decodeQueueSize (> seuil sur une mesure) ne doit
      // pas entretenir une congestion fictive : s'il est soutenu, la
      // persistance decodeCongestionPersistMs le détecte déjà.
      const droppedNow =
        Number(metrics && metrics.framesDropped) > cfg.framesDroppedThreshold;
      // Pendant le démarrage/chargement, un resync isolé (nouvelles SPS,
      // première image clé) n'est pas une incapacité du décodeur : ne pas le
      // mémoriser, sinon un seul abandon tombait Auto en Basse pour toute la
      // session. Une file haute soutenue reste détectée par
      // decodeCongestionPersistMs.
      if (droppedNow && !inStartupGrace) {
        state.lastDecodeDropAt = now;
      } else if (
        state.lastDecodeDropAt != null &&
        now - state.lastDecodeDropAt < cfg.decodeDropWindowMs
      ) {
        reasons.push("decodeur");
      }
      // Pertes/ralentissement serveur : mémorisés brièvement pour qu'une
      // baisse rapide (0,4 s) puisse s'appliquer même si l'incident est bref.
      const m = metrics || {};
      const serverDropNow = Number(m.serverDropped) > 0;
      if (serverDropNow) {
        state.lastServerDropAt = now;
      } else if (
        state.lastServerDropAt != null &&
        now - state.lastServerDropAt < cfg.serverDropWindowMs &&
        reasons.indexOf("serveur") < 0
      ) {
        reasons.push("serveur");
      }
      // Pic sévère : mémorisé quelques secondes pour ne pas rater une baisse
      // quand le gel est si court qu'un seul échantillon le voit.
      const rttNow = Number(m.rttMs);
      const jitterNow = Number(m.jitter);
      const stallNow = Number(m.stallMs);
      const severeSpike =
        (Number.isFinite(rttNow) && rttNow >= cfg.severeRttThresholdMs) ||
        (!inStartupGrace &&
          Number.isFinite(jitterNow) &&
          jitterNow >= cfg.severeJitterThreshold) ||
        (!inStartupGrace &&
          Number.isFinite(stallNow) &&
          stallNow >= cfg.severeStallMs);
      if (severeSpike) state.lastSevereSpikeAt = now;
      const spikeRecent =
        state.lastSevereSpikeAt != null &&
        now - state.lastSevereSpikeAt <= cfg.severeSpikeWindowMs;
      if (spikeRecent && reasons.length === 0) reasons.push("pic");
      if (inStartupGrace) {
        // Retire les raisons de cadence (gel/jitter/pic) du chargement du
        // jeu ; garde rtt, pertes, serveur et la file décodeur soutenue.
        // Un abandon isolé (`framesDropped`) pendant le chargement vaut
        // `decodeur` dans congestionReasons : on le retire aussi, seule une
        // file réellement haute reste traitée.
        const dqGrace = Number(m.decodeQueueSize);
        const queueHighGrace =
          Number.isFinite(dqGrace) && dqGrace > cfg.decodeQueueThreshold;
        for (let i = reasons.length - 1; i >= 0; i--) {
          const r = reasons[i];
          if (
            r === "gel" ||
            r === "jitter" ||
            r === "jitter_buffer" ||
            r === "pic" ||
            (r === "decodeur" && !queueHighGrace)
          ) {
            reasons.splice(i, 1);
          }
        }
        state.loopLagSamples.length = 0;
        state.deviceLagSince = null;
      }
      // Charge de l'appareil : retard du timer adaptatif (250 ms) = thread
      // principal saturé (décodage/rendu JS). On n'agit qu'au-dessus de High
      // (Very high) et après une moyenne soutenue, pour ne jamais toucher un
      // PC fluide ; le plafond est local au client (aucun effet sur les
      // autres spectateurs).
      const loopLag = Number(m.loopLagMs);
      if (
        !inStartupGrace &&
        Number.isFinite(loopLag) &&
        loopLag >= 0 &&
        loopLag < 1000
      ) {
        state.loopLagSamples.push(loopLag);
        if (state.loopLagSamples.length > cfg.deviceLagWindowSamples) {
          state.loopLagSamples.shift();
        }
      }
      let loopLagAvg = 0;
      if (state.loopLagSamples.length >= cfg.deviceLagWindowSamples) {
        loopLagAvg =
          state.loopLagSamples.reduce((a, b) => a + b, 0) /
          state.loopLagSamples.length;
      }
      // Au-dessus de High = Très haute (>= 12 Mbit/s) ; le plafond High
      // couvre [6 M, 12 M[, donc 11 999 999 (VERYHIGH_THRESHOLD - 1).
      const deviceHighLoad =
        !inStartupGrace &&
        loopLagAvg >= cfg.deviceLoopLagMs &&
        state.bitrate >= VERYHIGH_THRESHOLD;
      if (deviceHighLoad) {
        if (state.deviceLagSince == null) state.deviceLagSince = now;
        if (
          state.deviceCeiling >= VERYHIGH_THRESHOLD &&
          now - state.deviceLagSince >= cfg.deviceLagPersistMs
        ) {
          state.deviceCeiling = VERYHIGH_THRESHOLD - 1;
          state.deviceCeilingRelaxAt = now + cfg.deviceCeilingRelaxMs;
          state.deviceLagSince = null;
          state.loopLagSamples.length = 0;
        }
      } else {
        state.deviceLagSince = null;
      }
      const severeNow = severeSpike || spikeRecent || reasons.indexOf("serveur") >= 0;
      if (severeNow) {
        if (state.severeSince == null) state.severeSince = now;
      } else {
        state.severeSince = null;
      }
      state.lastReasons = reasons;
      const congested = reasons.length > 0;

      if (congested) {
        state.goodSince = null;
        if (state.congestionSince == null) state.congestionSince = now;
        // Surcharge du décodeur : réaction plus rapide et plus franche que
        // pour le réseau (on veut repasser au plus vite sur une échelle que
        // l'appareil décode à la cadence), sans toucher aux seuils réseau.
        const decodeCongested = reasons.indexOf("decodeur") >= 0;
        const serverDrop = reasons.indexOf("serveur") >= 0;
        const severe = severeNow;
        const persistMs = severe
          ? cfg.severePersistMs
          : decodeCongested
          ? cfg.decodeCongestionPersistMs
          : cfg.congestionPersistMs;
        const decreaseFactor = serverDrop
          ? cfg.serverDropFactor
          : severe
          ? cfg.severeDecreaseFactor
          : decodeCongested
          ? cfg.decodeDecreaseFactor
          : cfg.decreaseFactor;
        const persisted = severe
          ? now - state.severeSince >= persistMs
          : now - state.congestionSince >= persistMs;
        const canChange = now - state.lastChangeAt >= cfg.minChangeIntervalMs;
        if (persisted && canChange) {
          if (decodeCongested) {
            // Drop consommé par cette baisse : un resync isolé ne doit pas
            // provoquer plusieurs baisses successives, seuls de nouveaux
            // abandons (ou une file toujours haute) en déclencheront d'autres.
            state.lastDecodeDropAt = null;
            // Mémorise le cran qui a saturé le décodeur : la récupération
            // ne devra pas y retourner (évite l'oscillation low/medium sur
            // un appareil qui ne décode que l'échelle basse).
            const ceiling = ceilingBelowEffective(state.effective);
            if (ceiling != null && ceiling < state.decodeCeiling) {
              state.decodeCeiling = ceiling;
              state.decodeCeilingRelaxAt = now + cfg.decodeCeilingRelaxMs;
            }
          }
          if (severe) {
            // Le pic est consommé par cette baisse : pas de seconde baisse
            // fictive pour le même incident ; une congestion continue le
            // réarmera naturellement.
            state.lastSevereSpikeAt = null;
            state.lastServerDropAt = null;
          }
          const ceilingCap = decodeCongested
            ? Math.min(state.decodeCeiling, state.bitrate)
            : cfg.maxBitrate;
          let next = Math.max(
            cfg.floorBitrate,
            Math.min(ceilingCap, Math.floor(state.bitrate * decreaseFactor))
          );
          if (serverDrop) {
            // Converger vers le débit réellement livré (marge pour les images
            // clés) quand il est connu, puis mémoriser ce plafond : la baisse
            // suivante n'aura lieu qu'après un re-sondage lent (+3 %/min).
            const delivered = Number(m.throughputBps);
            if (Number.isFinite(delivered) && delivered > 0) {
              const target = Math.max(
                cfg.floorBitrate,
                Math.floor(delivered * cfg.serverDropTargetFactor)
              );
              next = Math.min(next, target);
            }
            state.rateCeiling = Math.min(state.rateCeiling, next);
            state.rateCeilingRelaxAt = now + cfg.serverCeilingRelaxMs;
          }
          if (next !== state.bitrate) {
            state.bitrate = next;
            state.effective = autoQualityForBitrate(next);
            state.lastChangeAt = now;
            state.lastDecreaseAt = now;
            state.lastDirection = "down";
            if (severe) state.holdUntil = now + cfg.severeHoldMs;
            state.changes.push({
              at: now,
              direction: "down",
              bitrate: next,
              effective: state.effective,
              reason: reasons.join(","),
              severe: severe,
            });
            state.congestionSince = now;
            if (severe) state.severeSince = now;
            if (typeof onChange === "function") {
              onChange(state.bitrate, state.effective, "down", reasons);
            }
            return {
              changed: true,
              direction: "down",
              bitrate: state.bitrate,
              effective: state.effective,
              reasons: reasons.slice(),
            };
          }
          // Déjà au plancher : réarmer la fenêtre de persistance.
          state.congestionSince = now;
          if (severe) state.severeSince = now;
        }
        return {
          changed: false,
          direction: null,
          bitrate: state.bitrate,
          effective: state.effective,
          reasons: reasons.slice(),
        };
      }

      state.congestionSince = null;
      state.severeSince = null;
      if (state.goodSince == null) state.goodSince = now;
      if (
        state.rateCeiling < cfg.maxBitrate &&
        now >= state.rateCeilingRelaxAt
      ) {
        state.rateCeiling = Math.min(
          cfg.maxBitrate,
          Math.ceil(state.rateCeiling * (1 + cfg.serverCeilingRelaxStep))
        );
        state.rateCeilingRelaxAt = now + cfg.serverCeilingRelaxMs;
      }
      // Re-sondage des plafonds : le plafond décodeur retente le cran
      // supérieur après 1 min (palier par cran) ; le plafond appareil se
      // relâche lentement (+3 % toutes les 5 min). Si ça re-sature, baisse.
      if (
        state.decodeCeiling < cfg.maxBitrate &&
        now >= state.decodeCeilingRelaxAt
      ) {
        state.decodeCeiling = retryDecodeCeiling(
          state.decodeCeiling,
          cfg.maxBitrate
        );
        state.decodeCeilingRelaxAt = now + cfg.decodeCeilingRelaxMs;
      }
      if (
        state.deviceCeiling < cfg.maxBitrate &&
        now >= state.deviceCeilingRelaxAt
      ) {
        state.deviceCeiling = Math.min(
          cfg.maxBitrate,
          Math.ceil(state.deviceCeiling * (1 + cfg.deviceCeilingRelaxStep))
        );
        state.deviceCeilingRelaxAt = now + cfg.deviceCeilingRelaxMs;
      }
      const stable =
        state.goodSince != null && now - state.goodSince >= cfg.stableRecoverMs;
      const canChange = now - state.lastChangeAt >= cfg.minChangeIntervalMs;
      const recoveryCap = Math.min(
        cfg.maxBitrate,
        state.decodeCeiling,
        state.rateCeiling,
        state.deviceCeiling
      );
      // Plafond appareil posé (ou serveur au-dessus d'un plafond local) :
      // redescendre immédiatement la cible, sans attendre une congestion.
      if (state.bitrate > recoveryCap && canChange) {
        const reason =
          state.deviceCeiling === recoveryCap ? "appareil" : "plafond";
        state.bitrate = recoveryCap;
        state.effective = autoQualityForBitrate(recoveryCap);
        state.lastChangeAt = now;
        state.lastDecreaseAt = now;
        state.lastDirection = "down";
        state.changes.push({
          at: now,
          direction: "down",
          bitrate: recoveryCap,
          effective: state.effective,
          reason: reason,
          severe: false,
        });
        if (typeof onChange === "function") {
          onChange(state.bitrate, state.effective, "down", [reason]);
        }
        return {
          changed: true,
          direction: "down",
          bitrate: state.bitrate,
          effective: state.effective,
          reasons: [reason],
        };
      }
      if (
        stable &&
        canChange &&
        now >= state.holdUntil &&
        state.bitrate < recoveryCap
      ) {
        // Horloge CUBIC depuis la dernière baisse, sinon depuis le début de
        // la session : sans baisse préalable (lastDecreaseAt null) le gain
        // restait bloqué à cubicGainMin (5 %/s, ~29 s pour atteindre High).
        const recoveryStart = state.lastDecreaseAt != null ? state.lastDecreaseAt : state.startedAt;
        const sinceDecreaseS =
          recoveryStart == null ? 0 : Math.max(0, (now - recoveryStart) / 1000);
        const gain = Math.min(
          cfg.cubicGainMax,
          cfg.cubicGainMin + cfg.cubicGainK * Math.pow(sinceDecreaseS, cfg.cubicGainPower)
        );
        const inc = Math.max(cfg.cubicMinStep, Math.round(state.bitrate * gain));
        const next = Math.min(recoveryCap, state.bitrate + inc);
        if (next !== state.bitrate) {
          state.bitrate = next;
          state.effective = autoQualityForBitrate(next);
          state.lastChangeAt = now;
          state.goodSince = now;
          state.lastDirection = "up";
          state.changes.push({
            at: now,
            direction: "up",
            bitrate: next,
            effective: state.effective,
            reason: "stable",
            gain: gain,
          });
          if (typeof onChange === "function") {
            onChange(state.bitrate, state.effective, "up", ["stable"]);
          }
          return {
            changed: true,
            direction: "up",
            bitrate: state.bitrate,
            effective: state.effective,
            reasons: [],
            gain: gain,
          };
        }
      }
      return {
        changed: false,
        direction: null,
        bitrate: state.bitrate,
        effective: state.effective,
        reasons: [],
      };
    }

    // Recale le débit sur l'état décidé par le serveur (message `quality` :
    // changement de mode/réglages, autre baisse) pour que la page ne reste
    // pas bloquée sur une cible que l'encodeur n'a plus (constat 26/12 :
    // mangohud décoché → serveur à 2,5 Mbit/s, page figée sur Très haute).
    function syncBitrate(raw) {
      const value = Number(raw);
      if (!Number.isFinite(value) || value <= 0) return snapshot();
      const requested = Math.round(value);
      // Les plafonds locaux (décodeur, appareil, pertes serveur) priment
      // sur la cible renvoyée par le serveur : sans cela, un réglage serveur
      // ou un retour en Auto remettait 12 Mbit/s sur un appareil plafonné.
      const cap = Math.min(
        cfg.maxBitrate,
        state.decodeCeiling,
        state.rateCeiling,
        state.deviceCeiling
      );
      const bitrate = Math.min(
        cap,
        Math.max(cfg.floorBitrate, requested)
      );
      if (bitrate !== state.bitrate) {
        state.bitrate = bitrate;
        state.effective = autoQualityForBitrate(bitrate);
        state.lastChangeAt = -Infinity;
        state.congestionSince = null;
        state.goodSince = null;
      }
      // Le serveur est au-dessus de notre plafond local : lui rendre la
      // cible bornée pour qu'il ne ré-encode pas plus haut.
      if (bitrate < requested && typeof onChange === "function") {
        onChange(bitrate, state.effective, "down", ["plafond"]);
      }
      return snapshot();
    }

    function reset() {
      state.bitrate = cfg.startBitrate;
      state.effective = autoQualityForBitrate(cfg.startBitrate);
      state.lastChangeAt = -Infinity;
      state.congestionSince = null;
      state.goodSince = null;
      state.lastDecreaseAt = null;
      state.startedAt = null;
      state.samples = 0;
      state.lastMetrics = null;
      state.lastReasons = [];
      state.lastDirection = null;
      state.changes = [];
      state.decodeCeiling = cfg.maxBitrate;
      state.decodeCeilingRelaxAt = 0;
      state.rateCeiling = cfg.maxBitrate;
      state.rateCeilingRelaxAt = 0;
      state.deviceCeiling = cfg.maxBitrate;
      state.deviceCeilingRelaxAt = 0;
      state.deviceLagSince = null;
      state.loopLagSamples = [];
      state.lastDecodeDropAt = null;
      state.severeSince = null;
      state.lastSevereSpikeAt = null;
      state.lastServerDropAt = null;
      state.holdUntil = 0;
      return snapshot();
    }

    return { sample, reset, syncBitrate, state: snapshot, config: Object.assign({}, cfg) };
  }

  return {
    QUALITY_SCALES,
    QUALITY_BITRATES,
    DEFAULT_CONFIG,
    autoQualityForBitrate,
    scaleForBitrate,
    formatBitrate,
    congestionReasons,
    intervalJitterBufferMs,
    createController,
  };
});
