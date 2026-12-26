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
    // Plafond Auto = débit du cran Haute fixe (12 Mbit/s, échelle 1,0) :
    // viser 16 Mbit/s sur un tunnel ~12-13 Mbit/s faisait grimper Auto
    // pendant les 7 s de démarrage jusqu'à 16 Mbit/s, puis la saturation
    // déclenchait une baisse de pression à ~10 Mbit/s (passage Très haute →
    // Haute) accompagnée d'une image clé IDR de ~200 Ko : ~200 ms de gel.
    // Le cran fixe « Très haute » (16 Mbit/s) reste disponible à la main.
    maxBitrate: QUALITY_BITRATES.high,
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
    // Indices de congestion franche (ralentissement réseau, gel vidéo, pertes
    // ou ralentissement signalés par le serveur) : baisse rapide et franche
    // (×0,5 après 0,4 s) puis prudence avant de remonter, au lieu d'attendre
    // 2 s de congestion continue (déjà trop tard : le son a sauté).
    severeRttThresholdMs: 800,
    severeJitterThreshold: 0.25,
    severeStallMs: 800,
    severePersistMs: 400,
    severeDecreaseFactor: 0.5,
    severeSpikeWindowMs: 3000,
    severeHoldMs: 6000,
    // Gel de réception vidéo (aucune trame reçue) : signe de congestion.
    stallThresholdMs: 500,
    // Pertes/ralentissement signalés par le serveur (fenêtre en vol pleine) :
    // mémorisés le temps que la baisse puisse s'appliquer.
    serverDropWindowMs: 2000,
    // Pression soutenue de la fenêtre en vol (le serveur attend les
    // acquittements, file vidéo qui se remplit) : signal précoce de saturation
    // du lien (tunnel/4G) avant que la file ne jette des trames. Une pression
    // très brève (image clé en vol) est ignorée ; au-delà du seuil, baisse
    // modérée et convergence vers le débit réellement livré (0,9 × débit
    // mesuré, la file pleine garantissant que ce débit est celui du lien).
    pressurePersistMs: 100,
    pressureDecreaseFactor: 0.85,
    pressureTargetFactor: 0.85,
    // Plafond mémorisé au niveau de la cible sous la capacité mesurée : après
    // la baisse de pression, la remontée ne déclenche pas de nouveau
    // changement de débit à l'encodeur (chaque commande `bitrate` fait émettre
    // à vah264enc une grosse trame transitoire ; sur tunnel elle ajoute
    // ~0,2 s de file). Une seule baisse par épisode (`pressureConsumed`,
    // réarmée après 1,5 s sans pression) ; le plafond n'est re-sondé que très
    // prudemment (+3 % après 60 s stables).
    pressureCeilingFactor: 0.85,
    pressureRelaxMs: 60000,
    pressureRelaxStep: 0.03,
    pressureRearmMs: 1500,
    // Si la pression ne retombe pas après une baisse (débit encore supérieur
    // à la capacité réelle du tunnel), on autorise une nouvelle baisse après
    // ce délai : sans ça `pressureConsumed` restait vrai indéfiniment et la
    // file stagnait à 100–300 ms (saccades continues, constaté Mario Kart
    // 12:53 après une baisse 16→13 puis 13→9 Mbit/s).
    pressureRetryMs: 2000,
    pressureCooldownMs: 250,
    pressureHoldMs: 3000,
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
      lastDecodeDropAt: null,
      severeSince: null,
      lastSevereSpikeAt: null,
      lastServerDropAt: null,
      pressureSince: null,
      lastPressureAt: null,
      pressureConsumed: false,
      pressureConsumedAt: null,
      pressureClearSince: null,
      pressureCeiling: cfg.maxBitrate,
      pressureRelaxAt: 0,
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
        lastDecodeDropAt: state.lastDecodeDropAt,
        severeSince: state.severeSince,
        lastSevereSpikeAt: state.lastSevereSpikeAt,
        lastServerDropAt: state.lastServerDropAt,
        pressureSince: state.pressureSince,
        lastPressureAt: state.lastPressureAt,
        pressureConsumed: state.pressureConsumed,
        pressureConsumedAt: state.pressureConsumedAt,
        pressureClearSince: state.pressureClearSince,
        pressureCeiling: state.pressureCeiling,
        pressureRelaxAt: state.pressureRelaxAt,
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
      if (droppedNow) {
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
      // Pression de la fenêtre en vol : le serveur la signale dès 50 ms de
      // file (`serverPressureMs`) ; elle gèle la montée dès le premier signal,
      // mais ne déclenche une baisse (verrouillage du plafond) qu'à partir de
      // `pressurePersistMs` (100 ms) et hors démarrage du jeu. Une pression
      // courte (< 100 ms) ou de chargement ne baisse donc plus le débit ni
      // n'émet d'image clé IDR ; elle empêche seulement Auto de pousser plus
      // haut pendant que des trames attendent. Sans `pressureMs` (ancien
      // serveur), on exige deux échantillons espacés.
      const pressureNow = !!m.serverPressure;
      const pressureMs = Number(m.serverPressureMs);
      const pressureMsKnown = Number.isFinite(pressureMs) && pressureMs > 0;
      const pressureOldEnough =
        pressureNow &&
        !inStartupGrace &&
        ((pressureMsKnown && pressureMs >= cfg.pressurePersistMs) ||
          (!pressureMsKnown &&
            state.pressureSince != null &&
            now - state.pressureSince >= cfg.pressurePersistMs));
      if (pressureNow) {
        if (!inStartupGrace) {
          if (state.pressureSince == null) state.pressureSince = now;
          if (
            state.pressureConsumed &&
            state.pressureConsumedAt != null &&
            now - state.pressureConsumedAt >= cfg.pressureRetryMs
          ) {
            state.pressureConsumed = false;
            state.pressureConsumedAt = null;
          }
          state.lastPressureAt = now;
          state.pressureClearSince = null;
        } else {
          // Le chargement du jeu ne doit ni baisser le débit (verrouillage du
          // plafond) ni servir d'horloge de persistance une fois le démarrage
          // fini ; il gèle seulement la montée tant que la file attend.
          state.pressureSince = null;
        }
        state.goodSince = null;
      } else {
        state.pressureSince = null;
        if (state.pressureConsumed) {
          if (state.pressureClearSince == null) state.pressureClearSince = now;
          if (now - state.pressureClearSince >= cfg.pressureRearmMs) {
            state.pressureConsumed = false;
            state.pressureClearSince = null;
          }
        }
      }
      const pressureReady = pressureOldEnough && !state.pressureConsumed;
      if (pressureReady && reasons.indexOf("pression") < 0) reasons.push("pression");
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
        // jeu ; garde rtt, pertes, serveur et decodeur.
        for (let i = reasons.length - 1; i >= 0; i--) {
          const r = reasons[i];
          if (
            r === "gel" ||
            r === "jitter" ||
            r === "jitter_buffer" ||
            r === "pic" ||
            r === "pression"
          ) {
            reasons.splice(i, 1);
          }
        }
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
        const pressureCongested =
          !severeNow && !decodeCongested && reasons.indexOf("pression") >= 0;
        const severe = severeNow;
        const persistMs = severe
          ? cfg.severePersistMs
          : decodeCongested
          ? cfg.decodeCongestionPersistMs
          : pressureCongested
          ? cfg.pressurePersistMs
          : cfg.congestionPersistMs;
        const decreaseFactor = severe
          ? cfg.severeDecreaseFactor
          : decodeCongested
          ? cfg.decodeDecreaseFactor
          : pressureCongested
          ? cfg.pressureDecreaseFactor
          : cfg.decreaseFactor;
        const persisted = severe
          ? now - state.severeSince >= persistMs
          : decodeCongested
          ? now - state.congestionSince >= persistMs
          : pressureCongested
          ? pressureReady
          : now - state.congestionSince >= persistMs;
        const canChange =
          now - state.lastChangeAt >=
          (pressureCongested ? cfg.pressureCooldownMs : cfg.minChangeIntervalMs);
        if (persisted && canChange) {
          if (pressureCongested) {
            // Une seule baisse par épisode : la file déjà en attente met
            // plusieurs centaines de ms à se vider même après la baisse, et
            // continuait à déclencher des baisses en cascade (16→13→10→6).
            state.pressureConsumed = true;
            state.pressureConsumedAt = now;
            state.pressureClearSince = null;
          }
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
          if (pressureCongested) {
            // File saturée : le débit reçu est le débit du lien (la scène
            // n'est pas calme, des trames attendent). On vise 85 % de cette
            // capacité pour vider la file au lieu de la laisser vieillir
            // jusqu'à la purge (gel de 300 ms + image clé), et ce débit sert
            // aussi de plafond jusqu'au prochain re-sondage.
            const tp = Number(m.throughputBps);
            if (Number.isFinite(tp) && tp > 0) {
              const estimate = Math.max(
                cfg.floorBitrate,
                Math.floor(tp * cfg.pressureTargetFactor)
              );
              next = Math.max(
                cfg.floorBitrate,
                Math.min(ceilingCap, Math.min(next, estimate))
              );
              const ceilingEst = Math.max(
                cfg.floorBitrate,
                Math.floor(tp * cfg.pressureCeilingFactor)
              );
              state.pressureCeiling = Math.max(
                cfg.floorBitrate,
                Math.min(
                  cfg.maxBitrate,
                  Math.min(Math.max(cfg.floorBitrate, state.bitrate - 1), ceilingEst)
                )
              );
            } else {
              state.pressureCeiling = Math.min(
                state.pressureCeiling,
                Math.max(cfg.floorBitrate, next)
              );
            }
            next = Math.max(
              cfg.floorBitrate,
              Math.min(ceilingCap, Math.min(next, state.pressureCeiling))
            );
            // Le plafond vaut exactement le débit retenu : plus de petite
            // remontée quelques secondes après la baisse (chaque commande de
            // débit à l'encodeur émet une image clé IDR volumineuse).
            state.pressureCeiling = Math.max(cfg.floorBitrate, next);
            state.pressureRelaxAt = now + cfg.pressureRelaxMs;
          }
          if (next !== state.bitrate) {
            state.bitrate = next;
            state.effective = autoQualityForBitrate(next);
            state.lastChangeAt = now;
            state.lastDecreaseAt = now;
            state.lastDirection = "down";
            if (severe) state.holdUntil = now + cfg.severeHoldMs;
            else if (pressureCongested) state.holdUntil = now + cfg.pressureHoldMs;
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
      if (!pressureNow && state.goodSince == null) state.goodSince = now;
      const stable =
        state.goodSince != null && now - state.goodSince >= cfg.stableRecoverMs;
      const canChange = now - state.lastChangeAt >= cfg.minChangeIntervalMs;
      if (
        state.pressureCeiling < cfg.maxBitrate &&
        state.lastPressureAt != null &&
        now >= state.pressureRelaxAt
      ) {
        state.pressureCeiling = Math.min(
          cfg.maxBitrate,
          Math.max(
            state.pressureCeiling + 1,
            Math.round(state.pressureCeiling * (1 + cfg.pressureRelaxStep))
          )
        );
        state.pressureRelaxAt = now + cfg.pressureRelaxMs;
      }
      const recoveryCap = Math.min(
        cfg.maxBitrate,
        state.decodeCeiling,
        state.pressureCeiling
      );
      if (
        stable &&
        canChange &&
        !pressureNow &&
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
      state.lastDecodeDropAt = null;
      state.severeSince = null;
      state.lastSevereSpikeAt = null;
      state.lastServerDropAt = null;
      state.pressureSince = null;
      state.lastPressureAt = null;
      state.pressureConsumed = false;
      state.pressureConsumedAt = null;
      state.pressureClearSince = null;
      state.pressureCeiling = cfg.maxBitrate;
      state.pressureRelaxAt = 0;
      state.holdUntil = 0;
      return snapshot();
    }

    return { sample, reset, state: snapshot, config: Object.assign({}, cfg) };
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
