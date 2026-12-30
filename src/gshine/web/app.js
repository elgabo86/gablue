/* Client Gshine : WebSocket binaire + WebCodecs (vidéo/audio/manette/clavier-souris). */
(() => {
  "use strict";

  const video = document.getElementById("video");
  const wsCanvas = document.getElementById("wsCanvas");
  const transportBadgeEl = document.getElementById("transportBadge");
  const videoOverlayEl = document.getElementById("videoOverlay");
  const videoSpinnerEl = document.getElementById("videoSpinner");
  const videoOverlayTitleEl = document.getElementById("videoOverlayTitle");
  const videoOverlayDetailEl = document.getElementById("videoOverlayDetail");
  const statusEl = document.getElementById("status");
  const padDragGhostEl = document.getElementById("padDragGhost");
  const padStatusEl = document.getElementById("padStatus");
  const connectBtn = document.getElementById("connectBtn");
  const stopBtn = document.getElementById("stopBtn");
  const fsBtn = document.getElementById("fsBtn");
  const audioBtnEl = document.getElementById("audioBtn");
  const gamesListEl = document.getElementById("gamesList");
  const gamesCountEl = document.getElementById("gamesCount");
  const gamesFilterEl = document.getElementById("gamesFilter");
  const gamesFilterClearBtn = document.getElementById("gamesFilterClearBtn");
  const gamesSortEl = document.getElementById("gamesSort");
  const gamesPanelEl = document.getElementById("gamesPanel");
  const toggleGamesBtnEl = document.getElementById("toggleGamesBtn");
  const launchBtnEl = document.getElementById("launchBtn");
  const selectedGameEl = document.getElementById("selectedGame");
  const currentGameEl = document.getElementById("currentGame");
  const padsListEl = document.getElementById("padsList");
  const padsPanelEl = document.getElementById("padsPanel");
  const pcNameInputEl = document.getElementById("pcNameInput");
  const fpsSelect = document.getElementById("fpsSelect");
  const sizeSelect = document.getElementById("sizeSelect");
  const qualitySelect = document.getElementById("qualitySelect");
  const streamSizeSelect = document.getElementById("streamSizeSelect");
  const streamFpsSelect = document.getElementById("streamFpsSelect");
  const qualityEffectiveEl = document.getElementById("qualityEffective");
  const pendingSettingsEl = document.getElementById("pendingSettings");
  const applyRestartBtn = document.getElementById("applyRestartBtn");
  const Adaptive = window.GshineAdaptive;
  const chatBtnEl = document.getElementById("chatBtn");
  const chatBadgeEl = document.getElementById("chatBadge");
  const chatPanelEl = document.getElementById("chatPanel");
  const chatCloseBtn = document.getElementById("chatCloseBtn");
  const chatResizerEl = document.getElementById("chatResizer");
  const chatMessagesEl = document.getElementById("chatMessages");
  const chatFormEl = document.getElementById("chatForm");
  const chatInputEl = document.getElementById("chatInput");
  const emojiBtnEl = document.getElementById("emojiBtn");
  const emojiPaletteEl = document.getElementById("emojiPalette");
  const pseudoModalEl = document.getElementById("pseudoModal");
  const pseudoFormEl = document.getElementById("pseudoForm");
  const pseudoInputEl = document.getElementById("pseudoInput");
  const notifyToggleBtnEl = document.getElementById("notifyToggleBtn");
  const tunnelOptionsEl = document.getElementById("tunnelOptions");
  const tunnelAutostartEl = document.getElementById("tunnelAutostart");
  const tunnelAutostartLabelEl = document.getElementById("tunnelAutostartLabel");
  const tunnelStatusEl = document.getElementById("tunnelStatus");
  const tunnelRestartBtnEl = document.getElementById("tunnelRestartBtn");
  const tunnelUrlLinkEl = document.getElementById("tunnelUrlLink");
  const audioBlockedHintEl = document.getElementById("audioBlockedHint");
  const settingsSubmenuBtn = document.getElementById("settingsSubmenuBtn");
  const settingsSubmenuBody = document.getElementById("settingsSubmenuBody");
  const padsSubmenuBody = document.getElementById("padsSubmenuBody");
  const rumbleToggleEl = document.getElementById("rumbleToggle");
  const mangoHudToggleEl = document.getElementById("mangoHudToggle");
  const streamStatsToggleEl = document.getElementById("streamStatsToggle");
  const streamStatsOverlayEl = document.getElementById("streamStatsOverlay");
  const ssQualityEl = document.getElementById("ssQuality");
  const ssResolutionEl = document.getElementById("ssResolution");
  const ssFpsEl = document.getElementById("ssFps");
  const ssBitrateEl = document.getElementById("ssBitrate");
  const ssLatencyEl = document.getElementById("ssLatency");
  const ssTransportEl = document.getElementById("ssTransport");
  const ssDecodeEl = document.getElementById("ssDecode");
  const ssPresentEl = document.getElementById("ssPresent");
  const ssRttEl = document.getElementById("ssRtt");
  const ssAudioEl = document.getElementById("ssAudio");
  const ssInputEl = document.getElementById("ssInput");
  const ssQueueEl = document.getElementById("ssQueue");
  const ssSkippedEl = document.getElementById("ssSkipped");
  const ssGraphEl = document.getElementById("streamStatsGraph");
  const touchPadEl = document.getElementById("touchPad");
  const touchPadBtnEl = document.getElementById("touchPadBtn");
  const mouseGrabBtnEl = document.getElementById("mouseGrabBtn");
  const touchPadFloatBtnEl = document.getElementById("touchPadFloatBtn");
  const rotateBtnEl = document.getElementById("rotateBtn");
  const mobileHeaderToolsEl = document.getElementById("mobileHeaderTools");
  const mobileGameBtnEl = document.getElementById("mobileGameBtn");
  const mobileGameBtnLabelEl = document.getElementById("mobileGameBtnLabel");
  const keyboardBtnEl = document.getElementById("keyboardBtn");
  const mobileKeyboardEl = document.getElementById("mobileKeyboard");
  const toastsEl = document.getElementById("toasts");
  const mobileMenuBtnEl = document.getElementById("mobileMenuBtn");
  const mobileHeaderRevealBtnEl = document.getElementById("mobileHeaderRevealBtn");
  const mobileChatBtnEl = document.getElementById("mobileChatBtn");
  const mobileChatBadgeEl = document.getElementById("mobileChatBadge");
  const headerSheetEl = document.getElementById("headerSheet");
  const MOBILE_MEDIA_QUERY = "(max-width: 720px), (max-width: 950px) and (max-height: 520px)";
  function isMobileLayout() {
    try {
      return !!(window.matchMedia && window.matchMedia(MOBILE_MEDIA_QUERY).matches);
    } catch (_) {
      return false;
    }
  }
  function isDesktopSidebarLayout() {
    try {
      return !!(
        window.matchMedia &&
        window.matchMedia("(min-width: 721px) and (min-height: 521px), (min-width: 951px)").matches
      );
    } catch (_) {
      return false;
    }
  }
  function isMobileDevice() {
    try {
      if (navigator.userAgentData && navigator.userAgentData.mobile) return true;
    } catch (_) {}
    const ua = navigator.userAgent || "";
    if (/Android|iPhone|iPad|iPod|Mobile|HarmonyOS/i.test(ua)) return true;
    try {
      return !!(
        window.matchMedia &&
        window.matchMedia("(pointer: coarse)").matches &&
        window.matchMedia("(max-width: 950px)").matches
      );
    } catch (_) {
      return false;
    }
  }
  // Profil mobile : on ne change ni la résolution du jeu (partagée, ex. 1080p
  // pour le PC) ni de plafond de flux par défaut (Auto) — l'ancien plafond
  // forcé 1280x720 pour les vieux Android causait des artefacts couleur sur
  // Android (changement d'échelle encodeur/décodeur). Le choix explicite de
  // l'utilisateur reste respecté via localStorage `gshine.streamSize`.
  const MOBILE_DEFAULT_SETTINGS = {
    stream_size: "auto",
  };
  const STORAGE_STREAM_SIZE = "gshine.streamSize";
  const STORAGE_STREAM_FPS = "gshine.streamFps";
  const STREAM_SIZE_VALUES = [
    "auto",
    "854x480",
    "1280x720",
    "1920x1080",
    "2560x1440",
    "3840x2160",
  ];
  const STREAM_FPS_VALUES = ["auto", "24", "25", "30", "40", "48", "50", "60", "72", "75", "90", "100", "120", "144"];

  let ws = null;
  const transportMode = "ws";
  // desynchronized : le canvas n'attend pas la synchro du compositeur pour
  // présenter la dernière image (latence d'affichage réduite sous Chromium
  // desktop). Désactivé sur mobile : sur Android (GPU/Exynos) ce chemin de
  // présentation hors compositeur fait clignoter des pixels multicolores
  // même sur une image statique (invisible dans screenrecord, donc côté GPU
  // d'affichage et pas dans le flux décodé).
  const WS_CANVAS_DESYNC = !(isMobileDevice() || isMobileLayout());
  let wsCtx = wsCanvas
    ? wsCanvas.getContext("2d", { alpha: false, desynchronized: WS_CANVAS_DESYNC })
    : null;
  let replaceSurfaceCleared = false;
  let wsSuppressRender = false;
  let wsVideoDecoder = null;
  let wsAudioDecoder = null;
  let wsAudioCtx = null;
  let wsAudioNextTime = 0;
  // Planification audio WS (TK-42) : en cas de rafale (tunnel/TCP, décodeur
  // qui rattrape son retard) ne jamais empiler les AudioBufferSourceNode ;
  // au-delà de AUDIO_MAX_AHEAD on coupe la file planifiée et on repart sur
  // l'image sonore la plus récente.
  const WS_AUDIO_LEAD_S = 0.02;
  const WS_AUDIO_MAX_AHEAD_S = 0.15;
  // Régulation de dérive : sans elle, une rafale réseau ou un écart d'horloge
  // entre capture serveur et sortie audio client laisse l'avance planifiée
  // coincée près du plafond de 150 ms. On vise ~30 ms d'avance (+6 ms de
  // marge), en accélérant très légèrement la lecture (max +0,2 %, ~3,5 cents)
  // pour vider la file petit à petit sans coupure ni changement vidéo/entrées.
  const WS_AUDIO_TARGET_AHEAD_S = 0.03;
  const WS_AUDIO_AHEAD_DEADBAND_S = 0.006;
  const WS_AUDIO_RATE_GAIN = 0.08;
  const WS_AUDIO_RATE_MAX = 0.002;
  let wsAudioNodes = new Set();
  let wsAudioResyncs = 0;
  let wsAudioDropped = 0;
  let wsAudioAheadS = 0;
  let wsAudioAheadSmoothS = 0;
  let wsAudioRate = 1;
  let wsAudioMaxAheadS = 0;
  let wsVideoCodec = null;
  let wsVideoWidth = 0;
  let wsVideoHeight = 0;
  let wsDecodedFrames = 0;
  let wsAudioFrames = 0;
  let wsVideoBytes = 0;
  let wsAudioBytes = 0;
  let wsErrors = [];
  let wsQueueMax = 0;
  let wsInits = 0;
  let wsKeyRequests = 0;
  let wsLastFrameAt = 0;
  let wsPlaybackStartedAt = 0;
  let wsLastGapMs = 0;
  let wsJitterMs = 0;
  let wsRttMs = null;
  // Horloge serveur − horloge client, estimée par ws_ping/ws_pong (ts serveur
  // dans la réponse), pour calculer l'âge réel de chaque image à l'affichage.
  let wsClockOffsetMs = null;
  let wsFrameSentMs = new Map();
  let wsLatencySamples = [];
  let wsLastLatencyMs = null;
  let wsInputLatencySamples = [];
  let wsInputProbeSeq = 0;
  let wsInputProbePending = null;
  let wsInputProbeLastAt = 0;
  let wsFrameDecodeAt = new Map();
  // Instant de réception WS par séquence d'image vidéo : distingue un trou
  // réseau/transport d'un ralentissement de décodage dans le journal STUTTER.
  let wsVideoArrivedAt = new Map();
  let wsPresentWaitSamples = [];
  let wsTransportSamples = [];
  let wsDecodeSamples = [];
  let wsPingPending = false;
  // Pings en vol (t0 client, instant d'envoi) : l'âge du plus ancien non
  // acquitté mesure la latence de file réelle pendant un gel, avant même le
  // retour du pong (l'ancien booléen unique rendait l'auto aveugle plusieurs s).
  let wsPingOutstanding = [];
  let wsLastPingSentAt = 0;
  // Contrôle de flux vidéo : la page acquitte les octets vidéo reçus pour que
  // le serveur borne la vidéo en vol et laisse toujours passer l'audio.
  // Acquittement toutes les 20 ms (ou 16 Ko) avec le RTT mesuré, pour que la
  // fenêtre du serveur couvre le trajet sans brider un lien sain.
  const WS_ACK_INTERVAL_MS = 10;
  const WS_ACK_BYTES_STEP = 8192;
  let wsVideoRxBytes = 0;
  let wsLastAckBytes = 0;
  let wsLastAckAt = 0;
  // Pertes/ralentissements signalés par le serveur (message video_drop).
  let wsServerDropped = 0;
  let wsServerPressureAt = 0;
  let wsServerPressureMs = 0;
  let wsLastPresentAt = 0;
  let wsStutterReportAt = 0;
  // Trous de présentation récents (>= 80 ms) avec l'âge de la trame au
  // moment de l'affichage (`age` = envoi serveur → affichage) : le contrôleur
  // Auto ne réagit que si la trame était réellement en retard dans le chemin
  // (réseau/tunnel ou décodage), pas si le jeu lui-même a cessé de produire
  // des images (chargement, transition).
  const WS_STUTTER_LOG_MS = 60;
  const WS_STUTTER_EVENT_MS = 80;
  const WS_STUTTER_EVENT_AGE_MS = 60;
  const WS_STUTTER_EVENT_WINDOW_MS = 4000;
  // Seuils relatifs à la cadence réelle du jeu : un jeu à 13 fps produit des
  // intervalles de ~77 ms, normaux pour lui, qui ne doivent pas être comptés
  // comme des saccades (ni rouges dans le graphique, ni envoyés en STUTTER).
  // La cadence source est estimée par la médiane des écarts entre `sent_ms`
  // serveur des images présentées (indépendante de la gigue réseau).
  const WS_STUTTER_BASELINE_SAMPLES = 16;
  const WS_STUTTER_EVENT_RATIO = 1.8;
  const WS_STUTTER_LOG_RATIO = 1.5;
  let wsRecentSentGaps = [];
  let wsLastPresentSentMs = 0;
  const WS_PRESSURE_RECENT_MS = 800;
  let wsRecentStutterEvents = [];
  function wsStutterBaselineMs() {
    if (!wsRecentSentGaps.length) return 0;
    const sorted = wsRecentSentGaps.slice().sort((a, b) => a - b);
    return sorted[Math.floor(sorted.length / 2)];
  }
  function wsStutterThresholds() {
    const baseline = wsStutterBaselineMs();
    return {
      baselineMs: baseline,
      eventMs: Math.max(WS_STUTTER_EVENT_MS, baseline * WS_STUTTER_EVENT_RATIO),
      logMs: Math.max(WS_STUTTER_LOG_MS, baseline * WS_STUTTER_LOG_RATIO),
    };
  }
  // Diagnostic Zen/Firefox : retard du thread principal (dérive du timer
  // 50 ms) et retard de dispatch des événements WS (`performance.now() -
  // ev.timeStamp`, créé à la réception réseau). Un trou de présentation avec
  // `event_lag`/`loop_lag` élevés = thread principal bloqué ; faibles =
  // attente réseau/tunnel ou pile navigateur avant le handler.
  let wsLoopLagMax = 0;
  let wsLoopLastTick = 0;
  let wsLoopLagTimer = null;
  function startWsLoopLagMonitor() {
    if (wsLoopLagTimer != null) return;
    wsLoopLastTick = 0;
    wsLoopLagTimer = setInterval(() => {
      const t = performance.now();
      if (wsLoopLastTick > 0 && videoState === "playing") {
        const lag = t - wsLoopLastTick - 50;
        if (lag > 20) wsLoopLagMax = Math.max(wsLoopLagMax, Math.round(lag));
      }
      wsLoopLastTick = t;
    }, 50);
  }
  function stopWsLoopLagMonitor() {
    if (wsLoopLagTimer != null) {
      clearInterval(wsLoopLagTimer);
      wsLoopLagTimer = null;
    }
    wsLoopLagMax = 0;
    wsLoopLastTick = 0;
  }
  // WebSocket audio dédiée : l'audio ne partage plus le socket TCP de la vidéo
  // (une saturation vidéo ou un tunnel lent ne peut plus couper le son).
  let wsAudioSocket = null;
  let wsAudioReconnectTimer = null;
  let wsAdaptivePrev = null;
  let wsThroughputPrev = null;
  let wsKeyframeBackoffUntil = 0;
  let wsLastKeyRequestAt = 0;
  // Borne de latence du VideoDecoder (TK-35) : au-delà de ce seuil de file on
  // abandonne les trames en attente, on réinitialise le décodeur et on attend
  // une image clé (demandée au serveur) pour repartir sur l'image la plus
  // récente. Un appareil qui décode à 30 fps sur un flux à 60 fps ne peut pas
  // suivre ; sans borne, la file grossit de ~0,5 s par seconde. Le seuil de
  // 6 images (~100 ms à 60 fps) borne la latence ; il doit rester atteint
  // 80 ms avant de réinitialiser, pour laisser une rafale tunnel se vider
  // sans jeter la file ni redémarrer l'encodeur ; le cooldown de 300 ms borne
  // les resets pendant un vrai décodeur lent, l'Auto baissant ensuite la charge.
  const WS_DECODE_QUEUE_HIGH_WATER = 6;
  const WS_DECODE_QUEUE_SUSTAIN_MS = 80;
  const WS_DECODE_RESYNC_COOLDOWN_MS = 300;
  const WS_DECODE_KEY_RETRY_MS = 1500;
  // Échantillonnage du contrôleur Auto : 250 ms divise par deux le pire délai
  // de détection d'une congestion réseau ou d'une file décodeur (les seuils de
  // persistance et le minimum d'une seconde entre changements sont inchangés).
  const ADAPTIVE_SAMPLE_INTERVAL_MS = 250;
  let wsVideoConfig = null;
  let wsVideoConfigKey = "";
  let wsPendingFrame = null;
  let wsAwaitKeyframe = false;
  let wsMinRenderTs = 0;
  let wsResyncs = 0;
  let wsSkippedFrames = 0;
  let wsQueuePeak = 0;
  let wsDecoderGraceUntil = 0;
  let wsLastResyncAt = 0;
  let wsQueueGuardEnabled = true;
  let wsQueueHighSince = 0;
  let mobilePresetApplied = false;
  let mobileOrientationTarget = null;
  let mobileOrientationLocked = false;
  let mobileOrientationError = null;
  let fullscreenWasActive = false;
  let lastPadMsgs = new Map();
  let lastPadStates = new Map();
  let padScanAt = 0;
  let padConnected = false;
  let padToastKeys = null;
  let padToastNames = new Map();
  let padOrder = [];
  let padsSnapshot = [];
  let removedPadKeys = new Set();
  let removedPadInfo = new Map();
  let touchPadRemoved = false;
  let padOrderKey = "";
  let localPadKeys = new Map();
  let savedPadOrder = [];
  let serverRoster = [];
  let clientStationId = "";
  let serverStation = null;
  let pcName = "";
  let pcNameManual = false;
  let defaultPcName = "Joueur local";
  let padDrag = null;
  let touchPadManual = null; // null = auto, "on"/"off" = choix manuel persisté
  let touchPadVisible = false;
  let touchPadInitialized = false;
  let touchPadClaimed = false; // vrai seulement après usage réel (ou activation manuelle)
  let touchPadPointers = new Map();
  let touchPadAxes = [0, 0, 0, 0];
  let touchPadButtons = new Array(17).fill(0);
  let touchPadTriggers = [0, 0];
  let lastTouchPadMsg = null;
  let lastTouchPadSlot = null;
  let padStatusKey = "";
  let reconnectTimer = null;
  let reconnectAttempts = 0;
  let reconnectNoticeShown = false;
  let tunnelEnded = false;
  let wantConnection = false;
  let pendingLaunch = null;
  let currentGame = null;
  let replacePreviousGame = null;
  let selectedPath = null;
  let launchInProgress = false;
  let pendingRestart = false;
  let activeGameSettings = null;
  let gameStartedAtMs = null;
  let gameTimer = null;
  let activeQualityMode = null;
  let adaptivePaused = false;
  let adaptiveTimer = null;
  let adaptivePrevStats = null;
  let wsAdaptiveLastPollAt = 0;
  // Déclaré tôt : applySettings() (réglages sauvegardés au chargement) appelle
  // updateQualityEffectiveUi() avant la création du contrôleur adaptatif.
  let adaptiveController = null;
  let lastServerQuality = null;
  let videoState = "idle";
  let videoFrameHandle = null;
  let videoFramePoll = null;
  let videoFramesBaseline = 0;
  let audioMutedByPolicy = false;
  // Overlay de statistiques du flux : désactivé par défaut, préférence locale.
  let streamStatsEnabled = false;
  let streamStatsTimer = null;
  let streamStatsPrev = null;
  let streamStatsHistory = [];
  let streamStatsQueuePeak = 0;
  let ssGraphCtx = null;
  try {
    if (localStorage.getItem("gshine.streamStats") === "1") streamStatsEnabled = true;
  } catch (_) {}
  // TK-50 : son activé par défaut, bouton pour couper (préférence mémorisée).
  let audioEnabled = true;
  try {
    const savedAudio = localStorage.getItem("gshine.audio");
    if (savedAudio === "0") audioEnabled = false;
  } catch (_) {}
  let audioFallbackToastShown = false;
  let userGestureSeen = false;
  let audioBlockedByAutoplay = false;
  let audioUnlockGestureAt = 0;
  let wsAudioLastResumeTry = 0;
  let mobileHeaderHidden = false;
  let mobileHeaderHideTimer = null;
  const MOBILE_HEADER_IDLE_MS = 6000;
  let idleStatusBusy = false;
  let myChatId = null;
  let emojiPaletteOpen = false;
  let unreadChat = 0;
  // Vibrations désactivées par défaut sur mobile (le joueur peut les activer
  // dans Réglages → Manettes ; le choix est alors persisté).
  let rumbleEnabled = !(isMobileDevice() || isMobileLayout());
  let recoveredAfterDrop = false;
  // Map actuator -> timer de renouvellement (ou null) pour les effets longs.
  const activeRumbleActuators = new Map();
  // Chromium valide startDelay + duration <= 5000 ms (au-delà : invalid-parameter).
  // On joue donc les effets longs / continus par tranches renouvelées avant la fin.
  const RUMBLE_CHUNK_MS = 4000;
  // Sur mobile, navigator.vibrate ne module pas l'amplitude et le serveur
  // envoie 60 s pour un effet FF continu : on plafonne à une courte impulsion.
  const TOUCH_VIBRATION_MAX_MS = 300;
  let touchVibrationActive = false;
  let touchVibrationRemaining = 0;
  let touchVibrationLastPattern = 0;
  const rumbleDiag = {
    calls: 0,
    touchVibrations: 0,
    plays: 0,
    renewals: 0,
    stops: 0,
    lastSlot: null,
    lastEffect: null,
    lastParams: null,
    lastResult: null,
    lastError: null,
    padError: null,
    lastAt: 0,
    legacyNoticeShown: false,
    browserNoticeShown: false,
  };
  const QUALITY_LABELS = {
    low: "Basse",
    medium: "Moyenne",
    high: "Haute",
    veryhigh: "Très haute",
    auto: "Auto",
  };
  const TOAST_MAX = 3;
  const TOAST_DURATION_MS = 4500;
  let notificationsEnabled = true;
  try {
    if (localStorage.getItem("gshine.notifications") === "0") notificationsEnabled = false;
  } catch (_) {}
  const TOAST_EXIT_MS = 220;
  const toastItems = new Map();
  let toastSeq = 0;

  // ----- Vibration (jeu -> manette virtuelle -> WS rumble -> manette physique) -----
  function rumbleError(act, slot, err) {
    const text = err && (err.name || err.message) ? `${err.name || "Error"}: ${err.message || err}` : String(err);
    rumbleDiag.lastError = text;
    rumbleDiag.lastSlot = slot;
    rumbleDiag.lastAt = Date.now();
    return text;
  }

  function clearRumbleRenewal(act) {
    const timer = activeRumbleActuators.get(act);
    if (timer != null) clearTimeout(timer);
    activeRumbleActuators.delete(act);
  }

  function stopActuator(act) {
    if (!act) return;
    clearRumbleRenewal(act);
    rumbleDiag.stops += 1;
    let didReset = false;
    try {
      if (typeof act.reset === "function") {
        const res = act.reset();
        didReset = true;
        if (res && typeof res.then === "function") {
          Promise.resolve(res).catch((err) => {
            rumbleDiag.lastError = String(err && err.message ? err.message : err);
          });
        }
      }
    } catch (_) {}
    if (didReset) return;
    try {
      if (typeof act.pulse === "function" && typeof act.playEffect !== "function") {
        // API haptique héritée de Firefox (Gamepad.hapticActuators[].pulse).
        const res = act.pulse(0, 1);
        if (res && typeof res.catch === "function") res.catch(() => {});
        return;
      }
      if (typeof act.playEffect === "function") {
        const res = act.playEffect("dual-rumble", {
          startDelay: 0,
          duration: 1,
          strongMagnitude: 0,
          weakMagnitude: 0,
        });
        if (res && typeof res.then === "function") res.catch(() => {});
      }
    } catch (_) {}
  }

  let touchVibrateTimer = null;
  function stopTouchVibration() {
    if (touchVibrateTimer) {
      clearTimeout(touchVibrateTimer);
      touchVibrateTimer = null;
    }
    touchVibrationActive = false;
    touchVibrationRemaining = 0;
    if (touchVibrationSupported()) {
      try { navigator.vibrate(0); } catch (_) {}
    }
  }
  function touchVibrationSupported() {
    return typeof navigator !== "undefined" && typeof navigator.vibrate === "function";
  }
  function isTouchPadRumbleSlot(slot) {
    if (serverRoster.length) {
      return serverRoster.some(
        (e) => e && e.slot === slot && e.station_id === clientStationId && e.key === "touchpad"
      );
    }
    return touchPadEffectiveVisible() && touchPadSlot() === slot;
  }
  function playTouchVibration(slot, strong, weak, duration) {
    if (!touchVibrationSupported()) {
      rumbleDiag.padError = "navigator.vibrate absent (vibrations mobiles indisponibles)";
      return false;
    }
    const amp = Math.max(strong, weak);
    if (amp <= 0 || duration <= 0) {
      stopTouchVibration();
      return true;
    }
    if (touchVibrateTimer) {
      clearTimeout(touchVibrateTimer);
      touchVibrateTimer = null;
    }
    const chunk = Math.max(20, Math.min(TOUCH_VIBRATION_MAX_MS, Math.round(duration)));
    touchVibrationActive = true;
    touchVibrationRemaining = 0;
    touchVibrationLastPattern = chunk;
    rumbleDiag.touchVibrations += 1;
    rumbleDiag.lastSlot = slot;
    rumbleDiag.lastEffect = "touch-vibrate";
    rumbleDiag.lastParams = { duration, value: amp };
    rumbleDiag.lastAt = Date.now();
    try {
      navigator.vibrate(chunk);
      rumbleDiag.lastResult = chunk;
      rumbleDiag.lastError = null;
    } catch (err) {
      rumbleDiag.lastError = String(err && err.message ? err.message : err);
      touchVibrationActive = false;
      return false;
    }
    touchVibrateTimer = setTimeout(() => {
      touchVibrateTimer = null;
      touchVibrationActive = false;
    }, chunk + 30);
    return true;
  }
  function stopAllRumbles() {
    stopTouchVibration();
    const seen = new Set();
    for (const act of Array.from(activeRumbleActuators.keys())) {
      if (!seen.has(act)) {
        seen.add(act);
        stopActuator(act);
      }
    }
    activeRumbleActuators.clear();
    for (const gp of padsSnapshot) {
      const act = gp && gp.vibrationActuator;
      if (act && !seen.has(act)) {
        seen.add(act);
        stopActuator(act);
      }
    }
  }

  function localPadIndexForSlot(slot) {
    if (serverRoster.length) {
      const entry = serverRoster.find((e) => e && e.slot === slot);
      if (entry) {
        if (entry.station_id !== clientStationId || entry.key === "touchpad") return undefined;
        for (const [idx, key] of localPadKeys.entries()) {
          if (key === entry.key) return idx;
        }
        return undefined;
      }
    }
    return padOrder[slot - 1];
  }

  function rumbleTargetForSlot(slot) {
    const idx = localPadIndexForSlot(slot);
    if (idx === undefined) {
      return { act: null, reason: `slot ${slot} non mappé sur ce poste` };
    }
    let gp = padsSnapshot.find((p) => p && p.index === idx);
    if (!gp && navigator.getGamepads) {
      gp = Array.from(navigator.getGamepads()).find((p) => p && p.index === idx && p.connected);
    }
    if (!gp) return { act: null, reason: `manette locale index ${idx} introuvable` };
    let act = gp.vibrationActuator;
    if (!act) {
      // Firefox/Zen n'expose pas vibrationActuator/playEffect (API W3C
      // récente) mais seulement l'ancien Gamepad.hapticActuators[].pulse().
      let legacy = null;
      try {
        const list = gp.hapticActuators ? Array.from(gp.hapticActuators) : [];
        legacy = list.find((a) => a && typeof a.pulse === "function") || null;
      } catch (_) {}
      if (legacy) {
        return { act: legacy, effectType: "pulse", idx, legacy: true };
      }
      return { act: null, reason: "vibrationActuator absent (manette ou navigateur sans haptique)" };
    }
    if (typeof act.playEffect !== "function") {
      return { act: null, reason: "playEffect indisponible sur l'actuateur" };
    }
    const effects = (() => {
      try {
        return act.effects ? Array.from(act.effects) : null;
      } catch (_) {
        return null;
      }
    })();
    let effectType = "dual-rumble";
    if (effects && effects.length) {
      if (effects.includes("dual-rumble")) effectType = "dual-rumble";
      else if (effects.includes("trigger-rumble")) effectType = "trigger-rumble";
      else {
        return { act: null, reason: `effets haptiques non supportés : ${effects.join(",")}` };
      }
    } else if (act.type === "trigger-rumble") {
      effectType = "trigger-rumble";
    }
    return { act, effectType, idx, effects };
  }

  function rumbleActuatorForSlot(slot) {
    return rumbleTargetForSlot(slot).act;
  }

  function playRumbleChunk(act, slot, effectType, strong, weak, remaining, renewal) {
    const duration = Math.max(1, Math.min(Math.round(remaining), RUMBLE_CHUNK_MS));
    const legacyPulse = effectType === "pulse";
    const pulseValue = Math.max(strong, weak);
    const params = legacyPulse
      ? { duration, value: pulseValue }
      : effectType === "trigger-rumble"
        ? { startDelay: 0, duration, leftTrigger: strong, rightTrigger: weak }
        : { startDelay: 0, duration, strongMagnitude: strong, weakMagnitude: weak };
    rumbleDiag.calls += 1;
    rumbleDiag.plays += 1;
    rumbleDiag.lastSlot = slot;
    rumbleDiag.lastEffect = effectType;
    rumbleDiag.lastParams = Object.assign({}, params);
    rumbleDiag.lastAt = Date.now();
    if (renewal) rumbleDiag.renewals += 1;
    let res;
    try {
      res = legacyPulse ? act.pulse(pulseValue, duration) : act.playEffect(effectType, params);
    } catch (err) {
      rumbleError(act, slot, err);
      clearRumbleRenewal(act);
      return false;
    }
    activeRumbleActuators.set(act, null);
    if (res && typeof res.then === "function") {
      Promise.resolve(res)
        .then((result) => {
          rumbleDiag.lastResult = result;
          if (legacyPulse) {
            rumbleDiag.lastError = result === false ? "pulse: refusé" : null;
          } else if (result && result !== "complete" && result !== "preempted") {
            rumbleDiag.lastError = "playEffect: " + result;
          } else {
            rumbleDiag.lastError = null;
          }
        })
        .catch((err) => {
          rumbleError(act, slot, err);
        });
    }
    if (remaining > duration) {
      const nextRemaining = remaining - duration;
      const timer = setTimeout(() => {
        if (!rumbleEnabled || !activeRumbleActuators.has(act)) return;
        playRumbleChunk(act, slot, effectType, strong, weak, nextRemaining, true);
      }, Math.max(50, duration - 250));
      activeRumbleActuators.set(act, timer);
    }
    return true;
  }

  function applyRumble(msg) {
    if (!rumbleEnabled || !msg) return;
    if (typeof msg.slot === "boolean") return;
    const slot = Math.trunc(Number(msg.slot));
    if (!Number.isFinite(slot) || slot < 1) return;
    const strong = Math.max(0, Math.min(1, Number(msg.strong) || 0));
    const weak = Math.max(0, Math.min(1, Number(msg.weak) || 0));
    const duration = Math.max(0, Math.round(Number(msg.duration) || 0));
    const touchTarget = isTouchPadRumbleSlot(slot);
    const target = touchPadEffectiveVisible() && touchTarget ? { act: null, reason: "tactile" } : rumbleTargetForSlot(slot);
    if (touchTarget && touchVibrationSupported()) {
      rumbleDiag.padError = null;
      playTouchVibration(slot, strong, weak, duration);
      return;
    }
    if (!target.act) {
      if (touchTarget) {
        rumbleDiag.padError = "navigator.vibrate absent (vibrations mobiles indisponibles)";
        rumbleDiag.lastSlot = slot;
        return;
      }
      rumbleDiag.padError = target.reason;
      rumbleDiag.lastSlot = slot;
      if (target.reason && target.reason.includes("vibrationActuator absent") && !rumbleDiag.browserNoticeShown) {
        rumbleDiag.browserNoticeShown = true;
        notifyToast("Ce navigateur n'expose pas les vibrations de manette (ouvrir Gshine dans Chromium).", {
          title: "Vibrations indisponibles",
          kind: "info",
          duration: 6000,
        });
      }
      return;
    }
    rumbleDiag.padError = null;
    if ((strong === 0 && weak === 0) || duration <= 0) {
      stopActuator(target.act);
      return;
    }
    if (target.legacy && !rumbleDiag.legacyNoticeShown) {
      rumbleDiag.legacyNoticeShown = true;
      notifyToast("Firefox/Zen n'émet pas encore de vibrations sur Linux : ouvrir Gshine dans Chromium pour vibrer.", {
        title: "Vibrations",
        kind: "info",
        duration: 6000,
      });
    }
    playRumbleChunk(target.act, slot, target.effectType, strong, weak, duration, false);
  }

  function initRumbleToggle() {
    try {
      const saved =
        localStorage.getItem("gshine.rumble") ?? localStorage.getItem("lgpWebstream.rumble");
      if (saved === "0") rumbleEnabled = false;
      else if (saved === "1") rumbleEnabled = true;
    } catch (_) {}
    if (rumbleToggleEl) rumbleToggleEl.checked = rumbleEnabled;
  }

  initRumbleToggle();
  if (rumbleToggleEl) {
    rumbleToggleEl.addEventListener("change", () => {
      rumbleEnabled = !!rumbleToggleEl.checked;
      if (!rumbleEnabled) {
        stopAllRumbles();
        notifyToast("Les vibrations du jeu ne sont plus transmises au navigateur.", {
          title: "Vibration désactivée",
          kind: "info",
        });
      }
      try {
        localStorage.setItem("gshine.rumble", rumbleEnabled ? "1" : "0");
      } catch (_) {}
    });
  }

  // ----- Clavier / souris (focus vidéo, pointeur libre, messages WS dédiés) -----
  let inputEnabled = true;
  let heldKeys = new Set();
  let heldButtons = new Set();
  let pendingAbs = null;
  let moveRaf = 0;
  let lastKeySent = null;
  let lastMouseSent = null;


  function isTextEntry(el) {
    if (!el || !el.tagName) return false;
    const tag = el.tagName.toUpperCase();
    if (tag === "TEXTAREA" || tag === "SELECT" || !!el.isContentEditable) return true;
    if (tag === "INPUT") {
      const type = (el.type || "text").toLowerCase();
      return !["checkbox", "radio", "button", "submit", "reset", "range", "file", "color"].includes(type);
    }
    return false;
  }

  function activeSurface() {
    return wsCanvas || video;
  }

  function inputCapturing() {
    return inputEnabled && document.activeElement === activeSurface();
  }

  function canAutoFocusGameSurface() {
    if (document.pointerLockElement) return false;
    const ae = document.activeElement;
    if (!ae || ae === document.body || ae === document.documentElement) return true;
    if (isTextEntry(ae)) return false;
    return ae.id === "launchBtn" || !!(ae.classList && ae.classList.contains("game-launch-btn"));
  }

  function focusGameSurfaceForInput() {
    if (!inputEnabled || !canAutoFocusGameSurface()) return false;
    const surface = activeSurface();
    if (!surface) return false;
    try { surface.focus({ preventScroll: true }); } catch (_) { return false; }
    return document.activeElement === surface;
  }

  function inputWsOpen() {
    return !!(ws && ws.readyState === WebSocket.OPEN);
  }

  // Rectangle du canvas mis en cache (invalidation par ResizeObserver +
  // redimensionnement/plein écran) : les événements souris bruts
  // (pointerrawupdate, jusqu'à 1000 Hz) ne doivent pas chacun forcer une
  // lecture de layout getBoundingClientRect sur le thread principal.
  let surfaceRectCache = null;
  let surfaceRectObserver = null;
  function invalidateSurfaceRect() {
    surfaceRectCache = null;
  }
  function surfaceBoxRect(surface) {
    if (!surface) return null;
    if (surfaceRectCache && surfaceRectCache.surface === surface) {
      return surfaceRectCache.rect;
    }
    const raw = surface.getBoundingClientRect();
    const rect = { left: raw.left, top: raw.top, width: raw.width, height: raw.height };
    surfaceRectCache = { surface, rect };
    if (typeof ResizeObserver === "function") {
      if (!surfaceRectObserver) {
        surfaceRectObserver = new ResizeObserver(invalidateSurfaceRect);
      }
      surfaceRectObserver.disconnect();
      surfaceRectObserver.observe(surface);
    }
    return rect;
  }
  window.addEventListener("resize", invalidateSurfaceRect);
  window.addEventListener("orientationchange", invalidateSurfaceRect);
  window.addEventListener("scroll", invalidateSurfaceRect, true);
  document.addEventListener("fullscreenchange", invalidateSurfaceRect);

  // Zone réellement affichée de la vidéo (object-fit: contain, letterboxing).
  function contentRect() {
    const surface = activeSurface();
    const rect = surfaceBoxRect(surface);
    if (!rect || !rect.width || !rect.height) return { left: 0, top: 0, width: 0, height: 0 };
    const vw = (surface === video ? video.videoWidth : wsVideoWidth) || rect.width || 16;
    const vh = (surface === video ? video.videoHeight : wsVideoHeight) || rect.height || 9;
    const ar = vw / vh;
    let cw, ch;
    if (rect.width / rect.height > ar) {
      ch = rect.height;
      cw = ch * ar;
    } else {
      cw = rect.width;
      ch = cw / ar;
    }
    return {
      left: rect.left + (rect.width - cw) / 2,
      top: rect.top + (rect.height - ch) / 2,
      width: cw,
      height: ch,
    };
  }

  let pointerLockActive = false;
  let lastRawPointerAt = 0;
  let pointerLockError = null;
  let pointerLockIgnoreErrorUntil = 0;
  let pointerLockButtons = 0;
  let pointerLockSpikesDropped = 0;
  // Sous Pointer Lock, un clic sur un bouton supplémentaire (clic droit
  // maintenu + clic gauche) peut produire un pointermove/pointerrawupdate
  // avec un mouvementX/Y aberrant (coordonnées du curseur ou demi-fenêtre) :
  // le curseur de visée du jeu saute alors en haut à gauche. On ignore le
  // mouvement des événements qui changent l'état des boutons et les sauts
  // invraisemblables.
  const POINTER_LOCK_SPIKE_MIN_PX = 200;
  function pointerLockMovementIsSpike(ev, dx, dy) {
    const buttons = typeof ev.buttons === "number" ? ev.buttons : 0;
    if (buttons !== pointerLockButtons) {
      pointerLockButtons = buttons;
      return true;
    }
    const maxX = Math.max(POINTER_LOCK_SPIKE_MIN_PX, (window.innerWidth || 0) / 4);
    const maxY = Math.max(POINTER_LOCK_SPIKE_MIN_PX, (window.innerHeight || 0) / 4);
    return Math.abs(dx) > maxX || Math.abs(dy) > maxY;
  }
  function updateMouseGrabUi() {
    if (!mouseGrabBtnEl) return;
    mouseGrabBtnEl.setAttribute("aria-pressed", pointerLockActive ? "true" : "false");
    const label = pointerLockActive
      ? "Libérer la souris (Échap)"
      : "Mode souris réel (capture)";
    mouseGrabBtnEl.setAttribute("aria-label", label);
    mouseGrabBtnEl.title = pointerLockActive ? label : "Mode souris réel (capture, Échap pour libérer)";
    mouseGrabBtnEl.disabled = !inputWsOpen() && !pointerLockActive;
  }
  function releasePointerLock(reason = "") {
    if (!pointerLockActive && !document.pointerLockElement) return;
    if (reason) pointerLockError = null;
    try { document.exitPointerLock && document.exitPointerLock(); } catch (_) {}
  }
  function requestPointerLockMode() {
    if (document.pointerLockElement) {
      releasePointerLock();
      return false;
    }
    const surface = activeSurface();
    if (!inputEnabled || !surface || !inputWsOpen()) {
      notifyToast("Connecte d'abord le flux pour activer le mode souris réel.", {
        title: "Mode souris réel",
        kind: "info",
      });
      return false;
    }
    if (typeof surface.requestPointerLock !== "function") {
      pointerLockError = "requestPointerLock indisponible";
      notifyToast("Capture souris indisponible dans ce navigateur.", {
        title: "Mode souris réel",
        kind: "error",
      });
      updateMouseGrabUi();
      return false;
    }
    try { surface.focus({ preventScroll: true }); } catch (_) {}
    const fail = (err) => {
      pointerLockError = String(err && err.message ? err.message : err);
      notifyToast("Capture souris refusée : " + pointerLockError, { title: "Mode souris réel", kind: "error" });
      updateMouseGrabUi();
    };
    // Souris brute sans accélération système si le navigateur le permet ;
    // sinon repli silencieux sur la capture standard. L'échec transitoire de
    // la première demande déclenche un `pointerlockerror` même quand le repli
    // réussit : on n'affiche pas de toast pour cette erreur intermédiaire.
    pointerLockIgnoreErrorUntil = performance.now() + 800;
    const attempt = (options, allowFallback) => {
      let res;
      try {
        res = options ? surface.requestPointerLock(options) : surface.requestPointerLock();
      } catch (err) {
        if (allowFallback) {
          pointerLockIgnoreErrorUntil = performance.now() + 800;
          return attempt(null, false);
        }
        fail(err);
        return false;
      }
      if (res && typeof res.then === "function") {
        res.catch((err) => {
          if (allowFallback) {
            pointerLockIgnoreErrorUntil = performance.now() + 800;
            attempt(null, false);
          } else {
            fail(err);
          }
        });
      }
      return true;
    };
    return attempt({ unadjustedMovement: true }, true);
  }
  if (mouseGrabBtnEl) {
    mouseGrabBtnEl.addEventListener("click", () => requestPointerLockMode());
  }
  document.addEventListener("pointerlockchange", () => {
    const el = document.pointerLockElement;
    pointerLockActive = !!el && (el === video || el === wsCanvas);
    lastRawPointerAt = 0;
    pointerLockButtons = 0;
    if (pointerLockActive) pointerLockIgnoreErrorUntil = 0;
    armGameCursorHideTimer();
    if (!pointerLockActive) {
      heldButtons.forEach((b) => sendMouseButton(b, false));
      heldButtons = new Set();
      pendingAbs = null;
    }
    updateMouseGrabUi();
  });
  document.addEventListener("pointerlockerror", () => {
    pointerLockError = "pointerlockerror";
    pointerLockActive = false;
    lastRawPointerAt = 0;
    updateMouseGrabUi();
    if (performance.now() < pointerLockIgnoreErrorUntil) return;
    notifyToast("Impossible de capturer la souris.", { title: "Mode souris réel", kind: "error" });
  });
  window.addEventListener("blur", () => { if (pointerLockActive) releasePointerLock(); });
  document.addEventListener("visibilitychange", () => {
    if (document.hidden && pointerLockActive) releasePointerLock();
  });

  function releaseAllInputs() {
    if (inputWsOpen()) {
      for (const code of heldKeys) {
        sendInputMsg({ t: "key", code, down: false });
      }
      for (const button of heldButtons) {
        sendInputMsg({ t: "mouse", kind: "button", button, down: false });
      }
      ws.send(JSON.stringify({ t: "input_reset" }));
    }
    heldKeys = new Set();
    heldButtons = new Set();
    pointerLockButtons = 0;
    pendingAbs = null;
    releaseTouchPadPointers(true);
  }

  const MOUSE_MOVE_MIN_INTERVAL_MS = 1;
  let mouseMoveTimer = 0;
  function clearMouseMoveScheduled() {
    if (mouseMoveTimer) {
      clearTimeout(mouseMoveTimer);
      mouseMoveTimer = 0;
    }
    if (moveRaf) {
      cancelAnimationFrame(moveRaf);
      moveRaf = 0;
    }
  }
  function flushMouseMove() {
    clearMouseMoveScheduled();
    if (!inputWsOpen() || !pendingAbs) {
      pendingAbs = null;
      return;
    }
    const abs = pendingAbs;
    pendingAbs = null;
    sendInputMsg({ t: "mouse", kind: "move", abs });
    lastMouseSent = { kind: "move", abs, ts: Date.now() };
  }

  function flushMouseMoveNow() {
    flushMouseMove();
  }

  function scheduleMouseMove() {
    // Latence minimale : envoyer tout de suite si le dernier mouvement date
    // d'au moins MOUSE_MOVE_MIN_INTERVAL_MS, sinon regrouper jusqu'à la fin de
    // ce court délai (au lieu d'attendre le prochain requestAnimationFrame,
    // ~8–16 ms).
    const last =
      lastMouseSent && lastMouseSent.kind === "move" ? lastMouseSent.ts : 0;
    const elapsed = Date.now() - last;
    if (elapsed >= MOUSE_MOVE_MIN_INTERVAL_MS) {
      flushMouseMove();
      return;
    }
    if (!mouseMoveTimer && !moveRaf) {
      mouseMoveTimer = setTimeout(() => {
        mouseMoveTimer = 0;
        flushMouseMove();
      }, MOUSE_MOVE_MIN_INTERVAL_MS - elapsed);
    }
  }

  function sendMouseButton(button, down) {
    if (!inputWsOpen()) return;
    sendInputMsg({ t: "mouse", kind: "button", button, down });
    lastMouseSent = { kind: "button", button, down, ts: Date.now() };
  }


  function queueAbsFromEvent(ev) {
    const rect = contentRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const nx = Math.max(0, Math.min(1, (ev.clientX - rect.left) / rect.width));
    const ny = Math.max(0, Math.min(1, (ev.clientY - rect.top) / rect.height));
    pendingAbs = [Math.round(nx * 10000) / 10000, Math.round(ny * 10000) / 10000];
  }

  function inputSurfaces() {
    return wsCanvas ? [video, wsCanvas] : [video];
  }

  // Masquage auto du curseur sur la zone de jeu : en lecture, après 2 s sans
  // mouvement souris au-dessus de la vidéo (hors contrôles interactifs), le
  // curseur disparaît ; il réapparaît au premier mouvement/clic/molette ou en
  // quittant la zone. Jamais en pointer lock (déjà masqué nativement), en
  // attente/arrêt, ni quand le pointeur est sur l'interface.
  const GAME_CURSOR_HIDE_IDLE_MS = 2000;
  const videoWrapEl = document.querySelector(".videoWrap");
  let gameCursorHideTimer = null;
  let gameCursorHidden = false;
  let gameCursorOverArea = false;

  function setGameCursorHidden(hidden) {
    const next = !!hidden;
    if (next === gameCursorHidden) return;
    gameCursorHidden = next;
    if (videoWrapEl) videoWrapEl.classList.toggle("cursor-hidden", next);
  }

  function clearGameCursorHideTimer() {
    if (gameCursorHideTimer != null) {
      clearTimeout(gameCursorHideTimer);
      gameCursorHideTimer = null;
    }
  }

  function gameCursorCanHide() {
    return (
      videoState === "playing" &&
      gameCursorOverArea &&
      !pointerLockActive &&
      !document.hidden
    );
  }

  function armGameCursorHideTimer() {
    clearGameCursorHideTimer();
    if (!gameCursorCanHide()) {
      setGameCursorHidden(false);
      return;
    }
    gameCursorHideTimer = setTimeout(() => {
      gameCursorHideTimer = null;
      if (gameCursorCanHide()) setGameCursorHidden(true);
    }, GAME_CURSOR_HIDE_IDLE_MS);
  }

  function resetGameCursorVisibility() {
    clearGameCursorHideTimer();
    setGameCursorHidden(false);
  }

  function noteGameCursorActivity(ev) {
    if (ev && ev.pointerType && ev.pointerType !== "mouse") return;
    const target = ev && ev.target;
    const interactive =
      target && target.closest
        ? target.closest(
            "#touchPad, #mobileHeaderRevealBtn, #audioBlockedHint, button, a, input, select, textarea"
          )
        : null;
    gameCursorOverArea =
      !!videoWrapEl && !!target && videoWrapEl.contains(target) && !interactive;
    setGameCursorHidden(false);
    armGameCursorHideTimer();
  }

  window.addEventListener("pointermove", noteGameCursorActivity, { passive: true });
  window.addEventListener("pointerdown", noteGameCursorActivity, { passive: true });
  window.addEventListener("wheel", noteGameCursorActivity, { passive: true });
  document.addEventListener("pointerleave", () => {
    gameCursorOverArea = false;
    resetGameCursorVisibility();
  });
  window.addEventListener("blur", () => {
    gameCursorOverArea = false;
    resetGameCursorVisibility();
  });
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      resetGameCursorVisibility();
    } else if (gameCursorOverArea) {
      armGameCursorHideTimer();
    }
  });

  for (const surface of inputSurfaces()) {
    surface.addEventListener("mousedown", (ev) => {
      if (!inputEnabled) return;
      surface.focus({ preventScroll: true });
      if (ev.button >= 0 && ev.button <= 4) {
        if (!pointerLockActive) {
          queueAbsFromEvent(ev);
          flushMouseMoveNow();
        }
        if (!heldButtons.has(ev.button)) {
          heldButtons.add(ev.button);
          sendMouseButton(ev.button, true);
        }
      }
      ev.preventDefault();
    });
  }

  window.addEventListener("mouseup", (ev) => {
    if (!heldButtons.has(ev.button)) return;
    ev.preventDefault();
    heldButtons.delete(ev.button);
    sendMouseButton(ev.button, false);
  });

  for (const surface of inputSurfaces()) {
    surface.addEventListener("click", () => {
      if (!inputEnabled) return;
      surface.focus({ preventScroll: true });
    });

    surface.addEventListener("contextmenu", (ev) => {
      if (inputEnabled) ev.preventDefault();
    });

    surface.addEventListener(
      "wheel",
      (ev) => {
        // Survol de la vidéo = zone de jeu : molette active sans clic préalable
        // (le clavier garde la condition de focus pour ne pas voler la saisie).
        if (!inputEnabled) return;
        ev.preventDefault();
        const dy = ev.deltaY === 0 ? 0 : Math.sign(ev.deltaY) * Math.max(1, Math.min(5, Math.round(Math.abs(ev.deltaY) / 100) || 1));
        const dx = ev.deltaX === 0 ? 0 : Math.sign(ev.deltaX) * Math.max(1, Math.min(5, Math.round(Math.abs(ev.deltaX) / 100) || 1));
        if (!dx && !dy) return;
        if (inputWsOpen()) {
          sendInputMsg({ t: "mouse", kind: "wheel", dx, dy });
          lastMouseSent = { kind: "wheel", dx, dy, ts: Date.now() };
        }
      },
      { passive: false }
    );
  }

  function handlePointerMove(ev) {
    if (ev.pointerType && ev.pointerType !== "mouse") return false;
    if (pointerLockActive) {
      if (!inputEnabled) return false;
      const dx = Number(ev.movementX) || 0;
      const dy = Number(ev.movementY) || 0;
      // Firefox/Zen < correctif (bug 1987671) : pointerrawupdate a
      // movementX/Y = 0 ; ne pas consommer l'événement, laisser mousemove
      // fournir le mouvement relatif (sinon la souris capturée ne bouge plus).
      if (!dx && !dy) return false;
      if (pointerLockMovementIsSpike(ev, dx, dy)) {
        pointerLockSpikesDropped += 1;
        return true;
      }
      if (inputWsOpen()) {
        sendInputMsg({ t: "mouse", kind: "move", rel: [dx, dy] });
        lastMouseSent = { kind: "move", rel: [dx, dy], ts: Date.now() };
      }
      return true;
    }
    // Mouvement souris : dès que le pointeur survole la surface de jeu, même
    // sans focus préalable (un clic n'est plus nécessaire pour que le
    // pointeur du jeu bouge ; le clic reste utile pour le clavier).
    if (!inputEnabled || ev.target !== activeSurface()) return false;
    queueAbsFromEvent(ev);
    scheduleMouseMove();
    return true;
  }

  // pointerrawupdate : événements souris non alignés sur le rAF (dispatchés
  // dès que le périphérique bouge), contrairement à mousemove que le
  // navigateur retarde/coalesce jusqu'au prochain rafraîchissement (~8–16 ms
  // de latence en moins pour viser). Contexte sécurisé requis (HTTPS ou
  // localhost, toujours le cas pour Gshine) ; repli mousemove sinon.
  if ("onpointerrawupdate" in window) {
    window.addEventListener("pointerrawupdate", (ev) => {
      if (handlePointerMove(ev)) lastRawPointerAt = performance.now();
    });
    window.addEventListener("mousemove", (ev) => {
      if (lastRawPointerAt && performance.now() - lastRawPointerAt < 120) return;
      handlePointerMove(ev);
    });
  } else {
    window.addEventListener("mousemove", handlePointerMove);
  }

  window.addEventListener("keydown", (ev) => {
    if (!inputCapturing() || isTextEntry(ev.target)) return;
    if (ev.repeat) {
      ev.preventDefault();
      return;
    }
    if (heldKeys.has(ev.code)) {
      ev.preventDefault();
      return;
    }
    ev.preventDefault();
    heldKeys.add(ev.code);
    lastKeySent = { code: ev.code, down: true, ts: Date.now() };
    if (inputWsOpen()) sendInputMsg({ t: "key", code: ev.code, down: true });
  });

  window.addEventListener("keyup", (ev) => {
    if (!heldKeys.has(ev.code)) return;
    ev.preventDefault();
    heldKeys.delete(ev.code);
    lastKeySent = { code: ev.code, down: false, ts: Date.now() };
    if (inputWsOpen()) sendInputMsg({ t: "key", code: ev.code, down: false });
  });

  window.addEventListener("blur", () => releaseAllInputs());
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) releaseAllInputs();
  });

  // ----- Chat (messages texte échappés via textContent) -----
  function updateChatBadge() {
    const text = unreadChat > 99 ? "99+" : String(unreadChat);
    const hidden = unreadChat <= 0;
    if (chatBadgeEl) {
      chatBadgeEl.textContent = text;
      chatBadgeEl.hidden = hidden;
    }
    if (mobileChatBadgeEl) {
      mobileChatBadgeEl.textContent = text;
      mobileChatBadgeEl.hidden = hidden;
    }
  }

  function scrollChatToBottom() {
    if (chatMessagesEl && chatPanelEl && !chatPanelEl.hidden) {
      chatMessagesEl.scrollTop = chatMessagesEl.scrollHeight;
    }
  }

  function appendChatMessage(msg, countUnread) {
    if (!chatMessagesEl || !msg) return;
    const li = document.createElement("li");
    li.className = "chat-msg";
    if (msg.system) li.classList.add("chat-system");
    if (!msg.system && msg.sender && myChatId && msg.sender === myChatId) li.classList.add("mine");
    if (msg.system) {
      const text = document.createElement("span");
      text.className = "chat-text";
      text.textContent = msg.text || "";
      li.append(text);
    } else {
      const user = document.createElement("span");
      user.className = "chat-user";
      user.textContent = (msg.user || "Anonyme") + " : ";
      const text = document.createElement("span");
      text.className = "chat-text";
      text.textContent = msg.text || "";
      li.append(user, text);
    }
    chatMessagesEl.append(li);
    while (chatMessagesEl.children.length > 100) {
      chatMessagesEl.removeChild(chatMessagesEl.firstChild);
    }
    scrollChatToBottom();
    if (countUnread && chatPanelEl && chatPanelEl.hidden) {
      unreadChat += 1;
      updateChatBadge();
    }
  }

  // ----- Panneaux repliables (liste des jeux / chat) + mémorisation -----
  function readPanelPref(key, fallback) {
    try {
      const val = localStorage.getItem(key);
      if (val === "1") return true;
      if (val === "0") return false;
    } catch (_) {}
    return fallback;
  }

  function writePanelPref(key, open) {
    try {
      localStorage.setItem(key, open ? "1" : "0");
    } catch (_) {}
  }

  const submenuControllers = new Map();
  function closeOtherSubmenus(except, persist = true) {
    for (const [key, ctrl] of submenuControllers) {
      if (key !== except && ctrl.isOpen()) ctrl.setOpen(false, persist);
    }
    // Sur mobile, ouvrir un autre panneau referme la liste des jeux ; sur PC
    // la liste des jeux reste toujours visible.
    if (except !== "games" && gamesPanelOpen && !isDesktopSidebarLayout()) {
      setGamesOpen(false, persist);
    }
    if (except !== "chat" && chatPanelOpen && !isDesktopSidebarLayout()) {
      setChatOpen(false, persist);
    }
  }
  let gamesPanelOpen = isDesktopSidebarLayout()
    ? true
    : readPanelPref("gshine.panels.games", !isMobileLayout());
  let chatPanelOpen = isDesktopSidebarLayout()
    ? true
    : readPanelPref("gshine.panels.chat", false);
  let mobileSheetOpen = false;

  function setMobileSheetOpen(open) {
    mobileSheetOpen = !!open;
    document.body.classList.toggle("mobile-settings-open", mobileSheetOpen);
    if (mobileMenuBtnEl) mobileMenuBtnEl.setAttribute("aria-expanded", mobileSheetOpen ? "true" : "false");
    if (mobileSheetOpen && isMobileLayout()) {
      const ctrl = submenuControllers.get("settings");
      if (ctrl) ctrl.setOpen(true, false);
    }
    updateMobileHeaderAutoHide();
  }
  if (mobileMenuBtnEl) {
    mobileMenuBtnEl.addEventListener("click", () => setMobileSheetOpen(!mobileSheetOpen));
  }
  document.addEventListener("keydown", (ev) => {
    if (ev.key !== "Escape") return;
    if (mobileSheetOpen) {
      setMobileSheetOpen(false);
      return;
    }
    const ctrl = submenuControllers.get("settings");
    if (ctrl && ctrl.isOpen() && isDesktopSidebarLayout()) ctrl.setOpen(false);
  });
  // Fermer le tiroir mobile dès qu'on touche ailleurs que dans le tiroir ou
  // son bouton ⚙ (en capture : les contrôles de la manette tactile appellent
  // preventDefault et certains navigateurs Android n'émettent pas toujours
  // pointerdown sur les zones non interactives). Un élément voile explicite
  // (#mobileSheetBackdrop) couvre aussi la zone hors panneau : le tap y est
  // intercepté et le click suivant avalé pour ne pas actionner un bouton de
  // la manette qui réapparaît sous le doigt.
  let mobileSheetDismissClickGuardUntil = 0;
  window.addEventListener(
    "click",
    (ev) => {
      if (!mobileSheetDismissClickGuardUntil) return;
      if (performance.now() > mobileSheetDismissClickGuardUntil) {
        mobileSheetDismissClickGuardUntil = 0;
        return;
      }
      mobileSheetDismissClickGuardUntil = 0;
      ev.preventDefault();
      ev.stopPropagation();
      ev.stopImmediatePropagation();
    },
    { capture: true }
  );
  const closeMobileSheetOnOutsideTouch = (ev) => {
    if (!mobileSheetOpen) return;
    const t = ev.target;
    if (t && t.closest && t.closest("#headerSheet, #mobileMenuBtn")) return;
    // Hors en-tête (vidéo, manette, voile) : le click synthétique qui suit le
    // relâchement ne doit pas atteindre le contrôle découvert par la fermeture.
    const inHeader = !!(t && t.closest && t.closest("header"));
    if (!inHeader) mobileSheetDismissClickGuardUntil = performance.now() + 450;
    setMobileSheetOpen(false);
  };
  document.addEventListener("pointerdown", closeMobileSheetOnOutsideTouch, { capture: true, passive: true });
  document.addEventListener("touchstart", closeMobileSheetOnOutsideTouch, { capture: true, passive: true });
  const mobileSheetBackdropEl = document.getElementById("mobileSheetBackdrop");
  if (mobileSheetBackdropEl) {
    for (const type of ["pointerdown", "touchstart", "click"]) {
      mobileSheetBackdropEl.addEventListener(type, (ev) => {
        if (!mobileSheetOpen) return;
        if (type === "pointerdown" || type === "touchstart") {
          ev.preventDefault();
          mobileSheetDismissClickGuardUntil = performance.now() + 450;
        }
        ev.stopPropagation();
        setMobileSheetOpen(false);
      });
    }
  }

  function setGamesOpen(open, persist = true) {
    const desktop = isDesktopSidebarLayout();
    gamesPanelOpen = desktop ? true : !!open;
    if (gamesPanelOpen && !desktop) closeOtherSubmenus("games", persist);
    if (gamesPanelEl) gamesPanelEl.hidden = !gamesPanelOpen;
    document.body.classList.toggle("games-closed", !gamesPanelOpen);
    if (toggleGamesBtnEl) {
      // Plus de bouton de liste des jeux : la bascule mobile passe par
      // #mobileGameBtn, et sur PC la liste reste toujours affichée.
      toggleGamesBtnEl.setAttribute("aria-expanded", "true");
      toggleGamesBtnEl.hidden = true;
    }
    if (persist && !desktop) writePanelPref("gshine.panels.games", gamesPanelOpen);
    updateMobileGameButton();
    updateMobileHeaderAutoHide();
  }

  function setChatOpen(open, persist = true, focus = true) {
    chatPanelOpen = !!open;
    if (chatPanelOpen && !isDesktopSidebarLayout()) closeOtherSubmenus("chat", persist);
    document.body.classList.toggle("chat-closed", !chatPanelOpen);
    if (!chatPanelEl) return;
    chatPanelEl.hidden = !chatPanelOpen;
    if (!chatPanelOpen) setEmojiPaletteOpen(false);
    if (chatBtnEl) chatBtnEl.setAttribute("aria-expanded", chatPanelOpen ? "true" : "false");
    if (mobileChatBtnEl) mobileChatBtnEl.setAttribute("aria-expanded", chatPanelOpen ? "true" : "false");
    if (persist) writePanelPref("gshine.panels.chat", chatPanelOpen);
    if (chatPanelOpen) {
      unreadChat = 0;
      updateChatBadge();
      scrollChatToBottom();
      if (focus && chatInputEl) chatInputEl.focus();
    }
    updateMobileHeaderAutoHide();
  }

  if (toggleGamesBtnEl) {
    toggleGamesBtnEl.addEventListener("click", () => {
      setMobileSheetOpen(false);
      setGamesOpen(true);
    });
  }
  const gamesCloseBtn = document.getElementById("gamesCloseBtn");
  if (gamesCloseBtn) {
    gamesCloseBtn.addEventListener("click", () => {
      if (isDesktopSidebarLayout()) return;
      setMobileSheetOpen(false);
      setGamesOpen(false);
    });
  }
  setGamesOpen(gamesPanelOpen, false);
  setChatOpen(chatPanelOpen, false, false);

  // Redimensionnement vertical du chat (desktop) : glisser la poignée en
  // haut du chat pour l'étirer ; ratio mémorisé dans localStorage.
  const CHAT_RATIO_KEY = "gshine.chatRatio";
  const CHAT_RATIO_DEFAULT = 0.4;
  let chatRatio = CHAT_RATIO_DEFAULT;
  try {
    const savedRatio = parseFloat(localStorage.getItem(CHAT_RATIO_KEY) || "");
    if (Number.isFinite(savedRatio) && savedRatio >= 0.15 && savedRatio <= 0.85) {
      chatRatio = savedRatio;
    }
  } catch (_) {}
  function applyChatRatio(ratio) {
    if (!Number.isFinite(ratio)) return;
    chatRatio = Math.max(0.15, Math.min(0.85, ratio));
    if (!isDesktopSidebarLayout()) return;
    const gamesFr = 1;
    const chatFr = chatRatio / (1 - chatRatio);
    document.body.style.gridTemplateRows = `auto minmax(0, ${gamesFr}fr) minmax(0, ${chatFr.toFixed(4)}fr)`;
  }
  function initChatResizer() {
    if (isDesktopSidebarLayout()) applyChatRatio(chatRatio);
    if (!chatResizerEl) return;
    let drag = null;
    const endDrag = (ev) => {
      if (!drag || (ev && ev.pointerId !== undefined && ev.pointerId !== drag.pointerId)) return;
      drag = null;
      chatResizerEl.classList.remove("dragging");
      document.removeEventListener("pointermove", onMove);
      document.removeEventListener("pointerup", endDrag);
      document.removeEventListener("pointercancel", endDrag);
      try { chatResizerEl.releasePointerCapture(drag ? drag.pointerId : ev && ev.pointerId); } catch (_) {}
      try { localStorage.setItem(CHAT_RATIO_KEY, String(chatRatio)); } catch (_) {}
    };
    const onMove = (ev) => {
      if (!drag || ev.pointerId !== drag.pointerId) return;
      ev.preventDefault();
      const dy = ev.clientY - drag.startY;
      const nextH = Math.max(drag.minH, Math.min(drag.maxH, drag.startChatH - dy));
      applyChatRatio(nextH / drag.avail);
    };
    chatResizerEl.addEventListener("pointerdown", (ev) => {
      if (ev.button !== undefined && ev.button !== 0 && ev.pointerType === "mouse") return;
      if (!isDesktopSidebarLayout() || !chatPanelEl) return;
      ev.preventDefault();
      const chatRect = chatPanelEl.getBoundingClientRect();
      const gamesRect = gamesPanelEl ? gamesPanelEl.getBoundingClientRect() : { height: 0 };
      const avail = Math.max(1, chatRect.height + gamesRect.height);
      const minH = Math.min(110, avail - 60);
      const maxH = Math.max(minH, avail - 90);
      drag = {
        pointerId: ev.pointerId,
        startY: ev.clientY,
        startChatH: chatRect.height,
        avail,
        minH,
        maxH,
      };
      chatResizerEl.classList.add("dragging");
      try { chatResizerEl.setPointerCapture(ev.pointerId); } catch (_) {}
      document.addEventListener("pointermove", onMove);
      document.addEventListener("pointerup", endDrag);
      document.addEventListener("pointercancel", endDrag);
    });
    chatResizerEl.addEventListener("dblclick", () => {
      applyChatRatio(CHAT_RATIO_DEFAULT);
      try { localStorage.setItem(CHAT_RATIO_KEY, String(chatRatio)); } catch (_) {}
    });
    chatResizerEl.addEventListener("keydown", (ev) => {
      if (ev.key !== "ArrowUp" && ev.key !== "ArrowDown") return;
      ev.preventDefault();
      applyChatRatio(chatRatio + (ev.key === "ArrowUp" ? 0.05 : -0.05));
      try { localStorage.setItem(CHAT_RATIO_KEY, String(chatRatio)); } catch (_) {}
    });
    window.addEventListener("resize", () => {
      if (isDesktopSidebarLayout()) applyChatRatio(chatRatio);
    });
  }
  initChatResizer();

  if (chatBtnEl) {
    chatBtnEl.addEventListener("click", () => {
      setMobileSheetOpen(false);
      setChatOpen(true);
    });
  }
  if (mobileChatBtnEl) {
    mobileChatBtnEl.addEventListener("click", () => {
      setMobileSheetOpen(false);
      setChatOpen(!chatPanelOpen, true, true);
    });
  }
  if (chatCloseBtn) {
    chatCloseBtn.addEventListener("click", () => setChatOpen(false));
  }
  if (chatFormEl) {
    chatFormEl.addEventListener("submit", (ev) => {
      ev.preventDefault();
      const text = (chatInputEl && chatInputEl.value ? chatInputEl.value : "").trim();
      if (!text) return;
      if (!ws || ws.readyState !== WebSocket.OPEN) {
        setStatus("chat : connexion fermée");
        return;
      }
      const payload = { t: "chat", text, user: pcDisplayName() };
      ws.send(JSON.stringify(payload));
      chatInputEl.value = "";
    });
  }

  // TK-54 : palette d'emojis du chat (PC uniquement, bouton 🙂 en bas).
  const CHAT_EMOJIS = [
    "😀", "😂", "😊", "😍", "😎", "😅", "🤔", "😭", "😡", "😱",
    "🥳", "😴", "👍", "👎", "👏", "🙏", "🔥", "❤️", "🎉", "💯",
    "🎮", "🕹️", "🏆", "⭐", "👋", "🤝", "💡", "🎯", "🚀", "😜",
  ];
  function setEmojiPaletteOpen(open, focusInput = false) {
    emojiPaletteOpen = !!open;
    if (emojiPaletteEl) emojiPaletteEl.hidden = !emojiPaletteOpen;
    if (emojiBtnEl) {
      emojiBtnEl.setAttribute("aria-expanded", emojiPaletteOpen ? "true" : "false");
      emojiBtnEl.setAttribute(
        "aria-label",
        emojiPaletteOpen ? "Fermer les emojis" : "Emojis"
      );
    }
    if (emojiPaletteOpen && chatPanelEl && chatPanelEl.hidden) {
      setChatOpen(true);
    }
    if (focusInput && chatInputEl) chatInputEl.focus();
  }
  function insertChatEmoji(emoji) {
    if (!emoji || !chatInputEl) return;
    const value = chatInputEl.value || "";
    const start = typeof chatInputEl.selectionStart === "number" ? chatInputEl.selectionStart : value.length;
    const end = typeof chatInputEl.selectionEnd === "number" ? chatInputEl.selectionEnd : value.length;
    const next = value.slice(0, start) + emoji + value.slice(end);
    chatInputEl.value = next.slice(0, 500);
    const pos = Math.min(500, start + emoji.length);
    try { chatInputEl.setSelectionRange(pos, pos); } catch (_) {}
    try { chatInputEl.dispatchEvent(new Event("input", { bubbles: true })); } catch (_) {}
  }
  if (emojiPaletteEl) {
    for (const emoji of CHAT_EMOJIS) {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = emoji;
      b.dataset.emoji = emoji;
      b.setAttribute("role", "option");
      b.setAttribute("aria-label", "Emoji " + emoji);
      b.addEventListener("click", () => {
        insertChatEmoji(emoji);
        setEmojiPaletteOpen(false, true);
      });
      emojiPaletteEl.append(b);
    }
  }
  if (emojiBtnEl) {
    emojiBtnEl.addEventListener("click", () => {
      setEmojiPaletteOpen(!emojiPaletteOpen);
      if (emojiPaletteOpen && chatInputEl) chatInputEl.focus();
    });
  }
  document.addEventListener("pointerdown", (ev) => {
    if (!emojiPaletteOpen) return;
    const t = ev.target;
    if (emojiPaletteEl && emojiPaletteEl.contains(t)) return;
    if (emojiBtnEl && emojiBtnEl.contains(t)) return;
    setEmojiPaletteOpen(false);
  });
  document.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape" && emojiPaletteOpen) {
      setEmojiPaletteOpen(false);
      if (chatInputEl) chatInputEl.focus();
    }
  });
  window.__gshineChatEmojiState = () => ({
    open: emojiPaletteOpen,
    count: emojiPaletteEl ? emojiPaletteEl.children.length : 0,
    buttonVisible: emojiBtnEl ? getComputedStyle(emojiBtnEl).display !== "none" : false,
    paletteVisible: emojiPaletteEl
      ? !emojiPaletteEl.hidden && getComputedStyle(emojiPaletteEl).display !== "none"
      : false,
    expanded: emojiBtnEl ? emojiBtnEl.getAttribute("aria-expanded") : null,
    inputValue: chatInputEl ? chatInputEl.value : "",
  });
  window.__lgpWebstreamChatEmojiState = window.__gshineChatEmojiState;

  function setSelectValue(select, value, customLabel) {
    value = String(value);
    if (![...select.options].some((o) => o.value === value)) {
      const opt = document.createElement("option");
      opt.value = value;
      opt.textContent = customLabel ? `${customLabel} (${value})` : value;
      select.append(opt);
    }
    select.value = value;
  }

  const STORAGE_CLIENT_SETTINGS = "gshine.settings";
  let clientSavedSettings = null;
  let serverSettingsPersisted = false;
  let serverSettingsSnapshot = null;
  function normalizeClientSettings(obj) {
    if (!obj || typeof obj !== "object") return null;
    const out = {};
    const fps = Number(obj.fps);
    if (Number.isInteger(fps) && fps >= 1 && fps <= 144) out.fps = fps;
    if (typeof obj.size === "string" && /^\d{3,4}x\d{3,4}$/.test(obj.size)) {
      out.size = obj.size;
      out.max_size = obj.size;
    }
    if (["low", "medium", "high", "auto"].includes(obj.quality)) out.quality = obj.quality;
    if (typeof obj.mangohud === "boolean") out.mangohud = obj.mangohud;
    return Object.keys(out).length ? out : null;
  }
  function loadClientSettings() {
    try {
      return normalizeClientSettings(JSON.parse(localStorage.getItem(STORAGE_CLIENT_SETTINGS) || "null"));
    } catch (_) { return null; }
  }
  function saveClientSettings() {
    try {
      const saved = normalizeClientSettings(currentSettings());
      if (saved) localStorage.setItem(STORAGE_CLIENT_SETTINGS, JSON.stringify(saved));
    } catch (_) {}
  }

  function applySettings(settings, syncQuality = false) {
    if (!settings) return;
    if (settings.fps != null) setSelectValue(fpsSelect, settings.fps);
    if (settings.size) setSelectValue(sizeSelect, settings.size, "Défaut");
    else if (settings.max_size) setSelectValue(sizeSelect, settings.max_size, "Défaut");
    if (settings.quality) {
      setSelectValue(qualitySelect, settings.quality);
      if (syncQuality && qualitySelect) {
        const q = qualitySelect.value;
        if (q === "auto") {
          const wasAuto = activeQualityMode === "auto";
          if (!wasAuto) resetAdaptiveController();
          setActiveQualityMode("auto", !wasAuto);
        } else {
          setActiveQualityMode(null);
        }
      }
    }
    if (settings.mangohud != null && mangoHudToggleEl) {
      mangoHudToggleEl.checked = !!settings.mangohud;
    }
    updateQualityEffectiveUi();
  }

  clientSavedSettings = loadClientSettings();
  if (clientSavedSettings) applySettings(clientSavedSettings);
  window.__gshineClientSettingsState = () => ({
    saved: clientSavedSettings ? Object.assign({}, clientSavedSettings) : null,
    current: currentSettings(),
    serverPersisted: serverSettingsPersisted,
    storage: (() => { try { return localStorage.getItem(STORAGE_CLIENT_SETTINGS); } catch (_) { return null; } })(),
  });
  window.__lgpWebstreamClientSettingsState = window.__gshineClientSettingsState;

  function loadStreamSizeChoice() {
    try {
      const v = localStorage.getItem(STORAGE_STREAM_SIZE);
      if (v && STREAM_SIZE_VALUES.includes(v)) return v;
    } catch (_) {}
    return isMobileDevice() ? MOBILE_DEFAULT_SETTINGS.stream_size : "auto";
  }
  let streamSizeChoice = loadStreamSizeChoice();
  if (streamSizeSelect) streamSizeSelect.value = streamSizeChoice;
  function loadStreamFpsChoice() {
    try {
      const v = localStorage.getItem(STORAGE_STREAM_FPS);
      if (v && STREAM_FPS_VALUES.includes(v)) return v;
    } catch (_) {}
    return "auto";
  }
  let streamFpsChoice = loadStreamFpsChoice();
  if (streamFpsSelect) streamFpsSelect.value = streamFpsChoice;
  function sendStreamSize() {
    if (!ws || ws.readyState !== WebSocket.OPEN) return false;
    ws.send(JSON.stringify({ t: "stream_size", size: streamSizeChoice }));
    return true;
  }
  function sendStreamFps() {
    if (!ws || ws.readyState !== WebSocket.OPEN) return false;
    ws.send(JSON.stringify({ t: "stream_fps", fps: streamFpsChoice }));
    return true;
  }
  function sendStreamStatsFlag() {
    if (!ws || ws.readyState !== WebSocket.OPEN) return false;
    ws.send(JSON.stringify({ t: "stream_stats", enabled: !!streamStatsEnabled }));
    return true;
  }

  // Mesure « Entrées » : une sonde par seconde maxi, uniquement quand les
  // stats du flux sont affichées, glissée dans un vrai message d'entrée. Le
  // serveur répond `input_ack` avec l'heure de réception et la durée
  // d'injection ; on en déduit réseau aller + traitement serveur.
  function maybeAttachInputProbe(msg) {
    if (!streamStatsEnabled) return false;
    const now = Date.now();
    if (wsInputProbePending) {
      if (now - wsInputProbePending.t0 > 2000) wsInputProbePending = null;
      else return false;
    }
    if (now - wsInputProbeLastAt < 1000) return false;
    wsInputProbeLastAt = now;
    const id = ++wsInputProbeSeq;
    msg._p = id;
    wsInputProbePending = { id, t0: now };
    return true;
  }

  function sendInputMsg(msg) {
    if (!ws || ws.readyState !== WebSocket.OPEN) return false;
    maybeAttachInputProbe(msg);
    ws.send(JSON.stringify(msg));
    return true;
  }

  function sendInputString(raw) {
    if (!ws || ws.readyState !== WebSocket.OPEN) return false;
    if (streamStatsEnabled && !wsInputProbePending) {
      try {
        const obj = JSON.parse(raw);
        if (maybeAttachInputProbe(obj)) {
          ws.send(JSON.stringify(obj));
          return true;
        }
      } catch (_) {}
    }
    ws.send(raw);
    return true;
  }

  function handleInputAck(msg) {
    const id = Number(msg.p);
    if (!wsInputProbePending || wsInputProbePending.id !== id) return;
    const t0 = wsInputProbePending.t0;
    wsInputProbePending = null;
    if (wsClockOffsetMs == null) return;
    const serverTs = Number(msg.ts);
    const applyMs = Number(msg.apply_ms);
    if (!Number.isFinite(serverTs)) return;
    const oneWay = serverTs - (t0 + wsClockOffsetMs);
    if (!Number.isFinite(oneWay) || oneWay < -50 || oneWay > 2000) return;
    const total = Math.max(0, oneWay) + (Number.isFinite(applyMs) ? Math.max(0, applyMs) : 0);
    wsInputLatencySamples.push(total);
    if (wsInputLatencySamples.length > 30) wsInputLatencySamples.shift();
  }
  function sendAudioEnabled() {
    const audioSock =
      wsAudioSocket && wsAudioSocket.readyState === WebSocket.OPEN ? wsAudioSocket : null;
    const target = audioSock || (ws && ws.readyState === WebSocket.OPEN ? ws : null);
    if (!target) return false;
    target.send(JSON.stringify({ t: "audio", enabled: !!audioEnabled }));
    return true;
  }
  if (streamSizeSelect) {
    streamSizeSelect.addEventListener("change", () => {
      streamSizeChoice = STREAM_SIZE_VALUES.includes(streamSizeSelect.value)
        ? streamSizeSelect.value
        : "auto";
      try { localStorage.setItem(STORAGE_STREAM_SIZE, streamSizeChoice); } catch (_) {}
      sendStreamSize();
      updateQualityEffectiveUi();
    });
  }
  if (streamFpsSelect) {
    streamFpsSelect.addEventListener("change", () => {
      streamFpsChoice = STREAM_FPS_VALUES.includes(streamFpsSelect.value)
        ? streamFpsSelect.value
        : "auto";
      try { localStorage.setItem(STORAGE_STREAM_FPS, streamFpsChoice); } catch (_) {}
      sendStreamFps();
    });
  }

  function maybeApplyMobilePreset(data) {
    if (mobilePresetApplied || !isMobileDevice()) return false;
    // Un choix explicite enregistré sur cet appareil reste respecté.
    try {
      if (localStorage.getItem(STORAGE_STREAM_SIZE)) return false;
    } catch (_) {}
    // Ne touche pas aux réglages partagés (jeu/qualité) et n'impose plus de
    // plafond de flux 720p : laisse le flux Auto (adaptatif par spectateur).
    streamSizeChoice = MOBILE_DEFAULT_SETTINGS.stream_size;
    if (streamSizeSelect) streamSizeSelect.value = streamSizeChoice;
    mobilePresetApplied = true;
    if (ws && ws.readyState === WebSocket.OPEN) sendStreamSize();
    return true;
  }

  function settingsEqual(a, b) {
    if (!a || !b) return false;
    return (
      Number(a.fps) === Number(b.fps) &&
      String(a.size || "") === String(b.size || "") &&
      String(a.quality || "") === String(b.quality || "") &&
      !!a.mangohud === !!b.mangohud
    );
  }

  let lastSettingsPatch = null;
  function sendSettingsPatch(patch) {
    saveClientSettings();
    clientSavedSettings = loadClientSettings();
    if (!ws || ws.readyState !== WebSocket.OPEN) return false;
    lastSettingsPatch = Object.assign({}, patch);
    ws.send(JSON.stringify({ t: "settings", ...patch }));
    return true;
  }

  function settingsAppliedSummary(st, patch, active) {
    const ql = QUALITY_LABELS[st.quality] || st.quality;
    const p = patch && typeof patch === "object" ? patch : null;
    const keys = p ? Object.keys(p) : [];
    if (keys.length) {
      const parts = [];
      if (keys.includes("mangohud")) {
        const on = active && active.mangohud != null ? !!active.mangohud : !!st.mangohud;
        return {
          title: "MangoHud",
          text: on ? "Perfs du jeu affichées" : "Perfs du jeu masquées",
        };
      }
      if (keys.includes("quality")) parts.push(`qualité ${ql}`);
      if (keys.includes("fps")) parts.push(`${st.fps} fps`);
      if (keys.includes("size") || keys.includes("max_size")) parts.push(st.size);
      if (parts.length) return { title: "Réglages appliqués", text: parts.join(" · ") };
    }
    return { title: "Réglages appliqués", text: `${st.fps} fps · ${st.size} · qualité ${ql}` };
  }

  function pendingSummary(settings, active) {
    if (!settings) return "";
    const parts = [];
    if (!active || Number(settings.fps) !== Number(active.fps)) {
      parts.push(`${settings.fps} fps`);
    }
    if (!active || settings.size !== active.size) parts.push(settings.size);
    if (!active || !!settings.mangohud !== !!active.mangohud) {
      parts.push(settings.mangohud ? "MangoHud activé" : "MangoHud désactivé");
    }
    if (!parts.length) {
      parts.push(`${settings.fps} fps`, settings.size);
      if (settings.mangohud) parts.push("MangoHud");
    }
    return parts.join(" · ");
  }

  function setPendingSettings(settings, pending, active) {
    pendingRestart = !!pending;
    if (pendingSettingsEl) {
      if (pendingRestart && settings) {
        pendingSettingsEl.textContent = "En attente : " + pendingSummary(settings, active);
        pendingSettingsEl.hidden = false;
      } else {
        pendingSettingsEl.hidden = true;
        pendingSettingsEl.textContent = "";
      }
    }
    if (applyRestartBtn) {
      applyRestartBtn.hidden = !pendingRestart;
      applyRestartBtn.disabled = !pendingRestart || launchInProgress;
    }
  }

  function currentSettings() {
    const size = sizeSelect.value;
    return {
      fps: parseInt(fpsSelect.value, 10) || 30,
      size,
      max_size: size,
      quality: qualitySelect.value,
      mangohud: !!(mangoHudToggleEl && mangoHudToggleEl.checked),
    };
  }

  // ----- Qualité adaptative Auto (TK-17) : contrôleur RTT/MACCA côté page -----
  function ensureQualityMeterBars() {
    if (!qualityEffectiveEl) return [];
    let bars = Array.from(qualityEffectiveEl.querySelectorAll(".qBar"));
    if (bars.length !== 4) {
      qualityEffectiveEl.textContent = "";
      bars = [];
      for (let i = 0; i < 4; i++) {
        const b = document.createElement("span");
        b.className = "qBar";
        b.setAttribute("aria-hidden", "true");
        qualityEffectiveEl.append(b);
        bars.push(b);
      }
    }
    return bars;
  }

  function updateQualityEffectiveUi() {
    if (!qualityEffectiveEl) return;
    const mode = qualitySelect ? qualitySelect.value : "medium";
    if (qualitySelect) {
      qualitySelect.dataset.quality = mode;
      if (mode !== "auto") {
        delete qualitySelect.dataset.effective;
        delete qualitySelect.dataset.health;
      }
    }
    // Après l'arrêt (ou la fin) du jeu, le flux n'existe plus : masquer
    // l'indicateur de qualité du flux au lieu de laisser le dernier cran.
    const streamEnded = videoState === "stopped" || videoState === "ended";
    if (mode !== "auto" || !adaptiveController || streamEnded) {
      qualityEffectiveEl.hidden = true;
      qualityEffectiveEl.textContent = "";
      qualityEffectiveEl.removeAttribute("data-level");
      qualityEffectiveEl.removeAttribute("data-health");
      qualityEffectiveEl.removeAttribute("data-reasons");
      qualityEffectiveEl.setAttribute("aria-label", "Qualité auto inactive");
      return;
    }
    const st = adaptiveController.state();
    const label = QUALITY_LABELS[st.effective] || st.effective;
    const full = `Auto : ${label} · ${Adaptive.formatBitrate(st.bitrate)}`;
    const level =
      st.effective === "veryhigh" ? 4 : st.effective === "high" ? 3 : st.effective === "medium" ? 2 : 1;
    const bars = ensureQualityMeterBars();
    bars.forEach((b, i) => b.classList.toggle("on", i < level));
    const reasons = Array.isArray(st.lastReasons) ? st.lastReasons : [];
    const health = reasons.includes("decodeur")
      ? "decode"
      : reasons.length
      ? "congested"
      : "ok";
    qualityEffectiveEl.dataset.level = st.effective;
    qualityEffectiveEl.dataset.health = health;
    qualityEffectiveEl.dataset.reasons = reasons.join(",");
    if (qualitySelect) {
      qualitySelect.dataset.effective = st.effective;
      qualitySelect.dataset.health = health;
    }
    qualityEffectiveEl.setAttribute("aria-label", full);
    qualityEffectiveEl.title = full;
    qualityEffectiveEl.hidden = false;
  }

  function onAdaptiveChange(bitrate, effective, direction, reasons) {
    updateQualityEffectiveUi();
    if (activeQualityMode === "auto" && ws && ws.readyState === WebSocket.OPEN) {
      ws.send(
        JSON.stringify({
          t: "adaptive",
          mode: "auto",
          bitrate,
          effective,
          direction,
          reasons: Array.isArray(reasons) ? reasons : [],
        })
      );
    }
  }

  // Accès distant (tunnel Cloudflare/Pinggy/tunnl ou Internet) : plafond
  // Auto à 12 Mbit/s (cran Très haute, échelle 1,0) au lieu de 16. Mesures
  // 26/12 pendant une partie réelle : à 16 Mbit/s le tunnel enchaîne les
  // trous de 70–200 ms (environ 1 toutes les 3–8 s, 11/90 s à 200 ms en
  // HTTP/2 avec pression de fenêtre serveur), alors qu'à 12 Mbit/s on passe
  // à ~4 trous de 84–114 ms en 60 s sans aucun 200 ms. LAN/local/Tailscale
  // (IP privées/localhost) gardent les 16 Mbit/s.
  function isRemoteAccess() {
    const h = (location.hostname || "").toLowerCase();
    if (!h || h === "localhost" || h === "127.0.0.1" || h === "::1" || h === "[::1]") {
      return false;
    }
    if (
      /^192\.168\./.test(h) ||
      /^10\./.test(h) ||
      /^172\.(1[6-9]|2\d|3[01])\./.test(h) ||
      /^169\.254\./.test(h) ||
      /^100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\./.test(h) ||
      /^fd7a:115c:a1e0:/.test(h) ||
      h.endsWith(".local") ||
      h.endsWith(".lan") ||
      h.endsWith(".home.arpa")
    ) {
      return false;
    }
    return true;
  }

  // Accès par tunnel public (quick tunnel Cloudflare/Pinggy/tunnl ou accès
  // distant hors LAN/Tailscale) : si la reconnexion échoue après coupure, le
  // lien public est mort (nouvelle URL à chaque tunnel) — inutile de boucler
  // indéfiniment sur « Reconnexion au flux… ».
  function isTunneledAccess() {
    const h = (location.hostname || "").toLowerCase();
    if (!h) return false;
    if (
      h.endsWith(".trycloudflare.com") ||
      h.endsWith(".tunnl.gg") ||
      h.endsWith(".pinggy.link") ||
      h.endsWith(".pinggy-free.link") ||
      h.endsWith(".pinggy.net") ||
      h.endsWith(".pinggy.online") ||
      h.endsWith(".pinggy.io")
    ) {
      return true;
    }
    return isRemoteAccess();
  }
  adaptiveController = Adaptive
    ? Adaptive.createController(
        {
          // Wi-Fi mobile : les rafales de livraison TCP gonflent le jitter
          // d'arrivée sans que le lien soit saturé ; on tolère davantage
          // avant de baisser, et on ne réagit à la file décodeur qu'au-delà
          // de 6 images.
          jitterThreshold: 0.12,
          decodeQueueThreshold: 6,
          decodeCongestionPersistMs: 1200,
          maxBitrate: isRemoteAccess() ? 12000000 : Adaptive.DEFAULT_CONFIG.maxBitrate,
        },
        onAdaptiveChange
      )
    : null;

  function resetAdaptiveController() {
    adaptivePrevStats = null;
    // Repartir d'une base d'échantillonnage propre : les compteurs cumulés
    // (serverDropped, skippedFrames...) d'un passage précédent en Auto ne
    // doivent pas être relus comme des pertes au retour en Auto après un cran
    // fixe (sinon baisse sévère « serveur » immédiate vers Basse/Moyenne).
    wsAdaptivePrev = null;
    wsAdaptiveLastPollAt = 0;
    if (adaptiveController) adaptiveController.reset();
    updateQualityEffectiveUi();
  }

  async function pollAdaptiveStats() {
    if (!adaptiveController || adaptivePaused || activeQualityMode !== "auto") return;
    const nowMs = performance.now();
    // Retard du timer 250 ms = thread principal saturé (décodage/rendu JS).
    // Ignoré quand l'onglet est masqué (throttling navigateur) ou si le saut
    // dépasse 1 s (mise en veille/timer gelé) pour ne pas fausser le plafond.
    let loopLagMs = null;
    if (wsAdaptiveLastPollAt > 0) {
      const lag = nowMs - wsAdaptiveLastPollAt - ADAPTIVE_SAMPLE_INTERVAL_MS;
      if (
        document.visibilityState !== "hidden" &&
        lag >= 0 &&
        lag < 1000
      ) {
        loopLagMs = lag;
      }
    }
    wsAdaptiveLastPollAt = nowMs;
    adaptiveController.sample(buildWsAdaptiveSample(nowMs, loopLagMs), nowMs);
  }

  function startAdaptiveLoop() {
    if (adaptiveTimer != null) return;
    adaptiveTimer = setInterval(pollAdaptiveStats, ADAPTIVE_SAMPLE_INTERVAL_MS);
  }

  function stopAdaptiveLoop() {
    if (adaptiveTimer != null) {
      clearInterval(adaptiveTimer);
      adaptiveTimer = null;
    }
    adaptivePrevStats = null;
  }

  function setActiveQualityMode(mode, reset = true) {
    activeQualityMode = mode === "auto" ? "auto" : null;
    if (activeQualityMode === "auto") {
      if (reset) resetAdaptiveController();
      startAdaptiveLoop();
    } else {
      stopAdaptiveLoop();
    }
    updateQualityEffectiveUi();
  }

  if (streamStatsToggleEl) {
    streamStatsToggleEl.checked = streamStatsEnabled;
    streamStatsToggleEl.addEventListener("change", () => {
      setStreamStatsEnabled(!!streamStatsToggleEl.checked);
    });
  }
  if (streamStatsEnabled) startStreamStatsLoop();

  if (fpsSelect) {
    fpsSelect.addEventListener("change", () => {
      const fps = parseInt(fpsSelect.value, 10) || 30;
      sendSettingsPatch({ fps });
    });
  }
  if (sizeSelect) {
    sizeSelect.addEventListener("change", () => {
      const size = sizeSelect.value;
      sendSettingsPatch({ size, max_size: size });
    });
  }
  if (qualitySelect) {
    qualitySelect.addEventListener("change", () => {
      updateQualityEffectiveUi();
      sendSettingsPatch({ quality: qualitySelect.value });
    });
  }
  if (mangoHudToggleEl) {
    // MangoHud bascule à chaud (sans relance) : le serveur précharge la
    // couche masquée/visible via no_display et injecte Shift_R+F12 (XTest)
    // quand l'état change pendant un jeu ; sans jeu, règle le prochain lancement.
    mangoHudToggleEl.addEventListener("change", () => {
      sendSettingsPatch({ mangohud: !!mangoHudToggleEl.checked });
    });
  }

  async function loadStatus(prefetched) {
    try {
      let data = prefetched;
      if (!data) {
        const resp = await fetch("/api/status", { cache: "no-store" });
        if (!resp.ok) return;
        data = await resp.json();
      }
      if (data.settings) {
        serverSettingsSnapshot = normalizeClientSettings(data.settings);
        serverSettingsPersisted = !!data.settings_persisted;
        if (serverSettingsPersisted) {
          // Cache serveur (indépendant du nom d'hôte) prioritaire : une
          // nouvelle origine (tunnel Cloudflare, local, Tailscale) retrouve
          // les réglages, et un vieux localStorage ne les écrase pas.
          applySettings(data.settings);
          const persisted = normalizeClientSettings(data.settings);
          clientSavedSettings = persisted;
          if (persisted) {
            try { localStorage.setItem(STORAGE_CLIENT_SETTINGS, JSON.stringify(persisted)); } catch (_) {}
          }
        } else {
          applySettings(data.settings);
          clientSavedSettings = loadClientSettings();
          if (clientSavedSettings) applySettings(clientSavedSettings);
        }
        maybeApplyMobilePreset(data);
      }
      if (data.station && typeof data.station === "object") {
        serverStation = data.station;
        // Le `default_name` du serveur est le nom de l'hôte qui streame : ne
        // jamais écraser le nom propre du PC client avec.
      }
      if (data.tunnel && typeof data.tunnel === "object") updateTunnelUi(data.tunnel);
      if (data.running && data.game) {
        currentGame = data.game;
        activeGameSettings = data.active_settings || null;
        launchInProgress = false;
        gameStartedAtMs = typeof data.started_at === "number" ? data.started_at * 1000 : null;
        stopBtn.disabled = false;
        setStatus(
          (itemIsApp(data.game) ? "appli en cours : " : "jeu en cours : ") + data.game.name
        );
        setActiveQualityMode((data.settings || {}).quality, true);
        setPendingSettings(data.settings, !!data.pending_restart);
        if (videoState === "idle") {
          setVideoUi(
            "waiting",
            "Connexion au flux…",
            (itemIsApp(data.game) ? "Appli en cours : " : "Jeu en cours : ") +
              data.game.name
          );
        }
        // Un jeu tourne déjà : connecter le flux automatiquement.
        if (!wantConnection && !ws) {
          wantConnection = true;
          if (connectBtn) connectBtn.disabled = true;
          connect();
          playVideo();
        }
      } else {
        currentGame = null;
        activeGameSettings = null;
        launchInProgress = false;
        gameStartedAtMs = null;
        setPendingSettings(null, false);
        setActiveQualityMode(null);
      }
      updateLaunchUi();
    } catch (_) {}
  }

  async function idleStatusPoll() {
    if (document.hidden || ws || wantConnection || idleStatusBusy) return;
    idleStatusBusy = true;
    try {
      const resp = await fetch("/api/status", { cache: "no-store" });
      if (!resp.ok) return;
      const data = await resp.json();
      if (data.running && data.game) await loadStatus(data);
    } catch (_) {
    } finally {
      idleStatusBusy = false;
    }
  }
  setInterval(idleStatusPoll, 1000);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) idleStatusPoll();
  });


  function setStatus(text) {
    statusEl.textContent = text;
  }

  // Lecture vidéo robuste : l'autoplay avec son est refusé par les
  // navigateurs sans interaction (autre PC qui rejoint un jeu en cours, page
  // rechargée). On affiche alors clairement l'invite « Cliquez pour activer
  // le son » ; le premier clic/touche/touche clavier n'importe où sur la page
  // débloque l'AudioContext (impossible à contourner côté page : politique
  // d'autoplay du navigateur).
  function updateAudioBlockedUi(force = false) {
    const blocked = !!(
      audioEnabled &&
      wsAudioFrames > 0 &&
      wsAudioCtx &&
      wsAudioCtx.state !== "running"
    );
    if (!force && blocked === audioBlockedByAutoplay) return;
    audioBlockedByAutoplay = blocked;
    if (audioBlockedHintEl) audioBlockedHintEl.hidden = !blocked;
    if (audioBtnEl) audioBtnEl.classList.toggle("audioBlocked", blocked);
  }
  function ensureWsAudioUnlocked() {
    const hadCtx = !!wsAudioCtx;
    if (!wsAudioCtx) wsAudioCtx = createWsAudioContext();
    if (!wsAudioCtx) return;
    if (wsAudioCtx.state !== "running") {
      // Contexte suspendu/bloqué (politique autoplay) : la file planifiée
      // avant la pause est obsolète, on repart de la trame courante.
      wsAudioNextTime = 0;
      wsAudioAheadSmoothS = 0;
      wsAudioRate = 1;
      try {
        const p = wsAudioCtx.resume();
        if (p && typeof p.then === "function") {
          p.then(() => updateAudioBlockedUi()).catch(() => {});
        }
      } catch (_) {}
    } else if (!hadCtx) {
      wsAudioNextTime = 0;
      wsAudioAheadSmoothS = 0;
      wsAudioRate = 1;
    }
    // Surtout ne pas remettre wsAudioNextTime à 0 quand le contexte tourne
    // déjà : markUserGesture appelle cette fonction à chaque pointerdown /
    // touchstart (donc à chaque appui sur la manette tactile Android), ce qui
    // re-planifiait la trame suivante par-dessus les buffers en cours
    // (~5 ms de chevauchement = grésillements à chaque touche).
    updateAudioBlockedUi();
  }
  function markUserGesture() {
    const wasBlocked = !!(wsAudioCtx && wsAudioCtx.state !== "running");
    ensureWsAudioUnlocked();
    if (wasBlocked) audioUnlockGestureAt = performance.now();
    if (!userGestureSeen) {
      userGestureSeen = true;
      if (videoState === "playing" && audioEnabled && !wasBlocked) setStatus("son activé");
    }
  }
  document.addEventListener("pointerdown", markUserGesture, { capture: true, passive: true });
  document.addEventListener("touchstart", markUserGesture, { capture: true, passive: true });
  // Les boutons de l'interface ne doivent pas ouvrir le menu contextuel
  // Android en appui long (ni vibrer comme pour le faire apparaître).
  document.addEventListener(
    "contextmenu",
    (ev) => {
      const t = ev.target;
      if (t && t.closest && t.closest("button, .tpStick")) ev.preventDefault();
    },
    { capture: true }
  );
  document.addEventListener("touchend", markUserGesture, { capture: true, passive: true });
  document.addEventListener("click", markUserGesture, { capture: true, passive: true });
  document.addEventListener("keydown", markUserGesture, { capture: true });
  if (audioBlockedHintEl) {
    audioBlockedHintEl.addEventListener("click", (ev) => {
      ev.preventDefault();
      userGestureSeen = true;
      ensureWsAudioUnlocked();
      if (wsAudioCtx && wsAudioCtx.state === "running" && videoState === "playing") {
        setStatus("son activé");
      }
    });
  }

  function updateAudioUi() {
    if (!audioBtnEl) return;
    audioBtnEl.textContent = audioEnabled ? "🔊" : "🔇";
    audioBtnEl.setAttribute("aria-pressed", audioEnabled ? "true" : "false");
    const label = audioEnabled ? "Couper le son" : "Activer le son";
    audioBtnEl.title = label;
    audioBtnEl.setAttribute("aria-label", label);
    audioBtnEl.classList.toggle("off", !audioEnabled);
    try { video.muted = !audioEnabled || audioMutedByPolicy; } catch (_) {}
    if (wsAudioCtx) {
      try {
        if (audioEnabled) ensureWsAudioUnlocked();
        else wsAudioCtx.suspend();
      } catch (_) {}
    }
    if (audioEnabled) wsAudioNextTime = 0;
    updateAudioBlockedUi(true);
  }

  function setAudioEnabled(enabled, persist = true) {
    audioEnabled = !!enabled;
    if (persist) {
      try { localStorage.setItem("gshine.audio", audioEnabled ? "1" : "0"); } catch (_) {}
    }
    if (audioEnabled) audioMutedByPolicy = false;
    updateAudioUi();
    // Prévenir le serveur pour qu'il arrête/reprenne l'encodage et l'envoi
    // audio Opus de CETTE session (gain de débit quand le son est coupé).
    sendAudioEnabled();
  }
  if (audioBtnEl) {
    audioBtnEl.addEventListener("click", () => {
      userGestureSeen = true;
      // Si le clic vient de débloquer l'autoplay (invite affichée), il ne
      // doit pas couper le son : un second clic sert ensuite à muter.
      if (
        audioEnabled &&
        audioUnlockGestureAt > 0 &&
        performance.now() - audioUnlockGestureAt < 700
      ) {
        ensureWsAudioUnlocked();
        return;
      }
      setAudioEnabled(!audioEnabled, true);
      if (audioEnabled && videoState === "playing") setStatus("son activé");
    });
  }
  updateAudioUi();

  function playVideo() {
    resumeWsAudio();
    return null;
  }

  function updateNotifyToggleUi() {
    if (!notifyToggleBtnEl) return;
    const label = notificationsEnabled ? "Désactiver les notifications" : "Activer les notifications";
    notifyToggleBtnEl.textContent = label;
    notifyToggleBtnEl.setAttribute("aria-pressed", notificationsEnabled ? "true" : "false");
    notifyToggleBtnEl.title = label;
    notifyToggleBtnEl.setAttribute("aria-label", label);
    notifyToggleBtnEl.classList.toggle("off", !notificationsEnabled);
  }
  function setNotificationsEnabled(enabled, persist = true) {
    notificationsEnabled = !!enabled;
    if (persist) {
      try { localStorage.setItem("gshine.notifications", notificationsEnabled ? "1" : "0"); } catch (_) {}
    }
    updateNotifyToggleUi();
    if (notificationsEnabled) {
      notifyToast("Notifications réactivées.", { title: "Notifications", kind: "info" });
    }
  }
  if (notifyToggleBtnEl) {
    notifyToggleBtnEl.addEventListener("click", () => {
      setNotificationsEnabled(!notificationsEnabled, true);
    });
  }
  updateNotifyToggleUi();

  // ----- Tunnel public depuis les options (clients locaux/Tailscale) -----
  let tunnelControlAllowed = false;
  let tunnelSnapshot = null;
  let tunnelRequestBusy = false;
  let tunnelAutostartBusy = false;
  function tunnelProviderLabel(provider) {
    if (provider === "pinggy") return "Pinggy";
    if (provider === "tunnl") return "tunnl.gg";
    if (provider === "cloudflare") return "Cloudflare";
    return "public";
  }
  function tunnelFailureLabel(detail) {
    const d = String(detail || "").trim();
    if (!d) return "raison inconnue";
    const low = d.toLowerCase();
    if (low.includes("dns public")) return "DNS public non publié";
    if (low.includes("429") || low.includes("1015") || low.includes("too many requests")) {
      return "limite Cloudflare (429)";
    }
    const first = d.split(" — ")[0].trim();
    return first.length > 80 ? first.slice(0, 80) + "…" : first;
  }
  function updateTunnelUi(tunnel) {
    if (tunnel && typeof tunnel === "object") {
      tunnelSnapshot = tunnel;
      if (typeof tunnel.control_allowed === "boolean") {
        tunnelControlAllowed = tunnel.control_allowed;
      }
    }
    if (!tunnelOptionsEl) return;
    const allowed = tunnelControlAllowed;
    tunnelOptionsEl.hidden = !allowed;
    if (!allowed) return;
    const st = tunnelSnapshot || {};
    const state = String(st.state || "idle");
    const provider = tunnelProviderLabel(String(st.provider || "cloudflare"));
    let statusText = "Tunnel public : inactif";
    let buttonText = "Créer un tunnel";
    let buttonDisabled = tunnelRequestBusy;
    let buttonHidden = false;
    if (state === "disabled") {
      statusText = "Tunnel public désactivé (--no-tunnel)";
      buttonHidden = true;
    } else if (state === "starting") {
      statusText = "Tunnel " + provider + " : demande en cours…";
      buttonText = "Création en cours…";
      buttonDisabled = true;
    } else if (state === "active") {
      statusText = "Tunnel " + provider + " actif";
      buttonText = "Recréer le tunnel";
    } else if (state === "failed") {
      statusText = "Tunnel " + provider + " : échec — " + tunnelFailureLabel(st.detail);
      buttonText = "Redemander un tunnel";
    } else if (state === "rate_limited") {
      statusText = "Tunnel " + provider + " : échec — " + tunnelFailureLabel(st.detail);
      buttonText = "Redemander un tunnel";
    } else if (state === "stopped") {
      statusText = "Tunnel public : arrêté";
      buttonText = "Créer un tunnel";
    }
    if (tunnelRequestBusy && state !== "starting") buttonText = "Demande…";
    if (tunnelAutostartEl) {
      tunnelAutostartEl.checked = !!st.autostart;
      tunnelAutostartEl.disabled = tunnelAutostartBusy || state === "disabled";
      tunnelAutostartEl.setAttribute("aria-label", "Tunnel Cloudflare au démarrage (reconnexion auto)");
    }
    if (tunnelAutostartLabelEl) {
      tunnelAutostartLabelEl.classList.toggle("disabled", tunnelAutostartBusy || state === "disabled");
      tunnelAutostartLabelEl.title = tunnelAutostartBusy
        ? "Enregistrement du réglage…"
        : state === "disabled"
          ? "Tunnel public désactivé (--no-tunnel)"
          : "Demander un tunnel Cloudflare au démarrage du serveur et le recréer automatiquement s'il est perdu";
    }
    if (tunnelStatusEl) tunnelStatusEl.textContent = statusText;
    if (tunnelRestartBtnEl) {
      tunnelRestartBtnEl.hidden = buttonHidden;
      tunnelRestartBtnEl.textContent = buttonText;
      tunnelRestartBtnEl.disabled = buttonDisabled;
      tunnelRestartBtnEl.title =
        state === "active"
          ? "Recréer un tunnel public avec une nouvelle URL"
          : "Créer un tunnel public Cloudflare";
      tunnelRestartBtnEl.setAttribute("aria-label", buttonText);
    }
    if (tunnelUrlLinkEl) {
      const url = state === "active" && typeof st.url === "string" ? st.url : "";
      if (/^https?:\/\//.test(url)) {
        tunnelUrlLinkEl.href = url;
        tunnelUrlLinkEl.textContent = url;
        tunnelUrlLinkEl.hidden = false;
      } else {
        tunnelUrlLinkEl.removeAttribute("href");
        tunnelUrlLinkEl.textContent = "";
        tunnelUrlLinkEl.hidden = true;
      }
    }
  }
  async function requestTunnelRestart() {
    if (tunnelRequestBusy) return;
    const wasActive = !!(tunnelSnapshot && tunnelSnapshot.state === "active");
    tunnelRequestBusy = true;
    updateTunnelUi();
    try {
      const resp = await fetch("/api/tunnel/restart?confirm=1", {
        method: "POST",
        cache: "no-store",
      });
      let data = {};
      try { data = await resp.json(); } catch (_) {}
      if (!resp.ok) {
        const err = String(data.error || "demande de tunnel refusée");
        notifyToast(err, { title: "Tunnel", kind: "error", duration: 6000 });
      } else {
        tunnelRequestBusy = false;
        if (data.tunnel) updateTunnelUi(data.tunnel);
        notifyToast(
          wasActive
            ? "Nouveau tunnel demandé — nouvelle URL en préparation."
            : "Création du tunnel demandée.",
          { title: "Tunnel", kind: "info", duration: 5000 }
        );
        refreshOnlineCount();
      }
    } catch (_) {
      notifyToast("Serveur injoignable.", { title: "Tunnel", kind: "error" });
    } finally {
      tunnelRequestBusy = false;
      updateTunnelUi();
    }
  }
  if (tunnelRestartBtnEl) {
    tunnelRestartBtnEl.addEventListener("click", () => {
      requestTunnelRestart();
    });
  }
  async function setTunnelAutostart(enabled) {
    if (tunnelAutostartBusy) return;
    tunnelAutostartBusy = true;
    updateTunnelUi();
    try {
      const resp = await fetch(
        "/api/tunnel/autostart?enabled=" + (enabled ? "1" : "0") + "&confirm=1",
        { method: "POST", cache: "no-store" }
      );
      let data = {};
      try { data = await resp.json(); } catch (_) {}
      if (!resp.ok) {
        const err = String(data.error || "réglage du tunnel refusé");
        notifyToast(err, { title: "Tunnel", kind: "error", duration: 6000 });
      } else {
        tunnelAutostartBusy = false;
        if (data.tunnel) updateTunnelUi(data.tunnel);
        notifyToast(
          enabled
            ? "Tunnel Cloudflare activé au démarrage — création et reconnexion automatiques."
            : "Tunnel Cloudflare désactivé au démarrage.",
          { title: "Tunnel", kind: "info", duration: 5000 }
        );
        refreshOnlineCount();
      }
    } catch (_) {
      notifyToast("Serveur injoignable.", { title: "Tunnel", kind: "error" });
    } finally {
      tunnelAutostartBusy = false;
      updateTunnelUi();
    }
  }
  if (tunnelAutostartEl) {
    tunnelAutostartEl.addEventListener("change", () => {
      setTunnelAutostart(!!tunnelAutostartEl.checked);
    });
  }
  updateTunnelUi();

  // ----- Notifications toast (TK-19) : empilées, animées, auto-effacées -----
  function dismissToast(id, immediate = false) {
    const item = toastItems.get(id);
    if (!item) return;
    if (item.timer != null) {
      clearTimeout(item.timer);
      item.timer = null;
    }
    if (immediate) {
      if (item.removeTimer != null) clearTimeout(item.removeTimer);
      if (item.el && item.el.parentNode) item.el.parentNode.removeChild(item.el);
      toastItems.delete(id);
      return;
    }
    if (item.leaving) return;
    item.leaving = true;
    if (item.el) item.el.classList.add("toast-leaving");
    item.removeTimer = setTimeout(() => {
      if (item.el && item.el.parentNode) item.el.parentNode.removeChild(item.el);
      toastItems.delete(id);
    }, TOAST_EXIT_MS);
  }

  function clearToasts(immediate = true) {
    for (const id of Array.from(toastItems.keys())) dismissToast(id, immediate);
  }

  function notifyToast(text, opts = {}) {
    if (!notificationsEnabled) return null;
    if (streamStatsEnabled) syncStatsToastOffset();
    const options = opts && typeof opts === "object" ? opts : {};
    const label = String(text == null ? "" : text);
    if (!label) return null;
    const allowedKinds = { info: 1, success: 1, warning: 1, error: 1 };
    const kind = allowedKinds[options.kind] ? options.kind : "info";
    const title = options.title != null ? String(options.title) : "";
    const duration =
      typeof options.duration === "number" && options.duration >= 0
        ? options.duration
        : TOAST_DURATION_MS;
    while (toastItems.size >= TOAST_MAX) {
      const oldest = toastItems.keys().next().value;
      dismissToast(oldest, true);
    }
    const id = "toast-" + ++toastSeq;
    const el = document.createElement("div");
    el.className = "toast toast-" + kind;
    el.dataset.toastId = id;
    el.dataset.kind = kind;
    el.setAttribute("role", "status");
    el.title = "Cliquer pour fermer";
    if (title) {
      const titleEl = document.createElement("span");
      titleEl.className = "toast-title";
      titleEl.textContent = title;
      el.append(titleEl);
    }
    const textEl = document.createElement("span");
    textEl.className = "toast-text";
    textEl.textContent = label;
    el.append(textEl);
    el.addEventListener("click", () => dismissToast(id, false));
    if (toastsEl) toastsEl.append(el);
    const item = { id, kind, title, text: label, el, timer: null, removeTimer: null, leaving: false };
    toastItems.set(id, item);
    if (duration > 0) {
      item.timer = setTimeout(() => dismissToast(id, false), duration);
    }
    return id;
  }

  // ----- Transport WS binaire + WebCodecs (TK-26) -----
  function webCodecsAvailable() {
    return typeof VideoDecoder !== "undefined" && typeof EncodedVideoChunk !== "undefined";
  }

  function resolveTransportMode() {
    if (!webCodecsAvailable()) {
      const reason = !window.isSecureContext
        ? "WebCodecs exige un contexte sécurisé : ouvrir Gshine en HTTPS ou sur localhost."
        : "WebCodecs indisponible dans ce navigateur (navigateur sans support ou trop ancien).";
      wsErrors.push(reason);
      notifyToast(reason, {
        title: "Transport",
        kind: "error",
      });
    }
    return "ws";
  }

  function updateTransportSurface() {
    if (wsCanvas) wsCanvas.hidden = false;
    // TK-45 : le badge technique WS+WebCodecs n'est plus montré au joueur ;
    // le mode reste exposé par __gshineTransport().mode/videoCodec.
    if (transportBadgeEl) {
      transportBadgeEl.hidden = true;
      transportBadgeEl.textContent = "";
    }
    try { video.hidden = true; } catch (_) {}
  }

  function requestWsKeyframe(force = false) {
    if (!ws || ws.readyState !== WebSocket.OPEN || transportMode !== "ws") return;
    const now = performance.now();
    if (!force && now < wsKeyframeBackoffUntil) return;
    wsKeyframeBackoffUntil = now + 500;
    wsLastKeyRequestAt = now;
    wsKeyRequests++;
    try { ws.send(JSON.stringify({ t: "keyframe" })); } catch (_) {}
  }

  function wsIsOpen() {
    return !!ws && ws.readyState === WebSocket.OPEN;
  }

  // Ping de mesure : envoyé toutes les 250 ms dès qu'un flux est actif, sans
  // attendre l'acquittement du précédent. Plusieurs pings peuvent être en vol ;
  // l'âge du plus ancien donne la latence de file en temps réel.
  function maybeSendWsPing(force = false) {
    if (!wsIsOpen()) return false;
    if (!wsVideoDecoder && wsVideoRxBytes === 0 && !streamStatsEnabled) return false;
    const now = Date.now();
    if (!force && now - wsLastPingSentAt < ADAPTIVE_SAMPLE_INTERVAL_MS) return false;
    wsLastPingSentAt = now;
    wsPingOutstanding.push({ t0: now, sentAt: now });
    while (wsPingOutstanding.length > 12) wsPingOutstanding.shift();
    wsPingPending = true;
    try {
      ws.send(JSON.stringify({ t: "ws_ping", t0: now }));
    } catch (_) {
      wsPingOutstanding.pop();
      wsPingPending = wsPingOutstanding.length > 0;
      return false;
    }
    return true;
  }

  function wsPingOldestAgeMs() {
    if (!wsPingOutstanding.length) return 0;
    let oldest = wsPingOutstanding[0].sentAt;
    for (const e of wsPingOutstanding) {
      if (e.sentAt < oldest) oldest = e.sentAt;
    }
    return Math.max(0, Date.now() - oldest);
  }

  function wsPingLatencyMs() {
    const rtt = Number.isFinite(wsRttMs) ? wsRttMs : 0;
    return Math.max(rtt, wsPingOldestAgeMs());
  }

  // Acquittement des octets vidéo reçus (fenêtre en vol côté serveur).
  // Envoyé dès qu'un seuil d'octets est franchi dans handleWsBinary et par le
  // timer de 50 ms pour les fins de rafales.
  function sendWsAck(force = false) {
    if (!wsIsOpen() || wsVideoRxBytes === 0) return false;
    const now = performance.now();
    if (!force) {
      if (wsVideoRxBytes === wsLastAckBytes) return false;
      if (now - wsLastAckAt < 6) return false;
    }
    wsLastAckBytes = wsVideoRxBytes;
    wsLastAckAt = now;
    const ack = { t: "ws_ack", v: wsVideoRxBytes };
    if (Number.isFinite(wsRttMs)) ack.rtt = Math.max(0, Math.round(wsRttMs));
    try {
      ws.send(JSON.stringify(ack));
    } catch (_) {
      return false;
    }
    return true;
  }
  setInterval(() => sendWsAck(false), WS_ACK_INTERVAL_MS);

  function hexBytes(hex) {
    const out = new Uint8Array(hex.length / 2);
    for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
    return out;
  }

  function makeAvcC(sps, pps) {
    const arr = new Uint8Array(11 + 2 + sps.length + 1 + 2 + pps.length);
    let i = 0;
    arr[i++] = 1; arr[i++] = sps[1]; arr[i++] = sps[2]; arr[i++] = sps[3];
    arr[i++] = 0xFF; arr[i++] = 0xE1;
    arr[i++] = (sps.length >> 8) & 0xff; arr[i++] = sps.length & 0xff;
    arr.set(sps, i); i += sps.length;
    arr[i++] = 1;
    arr[i++] = (pps.length >> 8) & 0xff; arr[i++] = pps.length & 0xff;
    arr.set(pps, i); i += pps.length;
    return arr;
  }

  function splitNalUnits(u8) {
    const nals = [];
    const n = u8.length;
    function findStart(from) {
      for (let j = from; j + 2 < n; j++) {
        if (u8[j] === 0 && u8[j + 1] === 0) {
          if (u8[j + 2] === 1) return j + 3;
          if (u8[j + 2] === 0 && j + 3 < n && u8[j + 3] === 1) return j + 4;
        }
      }
      return -1;
    }
    let cur = findStart(0);
    while (cur >= 0 && cur < n) {
      const next = findStart(cur);
      const end = next >= 0 ? next : n;
      nals.push({ type: u8[cur] & 0x1f, start: cur, end });
      cur = next;
    }
    return nals;
  }

  function annexbToAvcc(u8, nals) {
    const keep = nals.filter((n) => n.type !== 7 && n.type !== 8 && n.type !== 9);
    let total = 0;
    for (const nal of keep) total += 4 + (nal.end - nal.start);
    const out = new Uint8Array(total);
    let o = 0;
    for (const nal of keep) {
      const len = nal.end - nal.start;
      out[o++] = (len >>> 24) & 0xff; out[o++] = (len >>> 16) & 0xff;
      out[o++] = (len >>> 8) & 0xff; out[o++] = len & 0xff;
      out.set(u8.subarray(nal.start, nal.end), o);
      o += len;
    }
    return out;
  }

  function blackenWsCanvas() {
    if (wsCtx && wsCanvas) {
      try {
        wsCtx.fillStyle = "#000";
        wsCtx.fillRect(0, 0, wsCanvas.width, wsCanvas.height);
      } catch (_) {}
    }
  }

  function closeWsMedia() {
    if (wsVideoDecoder) {
      try { wsVideoDecoder.close(); } catch (_) {}
      wsVideoDecoder = null;
    }
    if (wsAudioDecoder) {
      try { wsAudioDecoder.close(); } catch (_) {}
      wsAudioDecoder = null;
    }
    stopWsAudioNodes();
    if (wsAudioCtx) {
      try { wsAudioCtx.close(); } catch (_) {}
      wsAudioCtx = null;
    }
    wsAudioNextTime = 0;
    wsAudioResyncs = 0;
    wsAudioDropped = 0;
    wsAudioAheadS = 0;
    wsAudioAheadSmoothS = 0;
    wsAudioRate = 1;
    wsAudioMaxAheadS = 0;
    wsPingPending = false;
    wsPingOutstanding = [];
    wsLastPingSentAt = 0;
    wsVideoRxBytes = 0;
    wsLastAckBytes = 0;
    wsLastAckAt = 0;
    wsServerDropped = 0;
    wsServerPressureAt = 0;
    wsServerPressureMs = 0;
    wsLastPresentAt = 0;
    wsStutterReportAt = 0;
    wsRecentStutterEvents = [];
    wsRecentSentGaps = [];
    wsLastPresentSentMs = 0;
    wsLoopLagMax = 0;
    wsLoopLastTick = 0;
    wsRttMs = null;
    wsClockOffsetMs = null;
    wsFrameSentMs.clear();
    wsLatencySamples = [];
    wsLastLatencyMs = null;
    wsFrameDecodeAt.clear();
    wsVideoArrivedAt.clear();
    wsRecentStutterEvents = [];
    wsPresentWaitSamples = [];
    wsTransportSamples = [];
    wsDecodeSamples = [];
    wsInputLatencySamples = [];
    wsInputProbePending = null;
    wsInputProbeLastAt = 0;
    streamStatsHistory = [];
    streamStatsQueuePeak = 0;
    wsAdaptivePrev = null;
    wsThroughputPrev = null;
    wsLastFrameAt = 0;
    wsPlaybackStartedAt = 0;
    wsLastGapMs = 0;
    wsJitterMs = 0;
    blackenWsCanvas();
    wsDecodedFrames = 0;
    wsAudioFrames = 0;
    wsVideoWidth = 0;
    wsVideoHeight = 0;
    wsVideoCodec = null;
    wsQueueMax = 0;
    wsVideoConfig = null;
    wsVideoConfigKey = "";
    closeWsPendingFrame();
    wsAwaitKeyframe = false;
    wsMinRenderTs = 0;
    wsResyncs = 0;
    wsSkippedFrames = 0;
    wsDecoderGraceUntil = 0;
    wsQueuePeak = 0;
    wsQueueHighSince = 0;
    wsLastKeyRequestAt = 0;
    wsLastResyncAt = 0;
    wsAudioLastResumeTry = 0;
    updateAudioBlockedUi(true);
  }

  function stopWsAudioNodes() {
    for (const node of Array.from(wsAudioNodes)) {
      try { node.stop(0); } catch (_) {}
      try { node.disconnect(); } catch (_) {}
    }
    wsAudioNodes.clear();
  }

  function resumeWsAudio() {
    // Créer/réveiller l'AudioContext dès l'arrivée sur un jeu en cours : si le
    // navigateur autorise l'autoplay (origine engagée/MEI desktop, geste
    // propagé depuis la connexion), le son démarre sans clic et la première
    // trame audio n'est pas perdue. En cas de blocage, l'invite reste gérée
    // par updateAudioBlockedUi / markUserGesture.
    if (audioEnabled) ensureWsAudioUnlocked();
  }

  function createWsAudioContext() {
    const AC = window.AudioContext || window.webkitAudioContext;
    if (!AC) return null;
    try {
      const ctx = new AC({ latencyHint: "interactive" });
      if (ctx && typeof ctx.addEventListener === "function") {
        ctx.addEventListener("statechange", () => updateAudioBlockedUi());
      }
      return ctx;
    } catch (_) {
      try {
        const ctx = new AC();
        if (ctx && typeof ctx.addEventListener === "function") {
          ctx.addEventListener("statechange", () => updateAudioBlockedUi());
        }
        return ctx;
      } catch (_) { return null; }
    }
  }

  function closeWsPendingFrame() {
    if (wsPendingFrame) {
      try { wsPendingFrame.close(); } catch (_) {}
      wsPendingFrame = null;
    }
  }

  function recordWsLatencySample(frame) {
    const seq = Math.round(frame.timestamp / 1000);
    const sentMs = wsFrameSentMs.get(seq);
    if (sentMs == null) return;
    wsFrameSentMs.delete(seq);
    if (wsClockOffsetMs == null) return;
    const age = Date.now() - sentMs + wsClockOffsetMs;
    if (!Number.isFinite(age) || age < -1000 || age > 10000) return;
    const lat = Math.max(0, age);
    wsLastLatencyMs = lat;
    wsLatencySamples.push(lat);
    if (wsLatencySamples.length > 60) wsLatencySamples.shift();
  }

  function presentWsPendingFrame() {
    const frame = wsPendingFrame;
    wsPendingFrame = null;
    if (!frame) return;
    if (wsSuppressRender || (wsMinRenderTs > 0 && frame.timestamp < wsMinRenderTs)) {
      try { frame.close(); } catch (_) {}
      return;
    }
    try {
      if (streamStatsEnabled) {
        const frameSeq = Math.round(frame.timestamp / 1000);
        const decodedAt = wsFrameDecodeAt.get(frameSeq);
        if (decodedAt != null) {
          wsFrameDecodeAt.delete(frameSeq);
          const paintWait = Math.max(0, performance.now() - decodedAt);
          wsPresentWaitSamples.push(paintWait);
          if (wsPresentWaitSamples.length > 30) wsPresentWaitSamples.shift();
          const arrivedStats = wsVideoArrivedAt.get(frameSeq);
          if (arrivedStats) {
            if (arrivedStats.age != null) {
              wsTransportSamples.push(Math.max(0, arrivedStats.age));
              if (wsTransportSamples.length > 30) wsTransportSamples.shift();
            }
            wsDecodeSamples.push(Math.max(0, decodedAt - arrivedStats.t));
            if (wsDecodeSamples.length > 30) wsDecodeSamples.shift();
          }
        }
      }
      const w = frame.displayWidth;
      const h = frame.displayHeight;
      // Redimensionner juste avant de peindre la nouvelle image (même tâche
      // JS) : le canvas n'est jamais effacé à vide entre deux résolutions.
      if (wsCanvas && (wsCanvas.width !== w || wsCanvas.height !== h)) {
        wsCanvas.width = w;
        wsCanvas.height = h;
      }
      if (!wsCtx && wsCanvas) {
        wsCtx = wsCanvas.getContext("2d", {
          alpha: false,
          desynchronized: WS_CANVAS_DESYNC,
        });
      }
      // 3 arguments : le canvas vient d'être dimensionné à la taille de la
      // frame, copie 1:1 sans passer par le chemin de mise à l'échelle.
      if (wsCtx && wsCanvas) wsCtx.drawImage(frame, 0, 0);
      wsDecodedFrames++;
      // Télémétrie de saccades et latence : uniquement quand l'overlay de
      // stats du flux est activé (aucun timer ni message STUTTER sinon).
      if (streamStatsEnabled) {
        const presentNow = performance.now();
        const presentSeq = Math.round(frame.timestamp / 1000);
        const frameSentMs = wsFrameSentMs.get(presentSeq);
        if (Number.isFinite(frameSentMs) && frameSentMs > 0) {
          if (wsLastPresentSentMs > 0) {
            const sentGap = frameSentMs - wsLastPresentSentMs;
            if (sentGap > 0 && sentGap < 2000) {
              wsRecentSentGaps.push(sentGap);
              if (wsRecentSentGaps.length > WS_STUTTER_BASELINE_SAMPLES) {
                wsRecentSentGaps.shift();
              }
            }
          }
          wsLastPresentSentMs = frameSentMs;
        }
        const arrived = wsVideoArrivedAt.get(presentSeq);
        if (arrived != null) wsVideoArrivedAt.delete(presentSeq);
        const transportMs = arrived != null ? Math.max(0, Math.round(presentNow - arrived.t)) : 0;
        const eventLagMs = arrived != null && arrived.lag != null ? arrived.lag : 0;
        const presentAgeMs =
          arrived != null && arrived.age != null
            ? Math.max(0, Math.round(arrived.age + (presentNow - arrived.t)))
            : null;
        const inStartup =
          !wsPlaybackStartedAt || presentNow - wsPlaybackStartedAt < 7000;
        if (
          videoState === "playing" &&
          !inStartup &&
          wsDecodedFrames > 1 &&
          wsLastPresentAt > 0 &&
          !replaceSurfaceCleared
        ) {
          const gap = presentNow - wsLastPresentAt;
          const stutterThresholds = wsStutterThresholds();
          if (gap >= stutterThresholds.eventMs) {
            wsRecentStutterEvents.push({
              at: presentNow,
              gap: Math.round(gap),
              age: presentAgeMs,
            });
            while (
              wsRecentStutterEvents.length &&
              presentNow - wsRecentStutterEvents[0].at > 10000
            ) {
              wsRecentStutterEvents.shift();
            }
          }
          if (gap >= stutterThresholds.logMs && presentNow - wsStutterReportAt >= 1000) {
            wsStutterReportAt = presentNow;
            const loopLag = wsLoopLagMax;
            wsLoopLagMax = 0;
            const pressureRecent =
              wsServerPressureAt > 0 &&
              presentNow - wsServerPressureAt <= WS_PRESSURE_RECENT_MS;
            try {
              if (wsIsOpen()) {
                ws.send(
                  JSON.stringify({
                    t: "stutter",
                    gap: Math.round(gap),
                    transport_ms: transportMs,
                    age_ms: presentAgeMs != null ? presentAgeMs : 0,
                    event_lag_ms: eventLagMs,
                    loop_lag_ms: loopLag,
                    rtt_ms: Number.isFinite(wsRttMs) ? Math.round(wsRttMs) : 0,
                    queue: wsVideoDecoder ? wsVideoDecoder.decodeQueueSize : 0,
                    pressure: pressureRecent ? 1 : 0,
                    pressure_ms: pressureRecent ? wsServerPressureMs : 0,
                    bitrate: lastServerQuality && lastServerQuality.bitrate
                      ? lastServerQuality.bitrate
                      : 0,
                    throughput_bps:
                      wsThroughputPrev && wsThroughputPrev.bps
                        ? Math.round(wsThroughputPrev.bps)
                        : 0,
                    resyncs: wsResyncs,
                  })
                );
              }
            } catch (_) {}
          }
        }
        wsLastPresentAt = presentNow;
        recordWsLatencySample(frame);
      }
      wsVideoWidth = w;
      wsVideoHeight = h;
      if (wsDecodedFrames === 1) setStatus("média reçu");
      if (wsPlaybackStartedAt === 0) wsPlaybackStartedAt = performance.now();
      maybeMarkVideoPlaying();
    } catch (e) {
      wsErrors.push("rendu: " + (e && e.message ? e.message : String(e)));
    } finally {
      try { frame.close(); } catch (_) {}
    }
  }

  function onWsVideoFrame(frame) {
    if (wsSuppressRender || (wsMinRenderTs > 0 && frame.timestamp < wsMinRenderTs)) {
      try { frame.close(); } catch (_) {}
      return;
    }
    // Peinture immédiate dès la sortie du décodeur (sans attendre le prochain
    // rAF) : la présentation par rAF ajoutait ~6-8 ms de latence (médiane
    // mesurée 46 -> 40 ms à 720p60). Le canvas est `desynchronized: true` et
    // la rafale des images clés est bornée séparément, donc l'immédiat garde
    // la fluidité sans le coût d'une frame d'attente.
    if (wsPendingFrame) {
      try { wsPendingFrame.close(); } catch (_) {}
    }
    wsPendingFrame = frame;
    if (streamStatsEnabled) {
      const decNow = performance.now();
      const decSeq = Math.round(frame.timestamp / 1000);
      wsFrameDecodeAt.set(decSeq, decNow);
      while (wsFrameDecodeAt.size > 90) {
        wsFrameDecodeAt.delete(wsFrameDecodeAt.keys().next().value);
      }
    }
    presentWsPendingFrame();
  }

  function onWsAudioData(audioData) {
    wsAudioFrames++;
    try {
      if (!wsAudioCtx) wsAudioCtx = createWsAudioContext();
      if (!wsAudioCtx) return;
      if (wsAudioCtx.state !== "running") {
        // Réveil au plus toutes les 500 ms tant que le navigateur bloque
        // l'autoplay (évite une tempête de resume() ; le premier geste
        // utilisateur débloque immédiatement via markUserGesture).
        const nowA = performance.now();
        if (nowA - wsAudioLastResumeTry >= 500) {
          wsAudioLastResumeTry = nowA;
          try {
            const p = wsAudioCtx.resume();
            if (p && typeof p.then === "function") {
              p.then(() => updateAudioBlockedUi()).catch(() => {});
            }
          } catch (_) {}
        }
        updateAudioBlockedUi();
      }
      const ch = audioData.numberOfChannels;
      const framesN = audioData.numberOfFrames;
      const rate = audioData.sampleRate;
      const buf = wsAudioCtx.createBuffer(ch, framesN, rate);
      for (let c = 0; c < ch; c++) {
        const arr = new Float32Array(framesN);
        audioData.copyTo(arr, { planeIndex: c, format: "f32-planar" });
        buf.getChannelData(c).set(arr);
      }
      if (!audioEnabled) {
        wsAudioDropped++;
      } else if (wsAudioCtx.state === "running") {
        const now = wsAudioCtx.currentTime;
        // File déjà planifiée au-delà de la borne (~150 ms) après une rafale
        // réseau/serveur : on abandonne la trame entrante (saute un morceau)
        // sans arrêter les buffers déjà planifiés. L'ancien
        // stopWsAudioNodes()+reset produisait une vraie coupure de silence à
        // chaque rafale (constaté Android : 86 resyncs/coupures en ~80 s).
        if (wsAudioNextTime && wsAudioNextTime - now > WS_AUDIO_MAX_AHEAD_S) {
          wsAudioResyncs++;
          wsAudioDropped++;
          wsAudioAheadS = Math.max(0, wsAudioNextTime - now);
          return;
        }
        let start = wsAudioNextTime;
        if (!start || start < now + 0.002) start = now + WS_AUDIO_LEAD_S;
        const ahead = Math.max(0, start - now);
        wsAudioAheadS = ahead;
        if (ahead > wsAudioMaxAheadS) wsAudioMaxAheadS = ahead;
        // Lissage de l'avance (la gigue d'arrivée fait varier `now` de
        // quelques ms) puis régulation douce du taux de lecture : on
        // n'accélère que si l'avance dépasse la cible, jamais en dessous
        // (le minimum reste WS_AUDIO_LEAD_S), pour ne pas ajouter de retard.
        wsAudioAheadSmoothS =
          wsAudioAheadSmoothS > 0
            ? wsAudioAheadSmoothS * 0.9 + ahead * 0.1
            : ahead;
        const excess =
          wsAudioAheadSmoothS -
          (WS_AUDIO_TARGET_AHEAD_S + WS_AUDIO_AHEAD_DEADBAND_S);
        const targetRate =
          excess > 0
            ? 1 + Math.min(WS_AUDIO_RATE_MAX, excess * WS_AUDIO_RATE_GAIN)
            : 1;
        wsAudioRate += (targetRate - wsAudioRate) * 0.1;
        const node = wsAudioCtx.createBufferSource();
        node.buffer = buf;
        if (node.playbackRate) node.playbackRate.value = wsAudioRate;
        node.connect(wsAudioCtx.destination);
        node.onended = () => {
          wsAudioNodes.delete(node);
          try { node.disconnect(); } catch (_) {}
        };
        wsAudioNodes.add(node);
        node.start(start);
        wsAudioNextTime = start + buf.duration / wsAudioRate;
      } else {
        wsAudioDropped++;
      }
    } catch (e) {
      wsErrors.push("audio: " + (e && e.message ? e.message : String(e)));
    } finally {
      try { audioData.close(); } catch (_) {}
    }
  }

  function createWsVideoDecoder(withFallback) {
    if (!wsVideoConfig) return false;
    try {
      const dec = new VideoDecoder({
        output: onWsVideoFrame,
        error: (e) => {
          wsErrors.push("video: " + (e && e.message ? e.message : String(e)));
          wsAwaitKeyframe = true;
          // Sans force : le backoff évite une tempête de redémarrages
          // d'encodeur si la configuration du décodeur est refusée.
          requestWsKeyframe();
        },
      });
      dec.configure(wsVideoConfig);
      wsVideoDecoder = dec;
      return true;
    } catch (e) {
      wsErrors.push("configure: " + (e && e.message ? e.message : String(e)));
      return false;
    }
  }

  function resetWsVideoDecoderForResync() {
    const dec = wsVideoDecoder;
    if (dec && dec.state !== "closed") {
      try {
        dec.reset();
        dec.configure(wsVideoConfig);
        return true;
      } catch (_) {}
    }
    if (dec) {
      try { dec.close(); } catch (_) {}
    }
    wsVideoDecoder = null;
    return createWsVideoDecoder(false);
  }

  function handleWsVideoInit(msg) {
    let forceNewDecoder = false;
    if (replaceSurfaceCleared || wsSuppressRender) {
      // Nouveau flux d'un jeu remplacé : la surface reste noire et l'overlay
      // visible jusqu'à la première image décodée de ce nouveau flux.
      wsSuppressRender = false;
      wsDecodedFrames = 0;
      wsPlaybackStartedAt = 0;
      wsLastPresentAt = 0;
      wsRecentStutterEvents = [];
      wsRecentSentGaps = [];
      wsLastPresentSentMs = 0;
      forceNewDecoder = true;
      blackenWsCanvas();
    }
    const nextW = Number(msg.width) || 0;
    const nextH = Number(msg.height) || 0;
    // Changement d'échelle/résolution en cours de flux (Auto qui monte ou
    // descend) : le nouveau décodeur/IDR provoque un resync transitoire qui
    // ne doit pas être compté comme une incapacité de l'appareil (sinon
    // Auto baisse à chaque changement de cran et oscille Basse/Medium).
    if (
      wsInits > 0 &&
      !forceNewDecoder &&
      wsVideoWidth > 0 &&
      wsVideoHeight > 0 &&
      (nextW !== wsVideoWidth || nextH !== wsVideoHeight)
    ) {
      wsDecoderGraceUntil = performance.now() + 3000;
    }
    wsVideoCodec = msg.codec || null;
    wsVideoWidth = nextW;
    wsVideoHeight = nextH;
    wsInits++;
    wsMinRenderTs = 0;
    wsQueuePeak = 0;
    wsQueueHighSince = 0;
    const configKey = `${wsVideoCodec}|${wsVideoWidth}x${wsVideoHeight}|${msg.sps || ""}|${msg.pps || ""}`;
    // Redémarrage d'encodeur à config identique (image clé demandée, débit) :
    // le décodeur existant peut recevoir la clé directement sans être recréé.
    if (
      !forceNewDecoder &&
      wsVideoDecoder &&
      wsVideoDecoder.state !== "closed" &&
      wsVideoConfigKey === configKey
    ) {
      wsAwaitKeyframe = false;
      wsQueuePeak = 0;
      return;
    }
    wsAwaitKeyframe = false;
    if (wsVideoDecoder) {
      try { wsVideoDecoder.close(); } catch (_) {}
      wsVideoDecoder = null;
    }
    // Ne pas redimensionner le canvas ici : cela l'efface et laisse une ou
    // plusieurs frames noires avant la première image de la nouvelle
    // résolution. Le redimensionnement se fait dans presentWsPendingFrame,
    // juste avant le drawImage de la nouvelle image (même tâche JS).
    const cfg = {
      codec: wsVideoCodec,
      codedWidth: wsVideoWidth,
      codedHeight: wsVideoHeight,
      optimizeForLatency: true,
    };
    if (msg.sps && msg.pps) {
      cfg.description = makeAvcC(hexBytes(msg.sps), hexBytes(msg.pps));
    }
    wsVideoConfig = cfg;
    wsVideoConfigKey = configKey;
    createWsVideoDecoder(true);
  }

  function handleWsAudioInit(msg) {
    if (typeof AudioDecoder === "undefined") {
      wsErrors.push("AudioDecoder indisponible");
      return;
    }
    try {
      if (wsAudioDecoder) {
        try { wsAudioDecoder.close(); } catch (_) {}
        wsAudioDecoder = null;
      }
      const dec = new AudioDecoder({
        output: onWsAudioData,
        error: (e) => wsErrors.push("audio: " + (e && e.message ? e.message : String(e))),
      });
      dec.configure({
        codec: msg.codec || "opus",
        sampleRate: Number(msg.sampleRate) || 48000,
        numberOfChannels: Number(msg.channels) || 2,
      });
      wsAudioDecoder = dec;
    } catch (e) {
      wsErrors.push("audio configure: " + (e && e.message ? e.message : String(e)));
    }
  }

  function handleWsBinary(buf, evTs) {
    if (!buf || buf.byteLength < 14) return;
    const dv = new DataView(buf);
    const kind = dv.getUint8(0);
    const seq = dv.getUint32(1, true);
    const flags = dv.getUint8(13);
    const sentMs = dv.getFloat64(5, true);
    const payload = new Uint8Array(buf, 14);
    const now = performance.now();
    if (kind === 1) {
      if (streamStatsEnabled && Number.isFinite(sentMs) && sentMs > 0) {
        wsFrameSentMs.set(seq, sentMs);
        while (wsFrameSentMs.size > 240) {
          wsFrameSentMs.delete(wsFrameSentMs.keys().next().value);
        }
      }
      wsVideoBytes += payload.length;
      if (wsLastFrameAt) {
        const gap = now - wsLastFrameAt;
        if (gap > 0) {
          if (wsLastGapMs > 0) {
            wsJitterMs += (Math.abs(gap - wsLastGapMs) - wsJitterMs) / 16;
          }
          wsLastGapMs = gap;
        }
      }
      wsLastFrameAt = now;
      if (streamStatsEnabled) {
        const arrivalAge =
          wsClockOffsetMs != null && Number.isFinite(sentMs) && sentMs > 0
            ? Math.max(0, Math.round(Date.now() - sentMs + wsClockOffsetMs))
            : null;
        const eventLag =
          Number.isFinite(evTs) && evTs > 0 && evTs <= now + 1000
            ? Math.max(0, Math.round(now - evTs))
            : null;
        wsVideoArrivedAt.set(seq, { t: now, age: arrivalAge, lag: eventLag });
        while (wsVideoArrivedAt.size > 240) {
          wsVideoArrivedAt.delete(wsVideoArrivedAt.keys().next().value);
        }
      }
      wsVideoRxBytes += buf.byteLength;
      if (wsVideoRxBytes - wsLastAckBytes >= WS_ACK_BYTES_STEP) sendWsAck(false);
      if (!wsVideoDecoder) return;
      const key = (flags & 1) === 1;
      // AVCC (NAL à longueur préfixée) : le serveur fait déjà la conversion
      // Annex B → AVCC, plus de parcours/allocation JS par image.
      const avcc = (flags & 2) === 2;
      if (wsAwaitKeyframe) {
        if (!key) {
          // Après abandon des trames en file, les deltas ne sont pas
          // décodables sans référence : on attend l'image clé demandée.
          // Ces trames d'attente ne comptent pas comme congestion décodeur
          // (sinon un seul reset ferait chuter la qualité en boucle).
          if (now - wsLastKeyRequestAt >= WS_DECODE_KEY_RETRY_MS) {
            requestWsKeyframe(true);
          }
          return;
        }
        if (!wsVideoDecoder || wsVideoDecoder.state === "closed") {
          if (!createWsVideoDecoder(false)) return;
        }
        wsAwaitKeyframe = false;
      }
      const queued = wsVideoDecoder.decodeQueueSize;
      wsQueuePeak = Math.max(wsQueuePeak, queued);
      if (!wsQueueGuardEnabled || queued < WS_DECODE_QUEUE_HIGH_WATER) {
        wsQueueHighSince = 0;
      } else {
        if (!wsQueueHighSince) wsQueueHighSince = now;
        wsQueueMax = Math.max(wsQueueMax, queued);
        const sustained = now - wsQueueHighSince >= WS_DECODE_QUEUE_SUSTAIN_MS;
        if (
          sustained &&
          now - wsLastResyncAt >= WS_DECODE_RESYNC_COOLDOWN_MS
        ) {
          wsLastResyncAt = now;
          wsQueueHighSince = 0;
          wsResyncs++;
          wsSkippedFrames += queued;
          wsMinRenderTs = seq * 1000 + 1;
          if (!resetWsVideoDecoderForResync()) return;
          if (!key) {
            wsAwaitKeyframe = true;
            wsSkippedFrames++;
            requestWsKeyframe(true);
            return;
          }
          wsMinRenderTs = seq * 1000;
        }
      }
      try {
        // EncodedVideoChunk copie ses données : inutile de dupliquer la vue
        // WS (une copie mémoire en moins par image, utile sur mobile).
        let data = payload;
        if (!avcc && wsVideoCodec && wsVideoCodec !== "vp8") {
          const nals = splitNalUnits(payload);
          data = annexbToAvcc(payload, nals);
        }
        wsVideoDecoder.decode(
          new EncodedVideoChunk({
            type: key ? "key" : "delta",
            timestamp: seq * 1000,
            data,
          })
        );
        const q = wsVideoDecoder.decodeQueueSize;
        wsQueueMax = Math.max(wsQueueMax, q);
        wsQueuePeak = Math.max(wsQueuePeak, q);
        if (streamStatsEnabled) streamStatsQueuePeak = Math.max(streamStatsQueuePeak, q);
      } catch (e) {
        wsErrors.push("decode: " + (e && e.message ? e.message : String(e)));
        wsAwaitKeyframe = true;
        requestWsKeyframe(true);
      }
    } else if (kind === 2) {
      wsAudioBytes += payload.length;
      if (!wsAudioDecoder || !audioEnabled) return;
      try {
        wsAudioDecoder.decode(
          new EncodedAudioChunk({
            type: "key",
            timestamp: seq * 10000,
            data: payload,
          })
        );
      } catch (e) {
        wsErrors.push("audio decode: " + (e && e.message ? e.message : String(e)));
      }
    }
  }

  function handleVideoDropMessage(msg) {
    const count = Number(msg.count);
    if (Number.isFinite(count) && count > 0) wsServerDropped += count;
    if (msg.pressure) {
      wsServerPressureAt = performance.now();
      const pms = Number(msg.pressure_ms);
      wsServerPressureMs = Number.isFinite(pms) && pms > 0 ? pms : 0;
      // La pression de fenêtre reste une télémétrie (journal STUTTER) : elle
      // ne baisse plus le débit (le trafic en vol/ack tunnel la déclenchait à
      // tort alors que le cran fixe Très haute tient très bien).
    } else {
      wsServerPressureMs = 0;
    }
  }

  function buildWsAdaptiveSample(nowMs, loopLagMs = null) {
    let fps = null;
    let throughputBps = null;
    let framesDropped = null;
    let serverDropped = null;
    const totalBytes = wsVideoBytes + wsAudioBytes;
    if (wsAdaptivePrev) {
      const dt = (nowMs - wsAdaptivePrev.nowMs) / 1000;
      if (dt > 0) {
        fps = (wsDecodedFrames - wsAdaptivePrev.frames) / dt;
        framesDropped = wsSkippedFrames - (wsAdaptivePrev.skipped || 0);
      }
      serverDropped = Math.max(
        0,
        wsServerDropped - (wsAdaptivePrev.serverDropped || 0)
      );
    } else {
      serverDropped = 0;
    }
    // Débit livré lissé sur >= 250 ms : les échantillons immédiats pris sur
    // pression (toutes les 50 ms) tomberaient entre deux rafales de livraison
    // TCP et sous-estimeraient massivement la capacité du lien.
    if (!wsThroughputPrev) {
      wsThroughputPrev = { nowMs, bytes: totalBytes, bps: null };
    } else if (nowMs - wsThroughputPrev.nowMs >= 250) {
      const dtT = (nowMs - wsThroughputPrev.nowMs) / 1000;
      const inst = dtT > 0 ? ((totalBytes - wsThroughputPrev.bytes) * 8) / dtT : null;
      const prevBps = wsThroughputPrev.bps;
      const bps =
        inst == null
          ? prevBps
          : prevBps == null
          ? inst
          : prevBps * 0.5 + inst * 0.5;
      wsThroughputPrev = { nowMs, bytes: totalBytes, bps };
      throughputBps = bps;
    } else {
      throughputBps = wsThroughputPrev.bps;
    }
    const queueNow = wsVideoDecoder ? wsVideoDecoder.decodeQueueSize : 0;
    const decodeQueueSize = Math.max(queueNow, wsQueuePeak || 0);
    wsQueuePeak = queueNow;
    wsAdaptivePrev = {
      nowMs,
      frames: wsDecodedFrames,
      bytes: totalBytes,
      skipped: wsSkippedFrames,
      serverDropped: wsServerDropped,
    };
    const rttMs = wsPingLatencyMs();
    const stallMs =
      wsLastFrameAt > 0 && (videoState === "playing" || wsDecodedFrames > 0)
        ? Math.max(0, nowMs - wsLastFrameAt)
        : 0;
    let stutterCount = 0;
    let stutterMaxMs = 0;
    let stutterAgeMs = 0;
    if (streamStatsEnabled) {
      while (
        wsRecentStutterEvents.length &&
        nowMs - wsRecentStutterEvents[0].at > WS_STUTTER_EVENT_WINDOW_MS
      ) {
        wsRecentStutterEvents.shift();
      }
      for (const ev of wsRecentStutterEvents) {
        if (ev.age == null || ev.age < WS_STUTTER_EVENT_AGE_MS) continue;
        stutterCount++;
        if (ev.gap > stutterMaxMs) {
          stutterMaxMs = ev.gap;
          stutterAgeMs = ev.age;
        }
      }
    }
    const pressureRecent =
      wsServerPressureAt > 0 &&
      nowMs - wsServerPressureAt <= WS_PRESSURE_RECENT_MS &&
      wsServerPressureMs > 0;
    maybeSendWsPing(false);
    return {
      lossRate: 0,
      rttMs,
      jitter: wsJitterMs > 0 ? wsJitterMs / 1000 : 0,
      jitterBufferMs: null,
      availableBitrate: null,
      throughputBps,
      fps,
      decodeQueueSize,
      framesDropped,
      serverDropped,
      serverPressure: pressureRecent ? 1 : 0,
      serverPressureMs: pressureRecent ? wsServerPressureMs : 0,
      stutterCount,
      stutterMaxMs,
      stutterAgeMs,
      stallMs,
      audioQueueSize: wsAudioDecoder ? wsAudioDecoder.decodeQueueSize : null,
      // Retard du timer adaptatif (thread principal saturé) : sert au
      // plafond « appareil » (Auto plafonné à High sur mobile chargé).
      loopLagMs,
      // Tant qu'aucune image du flux courant n'est affichée (lancement,
      // remplacement de jeu), pendant les 7 s qui suivent la première image
      // et pendant 3 s après un changement de résolution/échelle, la pression
      // serveur et les abandons transitoires du décodeur sont ignorés (sinon
      // un lancement ou une montée de cran faisait chuter Auto).
      startup:
        wsPlaybackStartedAt === 0 ||
        nowMs - wsPlaybackStartedAt < 7000 ||
        nowMs < wsDecoderGraceUntil,
    };
  }

  // ----- Overlay de statistiques temps réel du flux (option Flux) -----
  function streamStatsActive() {
    const open = !!ws && ws.readyState === WebSocket.OPEN;
    if (!open) return false;
    return (
      videoState === "playing" ||
      videoState === "waiting" ||
      videoState === "launching" ||
      !!currentGame
    );
  }

  // Les toasts sont fixés en haut à droite : quand les stats du flux sont
  // visibles au même endroit, on les décale juste sous l'overlay des stats
  // pour éviter que les notifications masquent les mesures.
  function syncStatsToastOffset() {
    if (!toastsEl) return;
    const show =
      !!streamStatsEnabled &&
      !!streamStatsOverlayEl &&
      !streamStatsOverlayEl.hidden &&
      !streamStatsOverlayEl.closest("[hidden]");
    document.body.classList.toggle("stream-stats-visible", show);
    if (!show) {
      toastsEl.style.removeProperty("--toasts-top-stats");
      return;
    }
    const rect = streamStatsOverlayEl.getBoundingClientRect();
    if (rect.width > 0 && rect.height > 0) {
      toastsEl.style.setProperty(
        "--toasts-top-stats",
        Math.max(0, Math.round(rect.bottom + 8)) + "px"
      );
    }
  }

  function updateStreamStatsVisibility() {
    if (!streamStatsOverlayEl) return;
    const show = !!streamStatsEnabled && streamStatsActive();
    streamStatsOverlayEl.hidden = !show;
    if (!show) streamStatsPrev = null;
    syncStatsToastOffset();
  }

  function setStreamStatText(el, text) {
    if (el && el.textContent !== text) el.textContent = text;
  }

  function streamStatsLatencyWindow() {
    return wsLatencySamples.slice(-30);
  }

  function streamStatsSampleMedian(samples) {
    if (!samples.length) return null;
    const sorted = samples.slice(-30).sort((a, b) => a - b);
    return sorted[Math.floor(sorted.length / 2)];
  }

  function streamStatsLatencyMedian() {
    const win = streamStatsLatencyWindow();
    if (!win.length) return null;
    const sorted = win.slice().sort((a, b) => a - b);
    return sorted[Math.floor(sorted.length / 2)];
  }

  function streamStatsAudioLatencyMs() {
    if (!audioEnabled || !wsAudioCtx) return null;
    const base = typeof wsAudioCtx.baseLatency === "number" ? wsAudioCtx.baseLatency : 0;
    const output = typeof wsAudioCtx.outputLatency === "number" ? wsAudioCtx.outputLatency : 0;
    const ms = (Math.max(0, wsAudioAheadS) + base + output) * 1000;
    return Number.isFinite(ms) ? Math.max(0, ms) : null;
  }

  function resetStreamStatsGraph() {
    streamStatsHistory = [];
    streamStatsQueuePeak = 0;
    if (!ssGraphCtx && ssGraphEl) {
      try { ssGraphCtx = ssGraphEl.getContext("2d"); } catch (_) { ssGraphCtx = null; }
    }
    if (ssGraphCtx && ssGraphEl) {
      ssGraphCtx.clearRect(0, 0, ssGraphEl.width, ssGraphEl.height);
    }
  }

  function drawStreamStatsGraph() {
    if (!ssGraphEl) return;
    if (!ssGraphCtx) {
      try { ssGraphCtx = ssGraphEl.getContext("2d"); } catch (_) { ssGraphCtx = null; }
    }
    const ctx = ssGraphCtx;
    if (!ctx) return;
    const w = ssGraphEl.width;
    const h = ssGraphEl.height;
    ctx.clearRect(0, 0, w, h);
    ctx.fillStyle = "rgba(255,255,255,.07)";
    ctx.fillRect(0, h - 1, w, 1);
    const pts = streamStatsHistory;
    if (pts.length < 2) return;
    const slots = 60;
    const start = slots - pts.length;
    const xAt = (i) => ((start + i) / (slots - 1)) * (w - 1);
    let maxLat = 80;
    for (const p of pts) {
      if (p.lat != null && Number.isFinite(p.lat) && p.lat > maxLat) maxLat = p.lat;
    }
    maxLat *= 1.12;
    // Courbe de latence image (50 ms de marge en bas pour les saccades).
    const plotH = h - 14;
    ctx.beginPath();
    let started = false;
    for (let i = 0; i < pts.length; i++) {
      const lat = pts[i].lat;
      if (lat == null || !Number.isFinite(lat)) {
        started = false;
        continue;
      }
      const x = xAt(i);
      const y = h - 4 - Math.min(1, Math.max(0, lat) / maxLat) * (plotH - 2);
      if (!started) {
        ctx.moveTo(x, y);
        started = true;
      } else {
        ctx.lineTo(x, y);
      }
    }
    ctx.strokeStyle = "rgba(128,178,255,.95)";
    ctx.lineWidth = 1.4;
    ctx.stroke();
    // Saccades (trous >= 80 ms) : bâtonnets rouges en bas, hauteur selon le trou.
    for (let i = 0; i < pts.length; i++) {
      const p = pts[i];
      if (!p.stutters && !p.maxGap) continue;
      const x = xAt(i);
      const bh = Math.min(plotH, 4 + Math.min(60, (p.maxGap || 80) - 60) * 0.5);
      ctx.fillStyle = "rgba(255,105,105,.9)";
      ctx.fillRect(Math.max(0, x - 1), h - bh, 2, bh);
    }
    // Resynchronisations décodeur : petits traits oranges en haut.
    for (let i = 0; i < pts.length; i++) {
      if (!pts[i].resyncs) continue;
      const x = xAt(i);
      ctx.fillStyle = "rgba(255,178,92,.9)";
      ctx.fillRect(Math.max(0, x - 1), 0, 2, 3);
    }
  }

  function pollStreamStats() {
    if (!streamStatsEnabled || !streamStatsOverlayEl) return;
    updateStreamStatsVisibility();
    if (!streamStatsActive()) return;
    const nowMs = performance.now();
    const prev = streamStatsPrev;
    const totalBytes = wsVideoBytes + wsAudioBytes;
    let fps = null;
    let bps = null;
    if (prev) {
      const dt = (nowMs - prev.nowMs) / 1000;
      if (dt > 0) {
        fps = Math.max(0, (wsDecodedFrames - prev.frames) / dt);
        bps = Math.max(0, ((totalBytes - prev.bytes) * 8) / dt);
      }
    }
    maybeSendWsPing(false);
    let qTxt = "—";
    const mode = (lastServerQuality && lastServerQuality.mode) || (qualitySelect && qualitySelect.value);
    if (mode === "auto" && adaptiveController) {
      const st = adaptiveController.state();
      qTxt = "Auto · " + (QUALITY_LABELS[st.effective] || st.effective);
    } else if (mode) {
      qTxt = QUALITY_LABELS[mode] || mode;
    }
    setStreamStatText(ssQualityEl, qTxt);
    let resTxt = "—";
    if (wsVideoWidth > 0 && wsVideoHeight > 0) {
      const codec = wsVideoCodec
        ? String(wsVideoCodec).toLowerCase().includes("vp8")
          ? "VP8"
          : "H.264"
        : "";
      resTxt = `${wsVideoWidth}×${wsVideoHeight}${codec ? " · " + codec : ""}`;
    }
    setStreamStatText(ssResolutionEl, resTxt);
    setStreamStatText(
      ssFpsEl,
      fps == null ? "—" : fps.toFixed(1).replace(".", ",")
    );
    setStreamStatText(
      ssBitrateEl,
      bps == null
        ? "—"
        : Adaptive && Adaptive.formatBitrate
        ? Adaptive.formatBitrate(bps)
        : Math.round(bps / 1000) + " kbit/s"
    );
    const msText = (v) => (v == null ? "—" : Math.max(0, Math.round(v)) + " ms");
    const latMed = streamStatsLatencyMedian();
    setStreamStatText(ssLatencyEl, msText(latMed));
    if (ssLatencyEl) {
      const win = streamStatsLatencyWindow();
      const maxLat = win.length ? Math.max.apply(null, win) : null;
      const title =
        latMed == null
          ? "Image totale : envoi serveur → affichage (hors rendu du jeu et synchro écran)"
          : "Médiane " +
            Math.round(latMed) +
            " ms" +
            (wsLastLatencyMs != null
              ? " · dernière " + Math.max(0, Math.round(wsLastLatencyMs)) + " ms"
              : "") +
            (maxLat != null ? " · max " + Math.max(0, Math.round(maxLat)) + " ms" : "") +
            " (hors rendu du jeu et synchro écran)";
      if (ssLatencyEl.title !== title) ssLatencyEl.title = title;
    }
    setStreamStatText(ssTransportEl, msText(streamStatsSampleMedian(wsTransportSamples)));
    setStreamStatText(ssDecodeEl, msText(streamStatsSampleMedian(wsDecodeSamples)));
    const presentMed = streamStatsSampleMedian(wsPresentWaitSamples);
    setStreamStatText(
      ssPresentEl,
      presentMed == null ? "—" : presentMed < 1 ? "<1 ms" : Math.round(presentMed) + " ms"
    );
    setStreamStatText(
      ssRttEl,
      wsRttMs == null || !Number.isFinite(Number(wsRttMs))
        ? "—"
        : Math.max(0, Math.round(Number(wsRttMs))) + " ms"
    );
    setStreamStatText(ssAudioEl, msText(streamStatsAudioLatencyMs()));
    setStreamStatText(ssInputEl, msText(streamStatsSampleMedian(wsInputLatencySamples)));
    const queueNow = wsVideoDecoder ? wsVideoDecoder.decodeQueueSize : 0;
    const queuePeak = Math.max(streamStatsQueuePeak, queueNow);
    streamStatsQueuePeak = queueNow;
    setStreamStatText(
      ssQueueEl,
      queuePeak > queueNow ? `${queueNow} · pic ${queuePeak}` : String(queueNow)
    );
    setStreamStatText(
      ssSkippedEl,
      wsSkippedFrames + (wsResyncs > 0 ? ` · ${wsResyncs} resync` : "")
    );
    let stutters = 0;
    let stutterMaxGap = 0;
    if (prev) {
      for (const ev of wsRecentStutterEvents) {
        if (ev.at <= prev.nowMs) continue;
        stutters++;
        if (ev.gap > stutterMaxGap) stutterMaxGap = ev.gap;
      }
    }
    const resyncDelta = prev ? Math.max(0, wsResyncs - (prev.resyncs || 0)) : 0;
    streamStatsHistory.push({
      lat: latMed,
      stutters,
      maxGap: stutterMaxGap,
      resyncs: resyncDelta,
    });
    if (streamStatsHistory.length > 60) streamStatsHistory.shift();
    streamStatsPrev = {
      nowMs,
      frames: wsDecodedFrames,
      bytes: totalBytes,
      resyncs: wsResyncs,
    };
    drawStreamStatsGraph();
  }

  window.addEventListener("resize", () => {
    if (streamStatsEnabled) syncStatsToastOffset();
  });

  function startStreamStatsLoop() {
    if (streamStatsTimer != null) return;
    startWsLoopLagMonitor();
    streamStatsTimer = setInterval(pollStreamStats, 500);
  }

  function stopStreamStatsLoop() {
    if (streamStatsTimer != null) {
      clearInterval(streamStatsTimer);
      streamStatsTimer = null;
    }
    stopWsLoopLagMonitor();
    streamStatsPrev = null;
    resetStreamStatsGraph();
    wsRecentSentGaps = [];
    wsLastPresentSentMs = 0;
    wsLastPresentAt = 0;
    wsRecentStutterEvents = [];
  }

  function setStreamStatsEnabled(enabled, opts = {}) {
    streamStatsEnabled = !!enabled;
    if (streamStatsToggleEl) streamStatsToggleEl.checked = streamStatsEnabled;
    try {
      localStorage.setItem("gshine.streamStats", streamStatsEnabled ? "1" : "0");
    } catch (_) {}
    if (!opts.fromProfile) saveClientProfileStreamStats(streamStatsEnabled);
    sendStreamStatsFlag();
    if (streamStatsEnabled) {
      startStreamStatsLoop();
      pollStreamStats();
    } else {
      stopStreamStatsLoop();
      updateStreamStatsVisibility();
    }
  }

  // ----- Maintien de l'écran allumé pendant une partie (Screen Wake Lock) -----
  let wakeLockSentinel = null;
  let wakeLockRequesting = false;
  let wakeLockAcquiredCount = 0;
  let wakeLockError = null;
  function wakeLockWanted() {
    if (typeof navigator === "undefined" || !navigator.wakeLock) return false;
    if (typeof document !== "undefined" && document.hidden) return false;
    return (
      videoState === "playing" ||
      videoState === "launching" ||
      videoState === "waiting"
    );
  }
  function releaseWakeLock() {
    if (!wakeLockSentinel) return;
    const s = wakeLockSentinel;
    wakeLockSentinel = null;
    try {
      const p = s.release();
      if (p && typeof p.catch === "function") p.catch(() => {});
    } catch (_) {}
  }
  function syncWakeLock() {
    const wanted = wakeLockWanted();
    if (!wanted) {
      releaseWakeLock();
      return;
    }
    if (wakeLockSentinel || wakeLockRequesting) return;
    wakeLockRequesting = true;
    let req;
    try {
      req = navigator.wakeLock.request("screen");
    } catch (e) {
      wakeLockRequesting = false;
      wakeLockError = String((e && e.message) || e);
      return;
    }
    Promise.resolve(req)
      .then((sentinel) => {
        wakeLockRequesting = false;
        if (!wakeLockWanted()) {
          try {
            const p = sentinel.release();
            if (p && typeof p.catch === "function") p.catch(() => {});
          } catch (_) {}
          return;
        }
        wakeLockSentinel = sentinel;
        wakeLockAcquiredCount++;
        wakeLockError = null;
        if (sentinel && typeof sentinel.addEventListener === "function") {
          sentinel.addEventListener("release", () => {
            if (wakeLockSentinel === sentinel) wakeLockSentinel = null;
          });
        }
      })
      .catch((e) => {
        wakeLockRequesting = false;
        wakeLockError = String((e && e.message) || e);
      });
  }
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      releaseWakeLock();
    } else {
      syncWakeLock();
    }
  });

  // ----- Overlay vidéo : chargement, arrêt immédiat, fin de jeu -----
  function currentVideoFrames() {
    return wsDecodedFrames;
  }

  function setVideoUi(state, title, detail) {
    videoState = state;
    syncWakeLock();
    if (videoOverlayTitleEl) videoOverlayTitleEl.textContent = title || "";
    if (videoOverlayDetailEl) videoOverlayDetailEl.textContent = detail || "";
    if (videoSpinnerEl) videoSpinnerEl.hidden = !(state === "launching" || state === "waiting");
    if (videoOverlayEl) {
      videoOverlayEl.hidden = state === "playing";
      videoOverlayEl.dataset.state = state;
    }
    updateStreamStatsVisibility();
    updateQualityEffectiveUi();
    updateMobileHeaderAutoHide();
    armGameCursorHideTimer();
  }

  function cancelVideoFrameWatch() {
    if (videoFrameHandle != null && typeof video.cancelVideoFrameCallback === "function") {
      try { video.cancelVideoFrameCallback(videoFrameHandle); } catch (_) {}
    }
    videoFrameHandle = null;
    if (videoFramePoll != null) {
      clearInterval(videoFramePoll);
      videoFramePoll = null;
    }
  }

  function firstFrameReady() {
    return wsDecodedFrames > videoFramesBaseline && !!wsCanvas && wsCanvas.width > 0;
  }

  function markVideoPlaying() {
    if (videoState !== "launching" && videoState !== "waiting") return;
    cancelVideoFrameWatch();
    // Début de lecture réelle : les gels/irrégularités de cadence des
    // premières secondes (chargement du jeu) ne sont pas de la congestion.
    wsPlaybackStartedAt = performance.now();
    setVideoUi("playing", "", "");
    focusGameSurfaceForInput();
  }

  function maybeMarkVideoPlaying() {
    if (videoState !== "launching" && videoState !== "waiting") return;
    if (firstFrameReady()) markVideoPlaying();
  }

  function armVideoFrameWatch() {
    cancelVideoFrameWatch();
    videoFramesBaseline = currentVideoFrames() ?? 0;
    videoFramePoll = setInterval(maybeMarkVideoPlaying, 120);
  }

  function clearVideoFrame() {
    cancelVideoFrameWatch();
    closeWsMedia();
  }

  function prepareReplaceSurface() {
    if (replaceSurfaceCleared) return;
    replaceSurfaceCleared = true;
    // Garder le décodeur en vie : si le remplacement échoue avant l'arrêt de
    // l'ancien jeu, les frames suivantes de l'ancien flux reprennent. On
    // ignore seulement leur rendu et on efface le canvas tout de suite.
    wsSuppressRender = true;
    wsDecodedFrames = 0;
    wsVideoWidth = 0;
    wsVideoHeight = 0;
    wsAdaptivePrev = null;
    wsPlaybackStartedAt = 0;
    wsLastPresentAt = 0;
    wsRecentStutterEvents = [];
    wsRecentSentGaps = [];
    wsLastPresentSentMs = 0;
    blackenWsCanvas();
  }

  function resetReplaceSurfaceState() {
    replaceSurfaceCleared = false;
    wsSuppressRender = false;
    // L'ancien flux reprend : on refait une fenêtre de grâce de démarrage.
    wsPlaybackStartedAt = performance.now();
  }

  function showVideoLoading(title, detail) {
    // L'overlay opaque masque toute ancienne image sans détacher le flux en
    // cours ; on attend la prochaine image réellement rendue.
    setVideoUi("launching", title, detail);
    armVideoFrameWatch();
  }

  function showVideoWaiting(title, detail) {
    setVideoUi("waiting", title, detail);
    if (videoFrameHandle == null && videoFramePoll == null) armVideoFrameWatch();
  }

  function resetVideoStopped(state, title, detail) {
    clearVideoFrame();
    setVideoUi(state, title, detail);
  }

  function itemIsApp(item) {
    return !!(item && item.kind === "app");
  }

  function describeExit(code, item) {
    const app = itemIsApp(item);
    const sujet = app ? "L'appli" : "Le jeu";
    const fin = app ? "terminée" : "terminé";
    if (typeof code !== "number") return `${sujet} s'est ${fin}.`;
    if (code === 0) return `${sujet} s'est ${fin} normalement.`;
    if (code < 0) {
      return `${sujet} a été interrompu${app ? "e" : ""} (signal ${Math.abs(code)}).`;
    }
    return `${sujet} s'est ${fin} (code ${code}).`;
  }

  function setPadStatus(text) {
    padStatusEl.textContent = text;
  }

  // ----- Liste des jeux (Gablue Manager / glauncher) + applis -----
  let allGames = [];
  let allApps = [];
  const STORAGE_GAMES_SORT = "gshine.gamesSort";
  let gamesSort = "mtime";

  function initGamesSort() {
    try {
      const saved = localStorage.getItem(STORAGE_GAMES_SORT);
      if (saved === "name" || saved === "mtime") gamesSort = saved;
    } catch (_) {}
    if (gamesSortEl) gamesSortEl.value = gamesSort;
  }

  function compareGameNames(a, b) {
    const an = String(a.name || "");
    const bn = String(b.name || "");
    const al = an.toLowerCase();
    const bl = bn.toLowerCase();
    if (al !== bl) return al < bl ? -1 : 1;
    if (an !== bn) return an < bn ? -1 : 1;
    const ap = String(a.path || "");
    const bp = String(b.path || "");
    return ap < bp ? -1 : ap > bp ? 1 : 0;
  }

  function applyGamesSort() {
    allGames.sort((a, b) => {
      if (gamesSort === "mtime") {
        const d = (Number(b.mtime) || 0) - (Number(a.mtime) || 0);
        if (d !== 0) return d;
      }
      return compareGameNames(a, b);
    });
  }

  function gameNameForPath(path) {
    const g = allGames.find((item) => item.path === path) || allApps.find((item) => item.path === path);
    return g ? g.name : path;
  }

  function formatDuration(ms) {
    const total = Math.max(0, Math.floor(ms / 1000));
    const h = Math.floor(total / 3600);
    const m = Math.floor((total % 3600) / 60);
    const s = total % 60;
    const pad = (n) => String(n).padStart(2, "0");
    return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${pad(m)}:${pad(s)}`;
  }

  function currentGameText() {
    if (currentGame) {
      const base = "En cours : " + currentGame.name;
      if (gameStartedAtMs) {
        return base + " · " + formatDuration(Date.now() - gameStartedAtMs);
      }
      return base;
    }
    const busy = launchInProgress || pendingLaunch != null;
    return busy ? "Lancement en cours…" : "En cours : aucun";
  }

  function refreshGameTimer() {
    if (currentGame && gameStartedAtMs) {
      if (!gameTimer) {
        gameTimer = setInterval(() => {
          if (currentGameEl) currentGameEl.textContent = currentGameText();
        }, 1000);
      }
    } else if (gameTimer) {
      clearInterval(gameTimer);
      gameTimer = null;
    }
    if (currentGameEl) currentGameEl.textContent = currentGameText();
  }

  function launchButtonAction() {
    const busy = launchInProgress || pendingLaunch != null;
    if (busy || !selectedPath) return "launch";
    if (currentGame && currentGame.path) {
      return selectedPath === currentGame.path ? "stop" : "replace";
    }
    return "launch";
  }

  function updateLaunchUi() {
    updateMobileGameButton();
    const busy = launchInProgress || pendingLaunch != null;
    if (applyRestartBtn) {
      applyRestartBtn.hidden = !pendingRestart;
      applyRestartBtn.disabled = !pendingRestart || busy;
    }
    const action = launchButtonAction();
    if (selectedGameEl) {
      selectedGameEl.textContent = selectedPath
        ? "Sélection : " + gameNameForPath(selectedPath)
        : "Aucun jeu sélectionné";
    }
    refreshGameTimer();
    updateGameRowButtons();
    if (launchBtnEl) {
      launchBtnEl.disabled = busy || !selectedPath;
      launchBtnEl.textContent = busy
        ? "Lancement…"
        : action === "stop"
          ? "Arrêter"
          : action === "replace"
            ? "Remplacer"
            : "Lancer";
      launchBtnEl.dataset.action = busy ? "busy" : action;
    }
    if (connectBtn) {
      const wsBusy = !!ws && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING);
      const canLaunchSelected = !!selectedPath && (!currentGame || currentGame.path !== selectedPath);
      connectBtn.disabled = wsBusy && !canLaunchSelected;
      const label = canLaunchSelected
        ? "Lancer " + gameNameForPath(selectedPath)
        : "Démarrer le stream";
      connectBtn.title = label;
      connectBtn.setAttribute("aria-label", label);
    }
    // PC : ▶ et ■ sont fusionnés en un seul bouton visible (gain de place
    // pour tenir tous les boutons de l'en-tête sur une ligne). Mobile garde
    // les deux boutons dans son en-tête sur deux rangées.
    if (connectBtn && stopBtn) {
      if (isDesktopSidebarLayout()) {
        const running = !!currentGame;
        connectBtn.hidden = running;
        stopBtn.hidden = !running;
      } else {
        connectBtn.hidden = false;
        stopBtn.hidden = false;
      }
    }
    syncTouchPadAuto();
  }

  function updateRowLaunchButton(btn, path) {
    if (!btn) return;
    const busy = launchInProgress || pendingLaunch != null;
    const isCurrent = !!(currentGame && currentGame.path === path);
    const replacing = !!currentGame && !isCurrent;
    btn.textContent = busy ? "…" : isCurrent ? "■" : replacing ? "⟳" : "▶";
    const label = busy ? "Lancement en cours" : isCurrent ? "Arrêter le jeu" : replacing ? "Remplacer le jeu en cours" : "Lancer le jeu";
    btn.title = label;
    btn.setAttribute("aria-label", label + " : " + gameNameForPath(path));
    btn.disabled = busy;
  }

  function updateGameRowButtons() {
    if (!gamesListEl) return;
    gamesListEl.querySelectorAll(".game-launch-btn").forEach((b) => updateRowLaunchButton(b, b.dataset.path));
  }

  function selectGame(path) {
    selectedPath = path || null;
    renderGames();
    updateLaunchUi();
  }

  function renderGames() {
    if (gamesFilterClearBtn) gamesFilterClearBtn.hidden = !(gamesFilterEl.value || "");
    const needle = (gamesFilterEl.value || "").trim().toLowerCase();
    const shown = needle
      ? allGames.filter((g) => g.name.toLowerCase().includes(needle) || g.path.toLowerCase().includes(needle))
      : allGames;
    const shownApps = needle
      ? allApps.filter((g) => (g.name || "").toLowerCase().includes(needle) || (g.path || "").toLowerCase().includes(needle))
      : allApps;
    gamesCountEl.textContent = needle
      ? `${shown.length} / ${allGames.length} jeu(x)`
      : `${allGames.length} jeu(x)`;
    gamesListEl.textContent = "";
    const frag = document.createDocumentFragment();
    const addSectionTitle = (text) => {
      const title = document.createElement("li");
      title.className = "gamesSectionTitle";
      title.textContent = text;
      frag.append(title);
    };
    const addRow = (g, isApp) => {
      const li = document.createElement("li");
      li.className = (isApp ? "app-row" : "game-row") + (g.path === selectedPath ? " selected" : "");
      li.dataset.path = g.path;
      const mtimeMs = Number(g.mtime) * 1000;
      li.title = isApp
        ? g.name + " · application"
        : g.path + (Number.isFinite(mtimeMs) && mtimeMs > 0
          ? " · modifié le " + new Date(mtimeMs).toLocaleString()
          : "");
      li.tabIndex = 0;
      const iconWrap = document.createElement("span");
      iconWrap.className = "game-icon-wrap";
      iconWrap.setAttribute("aria-hidden", "true");
      iconWrap.textContent = isApp ? "📺" : "🎮";
      const iconSrc = isApp ? g.icon : "/api/game-icon?path=" + encodeURIComponent(g.path);
      if (iconSrc) {
        const icon = document.createElement("img");
        icon.className = "game-icon";
        icon.alt = "";
        icon.loading = "lazy";
        icon.decoding = "async";
        icon.src = iconSrc;
        icon.addEventListener("load", () => iconWrap.classList.add("has-icon"));
        icon.addEventListener("error", () => icon.remove());
        iconWrap.append(icon);
      }
      const name = document.createElement("span");
      name.className = "game-name";
      name.textContent = g.name;
      const kind = document.createElement("span");
      kind.className = "game-kind " + g.kind;
      kind.textContent = g.kind === "app" ? "appli" : g.kind;
      const run = document.createElement("button");
      run.type = "button";
      run.className = "game-launch-btn";
      run.dataset.path = g.path;
      li.append(iconWrap, name, kind, run);
      updateRowLaunchButton(run, g.path);
      frag.append(li);
    };
    if (shownApps.length) {
      addSectionTitle("Applis");
      for (const g of shownApps) addRow(g, true);
    }
    if (shown.length) {
      if (shownApps.length) addSectionTitle("Jeux");
      for (const g of shown) addRow(g, false);
    }
    gamesListEl.append(frag);
  }

  let gamesSignature = null;
  let gamesRefreshBusy = false;
  let gamesLoadedOnce = false;
  function gamesListSignature(list) {
    return list
      .map((g) => `${g.path}\u0001${g.mtime}\u0001${g.name}\u0001${g.kind}`)
      .join("\u0002");
  }
  function appsListSignature(list) {
    return list
      .map((g) => `${g.path}\u0001${g.name}\u0001${g.kind}\u0001${g.icon || ""}`)
      .join("\u0002");
  }
  async function loadGames() {
    if (gamesRefreshBusy) return false;
    gamesRefreshBusy = true;
    try {
      const resp = await fetch("/api/games", { cache: "no-store" });
      if (!resp.ok) throw new Error("HTTP " + resp.status);
      const data = await resp.json();
      const next = Array.isArray(data.games) ? data.games : [];
      const nextApps = Array.isArray(data.apps) ? data.apps : [];
      const sig = gamesListSignature(next) + "\u0003" + appsListSignature(nextApps);
      if (gamesLoadedOnce && sig === gamesSignature) return true;
      gamesSignature = sig;
      allGames = next;
      allApps = nextApps;
      if (
        selectedPath &&
        !allGames.some((g) => g.path === selectedPath) &&
        !allApps.some((g) => g.path === selectedPath)
      ) {
        selectedPath = null;
      }
      applyGamesSort();
      renderGames();
      updateLaunchUi();
      gamesLoadedOnce = true;
      return true;
    } catch (e) {
      if (!gamesLoadedOnce) gamesCountEl.textContent = "liste indisponible : " + e.message;
      return false;
    } finally {
      gamesRefreshBusy = false;
    }
  }
  const GAMES_REFRESH_MS = 5000;
  // Pendant la lecture vidéo, ne pas sonder /api/games (~100 Ko + scan des
  // paquets) toutes les 5 s : ce pic périodique traversait le tunnel en même
  // temps que le flux et provoquait une micro-saccade toutes les 5 s.
  function gamesPollingPaused() {
    return videoState === "playing";
  }
  setInterval(() => {
    if (!document.hidden && !gamesPollingPaused()) loadGames();
  }, GAMES_REFRESH_MS);
  window.addEventListener("focus", () => {
    if (!gamesPollingPaused()) loadGames();
  });
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && !gamesPollingPaused()) loadGames();
  });

  let onlineViewers = 0;
  let onlinePads = 0;
  function updateOnlineCount(n) {
    const count = Math.max(0, Number(n) || 0);
    onlineViewers = count;
    const el = document.getElementById("onlineCount");
    if (!el) return;
    el.textContent = "👥 " + count;
    el.dataset.count = String(count);
    el.setAttribute("aria-label", "Utilisateurs connectés : " + count);
    el.title = "Utilisateurs connectés : " + count;
  }
  function updatePadCount(n) {
    const count = Math.max(0, Number(n) || 0);
    onlinePads = count;
    const el = document.getElementById("padCount");
    if (!el) return;
    el.textContent = "🎮 " + count;
    el.dataset.count = String(count);
    el.setAttribute("aria-label", "Manettes connectées : " + count);
    el.title = "Manettes connectées : " + count;
  }
  async function refreshOnlineCount() {
    try {
      const r = await fetch("/api/status", { cache: "no-store" });
      if (!r.ok) return;
      const d = await r.json();
      updateOnlineCount(d.viewers);
      updatePadCount(Array.isArray(d.pad_roster) ? d.pad_roster.length : 0);
      if (d.tunnel && typeof d.tunnel === "object") updateTunnelUi(d.tunnel);
    } catch (_) {}
  }
  setInterval(refreshOnlineCount, 1500);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) refreshOnlineCount();
  });
  refreshOnlineCount();
  window.__gshineOnlineState = () => {
    const el = document.getElementById("onlineCount");
    const cs = el ? getComputedStyle(el) : null;
    const pe = document.getElementById("padCount");
    const pcs = pe ? getComputedStyle(pe) : null;
    return {
      count: onlineViewers,
      text: el ? el.textContent : "",
      label: el ? el.getAttribute("aria-label") : "",
      title: el ? el.title : "",
      visible: !!el && cs.display !== "none" && cs.visibility !== "hidden" && el.getBoundingClientRect().width > 0,
      inBrandRow: !!(el && el.closest(".brandRow")),
      pads: onlinePads,
      padText: pe ? pe.textContent : "",
      padLabel: pe ? pe.getAttribute("aria-label") : "",
      padTitle: pe ? pe.title : "",
      padVisible: !!pe && pcs.display !== "none" && pcs.visibility !== "hidden" && pe.getBoundingClientRect().width > 0,
      padInBrandRow: !!(pe && pe.closest(".brandRow")),
    };
  };
  window.__lgpWebstreamOnlineState = window.__gshineOnlineState;
  window.__gshineTunnelState = () => {
    const st = tunnelSnapshot || {};
    const el = tunnelOptionsEl;
    return {
      controlAllowed: tunnelControlAllowed,
      visible: !!el && !el.hidden,
      provider: st.provider || null,
      state: st.state || null,
      url: st.url || null,
      detail: st.detail || null,
      statusText: tunnelStatusEl ? tunnelStatusEl.textContent : "",
      buttonText: tunnelRestartBtnEl ? tunnelRestartBtnEl.textContent : "",
      buttonDisabled: tunnelRestartBtnEl ? !!tunnelRestartBtnEl.disabled : null,
      buttonVisible: tunnelRestartBtnEl ? !tunnelRestartBtnEl.hidden : null,
      linkVisible: tunnelUrlLinkEl ? !tunnelUrlLinkEl.hidden : null,
      linkHref: tunnelUrlLinkEl && !tunnelUrlLinkEl.hidden ? tunnelUrlLinkEl.href : "",
      autostart: !!(tunnelSnapshot && tunnelSnapshot.autostart),
      autostartChecked: tunnelAutostartEl ? !!tunnelAutostartEl.checked : null,
      autostartDisabled: tunnelAutostartEl ? !!tunnelAutostartEl.disabled : null,
      autostartVisible: tunnelAutostartEl && tunnelAutostartLabelEl
        ? tunnelAutostartLabelEl.offsetParent !== null
        : null,
      busy: tunnelRequestBusy || tunnelAutostartBusy,
    };
  };
  window.__lgpWebstreamTunnelState = window.__gshineTunnelState;

  initGamesSort();
  gamesFilterEl.addEventListener("input", renderGames);
  if (gamesFilterClearBtn) {
    gamesFilterClearBtn.addEventListener("click", () => {
      gamesFilterEl.value = "";
      renderGames();
      gamesFilterEl.focus();
    });
  }
  if (gamesSortEl) {
    gamesSortEl.addEventListener("change", () => {
      gamesSort = gamesSortEl.value === "mtime" ? "mtime" : "name";
      try { localStorage.setItem(STORAGE_GAMES_SORT, gamesSort); } catch (_) {}
      applyGamesSort();
      renderGames();
    });
  }

  function sendLaunch() {
    if (!pendingLaunch || !ws || ws.readyState !== WebSocket.OPEN) return;
    const payload = pendingLaunch;
    pendingLaunch = null;
    launchInProgress = true;
    updateLaunchUi();
    ws.send(JSON.stringify({ t: "launch", ...payload }));
    setStatus("lancement du jeu…");
  }

  function launchGame(path) {
    if (path) selectedPath = path;
    if (!selectedPath) return;
    if (launchInProgress || pendingLaunch) return;
    const replacing = !!currentGame;
    if (replacing) prepareReplaceSurface();
    renderGames();
    pendingLaunch = { path: selectedPath, ...currentSettings() };
    launchInProgress = true;
    lastServerQuality = null;
    resetAdaptiveController();
    updateLaunchUi();
    setTimeout(focusGameSurfaceForInput, 0);
    showVideoLoading(
      "Lancement de " + gameNameForPath(selectedPath) + "…",
      replacing
        ? "Fermeture du jeu en cours et démarrage du nouveau…"
        : "Préparation du jeu et du flux vidéo…"
    );
    if (isMobileLayout()) {
      setMobileSheetOpen(false);
      setGamesOpen(false);
      if (chatPanelOpen) setChatOpen(false, false, false);
    }
    if (replacing) {
      try { video.pause(); } catch (_) {}
    }
    if (ws && ws.readyState === WebSocket.OPEN) {
      sendLaunch();
      return;
    }
    resetReconnectState();
    wantConnection = true;
    connectBtn.disabled = true;
    if (!ws) connect();
    playVideo();
  }

  function selectRowAt(index) {
    const rows = Array.from(gamesListEl.querySelectorAll(".game-row, .app-row"));
    if (!rows.length) return;
    const clamped = Math.max(0, Math.min(rows.length - 1, index));
    selectGame(rows[clamped].dataset.path);
    const fresh = gamesListEl.querySelectorAll(".game-row, .app-row")[clamped];
    if (fresh) fresh.focus();
  }

  function rowAction(path) {
    if (!path) return;
    selectedPath = path;
    if (currentGame && currentGame.path === path) {
      requestStopGame();
      return;
    }
    launchGame(path);
  }
  gamesListEl.addEventListener("click", (ev) => {
    const btn = ev.target && ev.target.closest ? ev.target.closest(".game-launch-btn") : null;
    if (btn && btn.dataset.path) {
      ev.stopPropagation();
      rowAction(btn.dataset.path);
      return;
    }
    const row = ev.target && ev.target.closest ? ev.target.closest(".game-row, .app-row") : null;
    if (row && row.dataset.path) selectGame(row.dataset.path);
  });
  gamesListEl.addEventListener("dblclick", (ev) => {
    const row = ev.target && ev.target.closest ? ev.target.closest(".game-row, .app-row") : null;
    if (row && row.dataset.path) rowAction(row.dataset.path);
  });

  gamesListEl.addEventListener("keydown", (ev) => {
    const row = ev.target && ev.target.closest ? ev.target.closest(".game-row, .app-row") : null;
    if (!row) return;
    const rows = Array.from(gamesListEl.querySelectorAll(".game-row, .app-row"));
    const idx = rows.indexOf(row);
    if (ev.key === "Enter" || ev.key === " ") {
      ev.preventDefault();
      selectGame(row.dataset.path);
    } else if (ev.key === "ArrowDown") {
      ev.preventDefault();
      selectRowAt(idx + 1);
    } else if (ev.key === "ArrowUp") {
      ev.preventDefault();
      selectRowAt(idx - 1);
    }
  });

  if (launchBtnEl) {
    launchBtnEl.addEventListener("click", () => {
      if (!selectedPath) return;
      if (launchButtonAction() === "stop") {
        requestStopGame();
        return;
      }
      launchGame(selectedPath);
    });
  }
  if (applyRestartBtn) {
    applyRestartBtn.addEventListener("click", () => {
      if (!pendingRestart || !ws || ws.readyState !== WebSocket.OPEN) return;
      applyRestartBtn.disabled = true;
      setStatus("relance du jeu (réglages en attente)…");
      ws.send(JSON.stringify({ t: "restart" }));
    });
  }
  updateLaunchUi();

  function wsUrl() {
    const proto = location.protocol === "https:" ? "wss:" : "ws:";
    return `${proto}//${location.host}/ws?transport=${encodeURIComponent(transportMode)}&audio=split`;
  }

  function closeWsAudioSocket() {
    if (wsAudioReconnectTimer != null) {
      clearTimeout(wsAudioReconnectTimer);
      wsAudioReconnectTimer = null;
    }
    const sock = wsAudioSocket;
    wsAudioSocket = null;
    if (sock) {
      sock.onopen = null;
      sock.onmessage = null;
      sock.onclose = null;
      sock.onerror = null;
      try { sock.close(); } catch (_) {}
    }
  }

  function connectWsAudio(sid) {
    closeWsAudioSocket();
    if (!sid) return;
    if (typeof AudioDecoder === "undefined") return;
    const proto = location.protocol === "https:" ? "wss:" : "ws:";
    const sock = new WebSocket(
      `${proto}//${location.host}/ws?audio=1&sid=${encodeURIComponent(sid)}`
    );
    sock.binaryType = "arraybuffer";
    wsAudioSocket = sock;
    sock.onopen = () => {
      if (wsAudioSocket !== sock) return;
      sendAudioEnabled();
    };
    sock.onmessage = (ev) => {
      if (wsAudioSocket !== sock) return;
      if (typeof ev.data !== "string") {
        handleWsBinary(ev.data, ev.timeStamp);
        return;
      }
      let msg;
      try { msg = JSON.parse(ev.data); } catch (_) { return; }
      const typ = msg.type || msg.t;
      if (typ === "audio_init") handleWsAudioInit(msg);
      else if (typ === "video_drop") handleVideoDropMessage(msg);
    };
    sock.onclose = () => {
      if (wsAudioSocket !== sock) return;
      wsAudioSocket = null;
      if (!wsIsOpen() || !myChatId) return;
      if (wsAudioReconnectTimer != null) return;
      wsAudioReconnectTimer = setTimeout(() => {
        wsAudioReconnectTimer = null;
        if (wsIsOpen() && myChatId && !wsAudioSocket) connectWsAudio(myChatId);
      }, 500);
    };
    sock.onerror = () => {};
  }

  function cleanupPeer() {
    releaseAllInputs();
    closeWsAudioSocket();
    if (ws) {
      try { ws.close(); } catch (_) {}
      ws = null;
    }
    myChatId = null;
    serverRoster = [];
    stopAllRumbles();
    resetReplaceSurfaceState();
    clearVideoFrame();
    renderPads();
  }

  async function connect(showWaiting = true) {
    cleanupPeer();
    lastPadMsgs = new Map();
    lastPadStates = new Map();
    resolveTransportMode();
    updateTransportSurface();
    if (showWaiting && videoState !== "launching" && videoState !== "waiting") {
      setVideoUi(
        "waiting",
        "Connexion au flux…",
        "En attente de la première image…"
      );
    }
    armVideoFrameWatch();

    ws = new WebSocket(wsUrl());
    ws.binaryType = "arraybuffer";
    const socket = ws;
    ws.onopen = () => {
      if (ws !== socket) return;
      reconnectAttempts = 0;
      reconnectNoticeShown = false;
      tunnelEnded = false;
      setStatus("connecté, attente de l'image…");
      if (recoveredAfterDrop) {
        recoveredAfterDrop = false;
        notifyToast("Le flux et la manette sont de nouveau connectés.", {
          title: "Connexion rétablie",
          kind: "success",
        });
      }
      updateMouseGrabUi();
      sendPadsRoster();
      sendStreamSize();
      sendStreamFps();
      sendStreamStatsFlag();
      sendAudioEnabled();
      const saved = loadClientSettings();
      if (saved) {
        clientSavedSettings = saved;
        if (!settingsEqual(saved, serverSettingsSnapshot)) {
          ws.send(JSON.stringify({ t: "settings", ...saved }));
          serverSettingsSnapshot = saved;
        }
      }
      sendLaunch();
      updateLaunchUi();
      if (touchPadActive()) {
        lastTouchPadSlot = null;
        lastTouchPadMsg = null;
        sendTouchPad(true);
      }
    };
    ws.onerror = () => {
      if (ws !== socket) return;
      setStatus("erreur WebSocket");
    };
    ws.onclose = () => {
      if (ws !== socket) return;
      closeWsAudioSocket();
      releasePointerLock("ws");
      releaseAllInputs();
      updateMouseGrabUi();
      if (wantConnection) {
        setStatus("signalisation fermée");
        scheduleReconnect();
      }
      updateLaunchUi();
    };
    ws.onmessage = async (ev) => {
      if (ws !== socket) return;
      if (typeof ev.data !== "string") {
        handleWsBinary(ev.data, ev.timeStamp);
        return;
      }
      let msg;
      try { msg = JSON.parse(ev.data); } catch (_) { return; }
      const typ = msg.type || msg.t;
      if (typ === "video_init") {
        handleWsVideoInit(msg);
      } else if (typ === "input_ack") {
        handleInputAck(msg);
      } else if (typ === "audio_init") {
        handleWsAudioInit(msg);
      } else if (typ === "ws_pong") {
        const recvAt = Date.now();
        const t0 = Number(msg.t0);
        let rtt = null;
        if (Number.isFinite(t0)) {
          const idx = wsPingOutstanding.findIndex((e) => e.t0 === t0);
          if (idx >= 0) {
            rtt = recvAt - wsPingOutstanding[idx].sentAt;
            wsPingOutstanding.splice(idx, 1);
          } else {
            const guess = recvAt - t0;
            if (guess >= 0 && guess < 5000) rtt = guess;
          }
        }
        if (rtt != null && Number.isFinite(rtt) && rtt >= 0) wsRttMs = rtt;
        const srvTs = Number(msg.ts);
        if (
          Number.isFinite(srvTs) &&
          Number.isFinite(t0) &&
          rtt != null &&
          rtt >= 0 &&
          rtt < 5000
        ) {
          wsClockOffsetMs = srvTs - (t0 + recvAt) / 2;
        }
        wsPingPending = wsPingOutstanding.length > 0;
      } else if (typ === "video_drop") {
        handleVideoDropMessage(msg);
      } else if (typ === "game") {
        if (msg.state === "starting") {
          launchInProgress = true;
          setPendingSettings(null, false);
          if (msg.replace && !replacePreviousGame) replacePreviousGame = currentGame;
          if (msg.settings) applySettings(msg.settings, true);
          if (msg.game) currentGame = msg.game;
          setStatus(msg.restart ? "relance du jeu (nouveaux réglages)…" : "démarrage du jeu…");
          if (msg.restart) {
            cancelVideoFrameWatch();
            try { video.pause(); } catch (_) {}
            const nom =
              (msg.game && msg.game.name) ||
              (currentGame && currentGame.name) ||
              "jeu";
            setVideoUi(
              "launching",
              "Relance de " + nom + "…",
              "Application des nouveaux réglages…"
            );
          } else if (msg.replace) {
            prepareReplaceSurface();
            try { video.pause(); } catch (_) {}
            const nom =
              (msg.game && msg.game.name) ||
              (pendingLaunch ? gameNameForPath(pendingLaunch.path) : null) ||
              (currentGame && currentGame.name) ||
              "jeu";
            showVideoLoading(
              "Lancement de " + nom + "…",
              "Fermeture du jeu en cours et démarrage du nouveau…"
            );
          } else if (videoState === "launching") {
            const nom = pendingLaunch
              ? gameNameForPath(pendingLaunch.path)
              : selectedPath
                ? gameNameForPath(selectedPath)
                : "jeu";
            setVideoUi(
              "launching",
              "Lancement de " + nom + "…",
              "Démarrage du jeu dans gamescope…"
            );
          }
          updateLaunchUi();
        } else if (msg.state === "running" || msg.running) {
          if (msg.settings) applySettings(msg.settings);
          activeGameSettings = msg.settings ? Object.assign({}, msg.settings) : null;
          setPendingSettings(null, false);
          replaceSurfaceCleared = false;
          if (msg.restart || msg.replace) playVideo();
          if (msg.game) currentGame = msg.game;
          replacePreviousGame = null;
          launchInProgress = false;
          pendingLaunch = null;
          if (typeof msg.started_at === "number") {
            gameStartedAtMs = msg.started_at * 1000;
          } else if (!gameStartedAtMs) {
            gameStartedAtMs = Date.now();
          }
          const launchedApp = itemIsApp(currentGame);
          const nom = currentGame ? currentGame.name : launchedApp ? "appli" : "jeu";
          const st = msg.settings || currentSettings();
          setActiveQualityMode(st.quality, true);
          let qualityTxt = QUALITY_LABELS[st.quality] || st.quality;
          if (st.quality === "auto" && adaptiveController) {
            const ast = adaptiveController.state();
            qualityTxt = `Auto (${QUALITY_LABELS[ast.effective] || ast.effective}, ${Adaptive.formatBitrate(ast.bitrate)})`;
          }
          setStatus(
            `${launchedApp ? "appli lancée" : "jeu lancé"} : ${nom} · ${st.size} · ${st.fps} fps · qualité ${qualityTxt}`
          );
          notifyToast(`${nom} · ${st.size} · ${st.fps} fps · qualité ${qualityTxt}`, {
            title: launchedApp ? "Appli lancée" : "Jeu lancé",
            kind: "success",
          });
          if (videoState !== "playing") {
            showVideoWaiting(
              `${launchedApp ? "Appli lancée" : "Jeu lancé"} : ${nom}`,
              "Démarrage de l'affichage…"
            );
          }
          stopBtn.disabled = false;
          updateLaunchUi();
        } else if (msg.state === "stopped") {
          const natural = msg.reason === "process_exit";
          const endedItem = currentGame;
          const endedApp = itemIsApp(endedItem);
          const endedName = currentGame ? currentGame.name : "jeu";
          const exitText = describeExit(msg.returncode, endedItem);
          wantConnection = false;
          currentGame = null;
          activeGameSettings = null;
          replacePreviousGame = null;
          setPendingSettings(null, false);
          launchInProgress = false;
          pendingLaunch = null;
          gameStartedAtMs = null;
          lastServerQuality = null;
          setActiveQualityMode(null);
          resetReplaceSurfaceState();
          cleanupPeer();
          stopBtn.disabled = true;
          connectBtn.disabled = false;
          if (natural) {
            resetVideoStopped(
              "ended",
              endedApp ? "Appli terminée" : "Jeu terminé",
              exitText + " Sélectionnez un jeu puis cliquez sur Lancer."
            );
            setStatus(
              endedApp ? "appli terminée — prêt à lancer un jeu" : "jeu terminé — prêt à lancer un jeu"
            );
            notifyToast(exitText, {
              title: (endedApp ? "Appli terminée : " : "Jeu terminé : ") + endedName,
              kind: "info",
            });
          } else {
            resetVideoStopped(
              "stopped",
              "Arrêté",
              "Sélectionnez un jeu puis cliquez sur Lancer."
            );
            setStatus("arrêté — prêt à lancer un jeu");
            notifyToast(endedName, {
              title: endedApp ? "Appli arrêtée" : "Jeu arrêté",
              kind: "info",
            });
          }
          updateLaunchUi();
        } else if (msg.state === "error") {
          launchInProgress = false;
          pendingLaunch = null;
          setPendingSettings(null, false);
          if (msg.replace) {
            currentGame = null;
            replacePreviousGame = null;
          } else if (replacePreviousGame) {
            currentGame = replacePreviousGame;
            replacePreviousGame = null;
          }
          if (!currentGame) {
            stopBtn.disabled = true;
            gameStartedAtMs = null;
            lastServerQuality = null;
            setActiveQualityMode(null);
            resetReplaceSurfaceState();
            clearVideoFrame();
            setVideoUi("stopped", "Échec du lancement", msg.error || "Erreur inconnue");
          } else {
            // Ancien jeu toujours en cours : réafficher l'ancienne surface.
            resetReplaceSurfaceState();
            resumeWsAudio();
            cancelVideoFrameWatch();
            showVideoWaiting(
              "Reprise du jeu en cours…",
              "Le remplacement a échoué, l'ancien jeu continue."
            );
          }
          const errText = msg.error || "Erreur inconnue";
          setStatus("erreur lancement : " + (msg.error || "inconnue"));
          notifyToast(errText, {
            title: errText.includes("déjà en cours") ? "Lancement refusé" : "Erreur de lancement",
            kind: "error",
          });
          updateLaunchUi();
        }
      } else if (typ === "roster") {
        serverRoster = Array.isArray(msg.pads) ? msg.pads : [];
        updatePadCount(serverRoster.length);
        syncLocalOrderFromRoster();
        renderPads();
        updatePadIndicator();
      } else if (typ === "pad_removed") {
        const sid = typeof msg.station_id === "string" ? msg.station_id : "";
        const key = typeof msg.key === "string" ? msg.key : "";
        if (sid && key) {
          if (sid === clientStationId) {
            applyLocalPadRemoval(key, { suppress: true });
          }
          serverRoster = serverRoster.filter(
            (e) => !(e && e.station_id === sid && e.key === key)
          );
        }
        updatePadCount(serverRoster.length);
        renderPads();
        updatePadIndicator();
      } else if (typ === "settings") {
        if (msg.error) {
          notifyToast(String(msg.error), { title: "Réglages refusés", kind: "error" });
        }
        if (msg.settings) {
          applySettings(msg.settings, true);
          if (msg.active_settings) {
            activeGameSettings = Object.assign({}, msg.active_settings);
          }
          if (msg.pending !== undefined) {
            setPendingSettings(msg.settings, !!msg.pending, msg.active_settings);
          }
          if (msg.changed !== false && !msg.error) {
            const st = msg.settings;
            const ql = QUALITY_LABELS[st.quality] || st.quality;
            const patch =
              msg.patch && typeof msg.patch === "object" && Object.keys(msg.patch).length
                ? msg.patch
                : lastSettingsPatch;
            const applied = settingsAppliedSummary(st, patch, msg.active_settings);
            lastSettingsPatch = null;
            if (msg.pending) {
              const pend = pendingSummary(st, msg.active_settings);
              notifyToast(
                `${pend} — relance le jeu pour appliquer`,
                { title: "Réglages en attente", kind: "info" }
              );
              if (currentGame) {
                setStatus(
                  `jeu lancé : ${currentGame.name} · réglages en attente (${pend})`
                );
              }
            } else {
              notifyToast(applied.text, {
                title: msg.restart ? "Réglages appliqués — relance" : applied.title,
                kind: "info",
              });
              if (currentGame) {
                let qtxt = ql;
                if (st.quality === "auto" && adaptiveController) {
                  const ast = adaptiveController.state();
                  qtxt = `Auto (${QUALITY_LABELS[ast.effective] || ast.effective}, ${Adaptive.formatBitrate(ast.bitrate)})`;
                }
                setStatus(
                  `jeu lancé : ${currentGame.name} · ${st.size} · ${st.fps} fps · qualité ${qtxt}`
                );
              }
            }
          } else if (msg.changed === false) {
            lastSettingsPatch = null;
          }
        }
      } else if (typ === "quality") {
        if (msg.mode) {
          lastServerQuality = {
            mode: msg.mode,
            effective: msg.effective,
            bitrate: msg.bitrate,
            scale: msg.scale,
            stream_size: msg.stream_size || null,
            stream_fps: msg.stream_fps != null ? msg.stream_fps : null,
            at: Date.now(),
          };
          if (
            msg.mode === "auto" &&
            adaptiveController &&
            typeof adaptiveController.syncBitrate === "function" &&
            Number.isFinite(Number(msg.bitrate))
          ) {
            adaptiveController.syncBitrate(Number(msg.bitrate));
          }
          updateQualityEffectiveUi();
        }
      } else if (typ === "stream_size") {
        if (msg.error) {
          notifyToast(String(msg.error), {
            title: "Résolution du flux refusée",
            kind: "error",
          });
        }
      } else if (typ === "stream_fps") {
        if (msg.error) {
          notifyToast(String(msg.error), {
            title: "FPS du flux refusés",
            kind: "error",
          });
        }
      } else if (typ === "rumble") {
        applyRumble(msg);
      } else if (typ === "chat") {
        if (msg.kind === "welcome") {
          myChatId = msg.id || null;
          if (msg.audio === "split") connectWsAudio(myChatId);
          if (chatMessagesEl) chatMessagesEl.textContent = "";
          unreadChat = 0;
          updateChatBadge();
          const history = Array.isArray(msg.history) ? msg.history : [];
          for (const item of history) appendChatMessage(item, false);
        } else if (msg.kind === "message") {
          appendChatMessage(msg, true);
          // TK-43 : chat caché → le message de l'autre joueur s'affiche en
          // notification toast (pseudo en titre, texte échappé via textContent).
          const chatHidden = !chatPanelEl || chatPanelEl.hidden;
          const isOwn = !msg.system && msg.sender && myChatId && msg.sender === myChatId;
          if (!msg.system && !isOwn && chatHidden) {
            notifyToast(msg.text || "", {
              title: msg.user || "Anonyme",
              kind: "info",
              duration: 6000,
            });
          }
        }
      }
    };
  }

  const TUNNEL_RECONNECT_MAX_ATTEMPTS = 2;
  function resetReconnectState() {
    if (reconnectTimer != null) {
      clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
    reconnectAttempts = 0;
    reconnectNoticeShown = false;
    tunnelEnded = false;
  }

  function scheduleReconnect() {
    if (!wantConnection || reconnectTimer || tunnelEnded) return;
    const tunneled = isTunneledAccess();
    if (tunneled && reconnectAttempts >= TUNNEL_RECONNECT_MAX_ATTEMPTS) {
      tunnelEnded = true;
      recoveredAfterDrop = false;
      clearVideoFrame();
      setVideoUi(
        "stopped",
        "Tunnel terminé",
        "Le tunnel public a été coupé ou son lien a expiré. Demande un nouveau lien à l'hôte puis recharge la page."
      );
      notifyToast(
        "Le tunnel public a été coupé ou son lien a expiré. Demande un nouveau lien à l'hôte.",
        { title: "Tunnel terminé", kind: "error", duration: 8000 }
      );
      setStatus("tunnel terminé — demande un nouveau lien à l'hôte");
      updateLaunchUi();
      return;
    }
    recoveredAfterDrop = true;
    clearVideoFrame();
    if (!reconnectNoticeShown) {
      reconnectNoticeShown = true;
      if (tunneled) {
        setVideoUi("waiting", "Tunnel interrompu", "Tentative de reconnexion au tunnel…");
        notifyToast("Tentative de reconnexion au tunnel…", {
          title: "Tunnel interrompu",
          kind: "warning",
        });
      } else {
        setVideoUi("waiting", "Flux interrompu", "Reconnexion au flux en cours…");
        notifyToast("Reconnexion au flux en cours…", {
          title: "Connexion perdue",
          kind: "warning",
        });
      }
    }
    armVideoFrameWatch();
    reconnectTimer = setTimeout(() => {
      reconnectTimer = null;
      if (!wantConnection || tunnelEnded) return;
      reconnectAttempts++;
      connect();
    }, 1500);
  }

  connectBtn.addEventListener("click", () => {
    // Le ▶ de l'en-tête lance le jeu sélectionné s'il y en a un ; sinon il
    // connecte le flux (chat/manettes/spectateur) en le disant clairement.
    if (selectedPath && (!currentGame || currentGame.path !== selectedPath)) {
      launchGame(selectedPath);
      return;
    }
    const noGame = !selectedPath && !currentGame;
    if (noGame) {
      notifyToast("Aucun jeu sélectionné : choisis un jeu dans la liste puis clique sur ▶ pour le lancer.", {
        title: "Lancement",
        kind: "info",
      });
      setStatus("aucun jeu sélectionné");
    }
    resetReconnectState();
    wantConnection = true;
    connectBtn.disabled = true;
    connect(!noGame);
    playVideo();
    if (noGame) {
      setVideoUi(
        "idle",
        "Aucun jeu sélectionné",
        "Choisis un jeu dans la liste puis clique sur ▶ pour le lancer."
      );
    }
  });

  function requestStopGame() {
    if (!ws || ws.readyState !== WebSocket.OPEN) return;
    ws.send(JSON.stringify({ t: "stop" }));
    stopBtn.disabled = true;
    if (launchBtnEl) launchBtnEl.disabled = true;
    setStatus("arrêt du jeu…");
    lastServerQuality = null;
    setActiveQualityMode(null);
    // Écran noir immédiat : ne jamais laisser la dernière image du flux figée
    // le temps que le serveur confirme l'arrêt.
    clearVideoFrame();
    setVideoUi("stopped", "Arrêté", "Fermeture du jeu et du flux…");
  }

  stopBtn.addEventListener("click", () => {
    requestStopGame();
  });

  let fsMenuHideTimer = null;
  let fsMenuCloseTimer = null;
  function setFsMenuRevealed(show) {
    if (fsMenuHideTimer) {
      clearTimeout(fsMenuHideTimer);
      fsMenuHideTimer = null;
    }
    if (fsMenuCloseTimer) {
      clearTimeout(fsMenuCloseTimer);
      fsMenuCloseTimer = null;
    }
    const canShow =
      !!show &&
      document.body.classList.contains("fs-mode") &&
      !isMobileLayout();
    const body = document.body;
    if (canShow) {
      body.classList.remove("fs-reveal-closing");
      body.classList.add("fs-reveal-menu");
      return;
    }
    const wasOpen = body.classList.contains("fs-reveal-menu");
    body.classList.remove("fs-reveal-menu");
    if (wasOpen && body.classList.contains("fs-mode") && !isMobileLayout()) {
      body.classList.add("fs-reveal-closing");
      fsMenuCloseTimer = setTimeout(() => {
        fsMenuCloseTimer = null;
        if (!body.classList.contains("fs-reveal-menu")) {
          body.classList.remove("fs-reveal-closing");
        }
      }, 205);
    } else {
      body.classList.remove("fs-reveal-closing");
    }
  }
  function scheduleFsMenuHide(delay = 350) {
    if (fsMenuHideTimer) clearTimeout(fsMenuHideTimer);
    fsMenuHideTimer = null;
    if (!document.body.classList.contains("fs-reveal-menu")) return;
    fsMenuHideTimer = setTimeout(() => {
      fsMenuHideTimer = null;
      if (!document.body.classList.contains("fs-mode") || isMobileLayout()) return;
      setFsMenuRevealed(false);
    }, delay);
  }
  document.addEventListener(
    "pointermove",
    (ev) => {
      if (!document.body.classList.contains("fs-mode") || isMobileLayout()) return;
      const x = typeof ev.clientX === "number" ? ev.clientX : -1;
      if (x <= 14) {
        if (fsMenuHideTimer) {
          clearTimeout(fsMenuHideTimer);
          fsMenuHideTimer = null;
        }
        setFsMenuRevealed(true);
      } else if (document.body.classList.contains("fs-reveal-menu")) {
        if (x <= 310) {
          if (fsMenuHideTimer) {
            clearTimeout(fsMenuHideTimer);
            fsMenuHideTimer = null;
          }
        } else {
          scheduleFsMenuHide(350);
        }
      }
    },
    { passive: true }
  );
  document.addEventListener("pointerleave", () => scheduleFsMenuHide(200));
  window.addEventListener("blur", () => scheduleFsMenuHide(150));

  function setVisualFullscreen(active) {
    document.body.classList.toggle("fs-mode", !!active);
    // Sur PC, le plein écran masque toute l'interface ; sur mobile on garde
    // la manette tactile et les outils (rotation / masquer manette).
    document.body.classList.toggle("fs-hide-ui", !!active && !isMobileLayout());
    if (!active) {
      if (fsMenuHideTimer) {
        clearTimeout(fsMenuHideTimer);
        fsMenuHideTimer = null;
      }
      if (fsMenuCloseTimer) {
        clearTimeout(fsMenuCloseTimer);
        fsMenuCloseTimer = null;
      }
      document.body.classList.remove("fs-reveal-menu", "fs-reveal-closing");
    }
    if (!active && fullscreenWasActive) {
      try {
        if (screen.orientation && typeof screen.orientation.unlock === "function") {
          screen.orientation.unlock();
        }
      } catch (_) {}
      mobileOrientationLocked = false;
    }
    fullscreenWasActive = !!active;
    updateMobileGameToolsUi();
    updateMobileHeaderAutoHide();
  }
  function syncFullscreenUi() {
    setVisualFullscreen(!!document.fullscreenElement);
  }
  document.addEventListener("fullscreenchange", syncFullscreenUi);
  document.addEventListener("keydown", (ev) => {
    if (ev.key !== "Escape") return;
    if (ev.target && /^(INPUT|SELECT|TEXTAREA)$/.test(ev.target.tagName || "")) return;
    if (document.fullscreenElement) {
      document.exitFullscreen().catch(() => {});
    } else if (document.body.classList.contains("fs-mode")) {
      setVisualFullscreen(false);
    }
  });
  fsBtn.addEventListener("click", () => {
    const el = document.documentElement;
    if (document.fullscreenElement) {
      document.exitFullscreen().catch(() => {});
    } else if (document.body.classList.contains("fs-mode")) {
      setVisualFullscreen(false);
    } else if (el.requestFullscreen) {
      el.requestFullscreen()
        .then(syncFullscreenUi)
        .catch(() => {
          // API refusée (iframe/headless/navigateur) : bascule visuelle seule.
          setVisualFullscreen(true);
        });
    } else {
      setVisualFullscreen(true);
    }
  });

  // ----- En-tête mobile : masquage auto en jeu + réaffichage -----
  function canAutoHideMobileHeader() {
    if (!isMobileLayout() || document.body.classList.contains("fs-hide-ui")) return false;
    if (videoState !== "playing") return false;
    if (mobileSheetOpen) return false;
    if (gamesPanelOpen) return false;
    if (chatPanelOpen) return false;
    if (mobileKeyboardOpen) return false;
    if (pseudoModalEl && !pseudoModalEl.hidden) return false;
    return true;
  }
  function showMobileHeader() {
    if (mobileHeaderHidden) {
      mobileHeaderHidden = false;
      document.body.classList.remove("mobile-header-hidden");
    }
    updateMobileHeaderAutoHide();
  }
  function updateMobileHeaderAutoHide() {
    if (mobileHeaderHideTimer != null) {
      clearTimeout(mobileHeaderHideTimer);
      mobileHeaderHideTimer = null;
    }
    if (!isMobileLayout()) {
      if (mobileHeaderHidden) {
        mobileHeaderHidden = false;
        document.body.classList.remove("mobile-header-hidden");
      }
      return;
    }
    if (mobileHeaderHidden) {
      if (!canAutoHideMobileHeader()) {
        mobileHeaderHidden = false;
        document.body.classList.remove("mobile-header-hidden");
      }
      return;
    }
    if (!canAutoHideMobileHeader()) return;
    mobileHeaderHideTimer = setTimeout(() => {
      mobileHeaderHideTimer = null;
      if (!canAutoHideMobileHeader()) return;
      mobileHeaderHidden = true;
      document.body.classList.add("mobile-header-hidden");
    }, MOBILE_HEADER_IDLE_MS);
  }
  function hideMobileHeaderNow() {
    if (!isMobileLayout() || mobileHeaderHidden || !canAutoHideMobileHeader()) return;
    if (mobileHeaderHideTimer != null) {
      clearTimeout(mobileHeaderHideTimer);
      mobileHeaderHideTimer = null;
    }
    mobileHeaderHidden = true;
    document.body.classList.add("mobile-header-hidden");
  }
  function onMobileHeaderActivity() {
    if (!isMobileLayout() || mobileHeaderHidden) return;
    updateMobileHeaderAutoHide();
  }
  // Un appui hors de l'en-tête (vidéo, zone noire, manette) referme l'en-tête
  // immédiatement au relâchement (et non après 6 s, voire jamais tant qu'on
  // joue puisque chaque touche relançait le minuteur). On attend le relâchement
  // pour ne pas décaler les contrôles sous le doigt pendant l'appui.
  function onMobileHeaderPointerUp(ev) {
    if (!isMobileLayout() || mobileHeaderHidden) return;
    const now = performance.now();
    if (now < mobileHeaderRevealClickGuardUntil || now < mobileSheetDismissClickGuardUntil) return;
    const t = ev && ev.target;
    if (t && t.closest && (t.closest("header") || t.closest("#mobileHeaderRevealBtn"))) return;
    hideMobileHeaderNow();
  }
  // Après un geste qui réaffiche l'en-tête, le navigateur émet encore un
  // `click` au relâchement : selon la position, il tombait sur le bouton ■
  // Arrêter qui vient d'apparaître sous le doigt (au centre en portrait).
  // On avale ce click unique pour que seul le geste d'affichage agisse.
  let mobileHeaderRevealClickGuardUntil = 0;
  function armMobileHeaderClickGuard() {
    mobileHeaderRevealClickGuardUntil = performance.now() + 450;
  }
  window.addEventListener(
    "click",
    (ev) => {
      if (!mobileHeaderRevealClickGuardUntil) return;
      if (performance.now() > mobileHeaderRevealClickGuardUntil) {
        mobileHeaderRevealClickGuardUntil = 0;
        return;
      }
      mobileHeaderRevealClickGuardUntil = 0;
      ev.preventDefault();
      ev.stopPropagation();
      ev.stopImmediatePropagation();
    },
    { capture: true }
  );
  function onMobileHeaderStripReveal(ev) {
    if (!isMobileLayout() || !mobileHeaderHidden) return;
    if (!ev || ev.clientY > 32) return;
    // Réaffiche et neutralise le click synthétique qui suivrait le relâchement.
    armMobileHeaderClickGuard();
    showMobileHeader();
  }
  window.addEventListener("pointerdown", onMobileHeaderActivity, { capture: true, passive: true });
  window.addEventListener("pointerup", onMobileHeaderStripReveal, { capture: true, passive: true });
  window.addEventListener("pointerup", onMobileHeaderPointerUp, { capture: true, passive: true });
  window.addEventListener("keydown", onMobileHeaderActivity, { capture: true });
  if (mobileHeaderRevealBtnEl) {
    mobileHeaderRevealBtnEl.addEventListener("click", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      armMobileHeaderClickGuard();
      showMobileHeader();
    });
  }

  function isPortraitViewport() {
    try {
      if (window.matchMedia) {
        return window.matchMedia("(orientation: portrait)").matches;
      }
    } catch (_) {}
    return window.innerHeight >= window.innerWidth;
  }

  let mobileKeyboardOpen = false;
  const virtualHeldKeys = new Set();
  function sendVirtualKey(code, down) {
    if (!ws || ws.readyState !== WebSocket.OPEN) return false;
    sendInputMsg({ t: "key", code, down: !!down });
    return true;
  }
  function releaseVirtualKeys() {
    for (const code of Array.from(virtualHeldKeys)) {
      sendVirtualKey(code, false);
      virtualHeldKeys.delete(code);
    }
    if (mobileKeyboardEl) {
      mobileKeyboardEl.querySelectorAll(".kbKey.pressed").forEach((el) => el.classList.remove("pressed"));
    }
  }
  function setMobileKeyboardOpen(open) {
    mobileKeyboardOpen = !!open;
    if (!mobileKeyboardOpen) releaseVirtualKeys();
    if (mobileKeyboardEl) mobileKeyboardEl.hidden = !mobileKeyboardOpen;
    if (touchPadEl) touchPadEl.classList.toggle("keyboard-open", mobileKeyboardOpen);
    updateMobileHeaderAutoHide();
    if (keyboardBtnEl) {
      keyboardBtnEl.setAttribute("aria-expanded", mobileKeyboardOpen ? "true" : "false");
      keyboardBtnEl.classList.toggle("off", !mobileKeyboardOpen);
      const label = mobileKeyboardOpen ? "Masquer le clavier" : "Afficher le clavier";
      keyboardBtnEl.title = label;
      keyboardBtnEl.setAttribute("aria-label", label);
    }
  }
  function initMobileKeyboard() {
    if (mobileKeyboardEl) {
      mobileKeyboardEl.addEventListener("contextmenu", (ev) => ev.preventDefault());
      mobileKeyboardEl.addEventListener(
        "touchstart",
        (ev) => {
          if (ev.target && ev.target.closest && ev.target.closest(".kbKey")) {
            ev.preventDefault();
          }
        },
        { passive: false }
      );
      mobileKeyboardEl.querySelectorAll(".kbKey[data-code]").forEach((key) => {
        const code = key.dataset.code;
        const down = (ev) => {
          ev.preventDefault();
          ev.stopPropagation();
          try { key.setPointerCapture(ev.pointerId); } catch (_) {}
          key.classList.add("pressed");
          virtualHeldKeys.add(code);
          sendVirtualKey(code, true);
        };
        const up = (ev) => {
          if (ev) {
            ev.preventDefault();
            ev.stopPropagation();
            try { key.releasePointerCapture(ev.pointerId); } catch (_) {}
          }
          key.classList.remove("pressed");
          if (virtualHeldKeys.delete(code)) sendVirtualKey(code, false);
        };
        key.addEventListener("pointerdown", down);
        key.addEventListener("pointerup", up);
        key.addEventListener("pointercancel", up);
        key.addEventListener("lostpointercapture", () => up(null));
        key.addEventListener("contextmenu", (ev) => ev.preventDefault());
      });
    }
    if (keyboardBtnEl) {
      keyboardBtnEl.addEventListener("click", () => {
        setMobileKeyboardOpen(!mobileKeyboardOpen);
      });
    }
    setMobileKeyboardOpen(false);
  }
  window.__gshineMobileKeyboardState = () => ({
    open: mobileKeyboardOpen,
    buttonVisible: keyboardBtnEl ? getComputedStyle(keyboardBtnEl).display !== "none" : false,
    elementHidden: mobileKeyboardEl ? !!mobileKeyboardEl.hidden : null,
    visible:
      !!mobileKeyboardEl &&
      !mobileKeyboardEl.hidden &&
      getComputedStyle(mobileKeyboardEl).display !== "none",
    held: Array.from(virtualHeldKeys),
    keysCount: mobileKeyboardEl ? mobileKeyboardEl.querySelectorAll(".kbKey[data-code]").length : 0,
  });
  window.__lgpWebstreamMobileKeyboardState = window.__gshineMobileKeyboardState;
  window.__gshineToggleKeyboard = (show) => {
    setMobileKeyboardOpen(show === undefined ? !mobileKeyboardOpen : !!show);
    return window.__gshineMobileKeyboardState();
  };
  window.addEventListener("blur", releaseVirtualKeys);
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) releaseVirtualKeys();
  });

  function initSubmenu(name, btn, body, storageKey, fallback = false) {
    if (!btn || !body) return { isOpen: () => fallback, setOpen: () => {}, toggle: () => {} };
    let open = fallback;
    try {
      const saved = localStorage.getItem(storageKey);
      if (saved === "0") open = false;
      else if (saved === "1") open = true;
    } catch (_) {}
    const apply = () => {
      body.hidden = !open;
      const wrap = body.closest ? body.closest("#settingsSubmenu") : null;
      if (wrap) wrap.classList.toggle("submenuClosed", !open);
      btn.setAttribute("aria-expanded", open ? "true" : "false");
      // Sur mobile le bouton est masqué par CSS ; en PC l'icône ⚙ reste
      // visible avec les autres boutons et bascule l'ouverture/fermeture.
      btn.hidden = name === "settings" ? false : open;
      if (name === "settings") {
        document.body.classList.toggle("desktop-settings-open", open && isDesktopSidebarLayout());
      }
    };
    const ctrl = {
      isOpen: () => open,
      setOpen(next, persist = true) {
        const want = !!next;
        if (want && !open) closeOtherSubmenus(name, persist);
        open = want;
        apply();
        if (persist) {
          try { localStorage.setItem(storageKey, open ? "1" : "0"); } catch (_) {}
        }
      },
      toggle() {
        ctrl.setOpen(!open);
      },
    };
    submenuControllers.set(name, ctrl);
    apply();
    btn.addEventListener("click", () => ctrl.toggle());
    return ctrl;
  }
  const settingsSubmenuCtrl = initSubmenu("settings", settingsSubmenuBtn, settingsSubmenuBody, "gshine.submenu.settings", false);
  // Sur PC, Réglages s'ouvre uniquement par clic sur ⚙ (pas de panneau
  // ouvert au chargement) ; sur mobile le tiroir pilote son ouverture.
  if (isDesktopSidebarLayout() && settingsSubmenuCtrl.isOpen()) {
    settingsSubmenuCtrl.setOpen(false, false);
  }
  const settingsCloseBtn = document.getElementById("settingsCloseBtn");
  if (settingsCloseBtn) {
    settingsCloseBtn.addEventListener("click", () => {
      if (isMobileLayout() && mobileSheetOpen) setMobileSheetOpen(false);
      else settingsSubmenuCtrl.setOpen(false);
    });
  }
  const settingsSubmenuOpen = () => settingsSubmenuCtrl.isOpen();
  // Les manettes sont désormais une section des Réglages & options.
  const padsSubmenuOpen = () => settingsSubmenuOpen();
  window.__gshineMenuState = () => ({
    gamesOpen: gamesPanelOpen,
    chatOpen: chatPanelOpen,
    settingsOpen: settingsSubmenuOpen(),
    settingsBodyHidden: settingsSubmenuBody ? !!settingsSubmenuBody.hidden : null,
    padsOpen: padsSubmenuOpen(),
    padsBodyHidden: padsSubmenuBody ? !!padsSubmenuBody.hidden : null,
    gamesBtnHidden: toggleGamesBtnEl ? !!toggleGamesBtnEl.hidden : null,
    settingsBtnHidden: settingsSubmenuBtn ? !!settingsSubmenuBtn.hidden : null,
    chatBtnHidden: chatBtnEl
      ? !!(chatBtnEl.closest(".chatDock") && getComputedStyle(chatBtnEl.closest(".chatDock")).display === "none")
      : null,
    notificationsEnabled,
    notifyButton: notifyToggleBtnEl
      ? {
          text: notifyToggleBtnEl.textContent,
          pressed: notifyToggleBtnEl.getAttribute("aria-pressed"),
          label: notifyToggleBtnEl.getAttribute("aria-label"),
        }
      : null,
  });
  window.__lgpWebstreamMenuState = window.__gshineMenuState;

  function updateMobileGameButton() {
    if (!mobileGameBtnEl) return;
    const name = currentGame && currentGame.name ? currentGame.name : "";
    if (mobileGameBtnLabelEl) mobileGameBtnLabelEl.textContent = name || "Jeux";
    const label = name
      ? "Afficher le jeu en cours : " + name
      : "Afficher la liste des jeux";
    mobileGameBtnEl.title = label;
    mobileGameBtnEl.setAttribute("aria-label", label);
    mobileGameBtnEl.setAttribute("aria-expanded", gamesPanelOpen ? "true" : "false");
  }

  function updateMobileGameToolsUi() {
    updateMobileGameButton();
    if (touchPadFloatBtnEl) {
      const visible = touchPadEffectiveVisible();
      touchPadFloatBtnEl.setAttribute("aria-expanded", visible ? "true" : "false");
      touchPadFloatBtnEl.classList.toggle("off", !visible);
      touchPadFloatBtnEl.title = visible
        ? "Masquer la manette tactile"
        : "Afficher la manette tactile";
      touchPadFloatBtnEl.setAttribute(
        "aria-label",
        visible ? "Masquer la manette tactile" : "Afficher la manette tactile"
      );
    }
    if (rotateBtnEl) {
      const portrait = isPortraitViewport();
      const label = portrait ? "Passer en paysage" : "Passer en portrait";
      rotateBtnEl.title = label;
      rotateBtnEl.setAttribute("aria-label", label);
      rotateBtnEl.dataset.orientation = portrait ? "portrait" : "landscape";
    }
    updateMobileHeaderAutoHide();
  }

  async function toggleMobileOrientation() {
    const target = isPortraitViewport() ? "landscape" : "portrait";
    mobileOrientationTarget = target;
    mobileOrientationError = null;
    // La plupart des navigateurs mobiles n'autorisent le verrouillage
    // d'orientation qu'en plein écran : on l'entre si nécessaire (sans masquer
    // l'interface mobile).
    try {
      if (!document.fullscreenElement) {
        if (document.documentElement.requestFullscreen) {
          await document.documentElement.requestFullscreen();
          syncFullscreenUi();
        } else if (!document.body.classList.contains("fs-mode")) {
          setVisualFullscreen(true);
        }
      }
    } catch (_) {}
    let locked = false;
    try {
      if (screen.orientation && typeof screen.orientation.lock === "function") {
        await screen.orientation.lock(target);
        locked = true;
      } else {
        mobileOrientationError = "API orientation indisponible";
      }
    } catch (e) {
      mobileOrientationError = e && e.message ? e.message : String(e);
    }
    mobileOrientationLocked = locked;
    if (locked) {
      notifyToast(
        target === "landscape" ? "Orientation paysage demandée" : "Orientation portrait demandée",
        { title: "Rotation", kind: "info" }
      );
    } else {
      notifyToast(
        "Rotation indisponible sur ce navigateur : pivote le téléphone.",
        { title: "Rotation", kind: "warning" }
      );
    }
    updateMobileGameToolsUi();
    return {
      target,
      locked,
      error: mobileOrientationError,
    };
  }
  if (rotateBtnEl) {
    rotateBtnEl.addEventListener("click", () => {
      toggleMobileOrientation();
    });
  }
  if (touchPadFloatBtnEl) {
    touchPadFloatBtnEl.addEventListener("click", () => {
      setTouchPadVisible(!touchPadEffectiveVisible(), true, true);
    });
  }
  if (mobileGameBtnEl) {
    mobileGameBtnEl.addEventListener("click", () => {
      if (gamesPanelOpen) {
        setGamesOpen(false);
        updateMobileGameButton();
        return;
      }
      setMobileSheetOpen(false);
      setChatOpen(false);
      setGamesOpen(true);
      updateMobileGameButton();
      const panel = document.getElementById("gamesPanel");
      const target =
        (panel && panel.querySelector("#gamesList .game-row.selected, #gamesList .app-row.selected")) ||
        document.getElementById("currentGame");
      if (target && typeof target.scrollIntoView === "function") {
        try { target.scrollIntoView({ block: "nearest" }); } catch (_) {}
      }
    });
  }
  function syncResponsivePanels() {
    updateMobileGameToolsUi();
    if (isDesktopSidebarLayout()) {
      if (!gamesPanelOpen) setGamesOpen(true, false);
    }
    const ctrl = submenuControllers.get("settings");
    const open = ctrl ? ctrl.isOpen() : false;
    document.body.classList.toggle("desktop-settings-open", open && isDesktopSidebarLayout());
  }
  window.addEventListener("resize", syncResponsivePanels);
  window.addEventListener("orientationchange", syncResponsivePanels);
  try {
    if (screen.orientation && typeof screen.orientation.addEventListener === "function") {
      screen.orientation.addEventListener("change", syncResponsivePanels);
    }
  } catch (_) {}

  // ----- Manettes : API Gamepad multijoueurs -> messages WebSocket par slot -----
  function neutralMessage(slot) {
    const msg = {
      t: "pad",
      slot,
      a: [0, 0, 0, 0],
      b: new Array(17).fill(0),
      tr: [0, 0],
    };
    if (clientStationId) {
      msg.station_id = clientStationId;
      msg.key = "touchpad";
      msg.pc_name = pcDisplayName();
      msg.name = "Manette tactile";
    }
    return JSON.stringify(msg);
  }

  function readGamepad(gp, slot) {
    const axes = [
      gp.axes[0] || 0,
      gp.axes[1] || 0,
      gp.axes[2] || 0,
      gp.axes[3] || 0,
    ].map((v) => Math.round(v * 1000) / 1000);
    const b = new Array(17).fill(0);
    for (let i = 0; i < 17; i++) {
      const btn = gp.buttons[i];
      if (!btn) continue;
      if (i === 6 || i === 7) {
        b[i] = Math.round((btn.value || 0) * 1000) / 1000;
      } else {
        b[i] = btn.pressed ? 1 : 0;
      }
    }
    const tr = [
      Math.round((gp.buttons[6] ? gp.buttons[6].value || 0 : 0) * 1000) / 1000,
      Math.round((gp.buttons[7] ? gp.buttons[7].value || 0 : 0) * 1000) / 1000,
    ];
    const msg = { t: "pad", slot, a: axes, b, tr };
    const padKey = localPadKeys.get(gp.index) || `pad-${gp.index}`;
    if (clientStationId) {
      msg.station_id = clientStationId;
      msg.key = padKey;
      msg.pc_name = pcDisplayName();
      msg.name = cleanPadName(gp);
    }
    return JSON.stringify(msg);
  }

  function sendPadReset() {
    lastPadMsgs = new Map();
    lastPadStates = new Map();
    stopAllRumbles();
    if (ws && ws.readyState === WebSocket.OPEN) {
      if (clientStationId) {
        ws.send(JSON.stringify({ t: "pad_reset", station_id: clientStationId }));
      } else {
        ws.send(JSON.stringify({ t: "pad_reset" }));
      }
    }
  }

  // ----- Manette tactile (TK-14) : mêmes messages WS que la Gamepad API -----
  const TOUCHPAD_MAX_SLOT = 4;
  const TOUCHPAD_DEADZONE = 0.08;

  function touchPadAutoVisible() {
    // Sur PC, la manette tactile n'est pas affichée par défaut (elle reste
    // disponible via le bouton 🎮) ; sur mobile, elle s'affiche tant
    // qu'aucune manette physique n'est branchée — sauf avec une appli
    // (Jellyfin, Gablue TV, YouTube) qui gère la manette nativement : le pad
    // tactile reste masqué par défaut et s'active au besoin via le bouton 🎮.
    const mobile = isMobileLayout() || isMobileDevice();
    if (!mobile || padsSnapshot.length > 0) return false;
    if (currentGame && currentGame.kind === "app") return false;
    return true;
  }

  function touchPadEffectiveVisible() {
    if (touchPadManual === "on") return true;
    if (touchPadManual === "off") return false;
    return touchPadAutoVisible();
  }

  // La tactile auto-affichée (sans manette physique) n'occupe un slot global
  // qu'une fois réellement utilisée ou activée manuellement : un onglet
  // spectateur ouvert ailleurs ne doit pas voler le Joueur 1.
  function touchPadRosterActive() {
    return touchPadManual === "on" || touchPadClaimed;
  }

  function touchPadSlot() {
    const rosterSlot = rosterSlotForOwnKey("touchpad");
    if (rosterSlot != null) return rosterSlot;
    const order = localOrderKeysForPayload();
    const pos = order.indexOf("touchpad");
    if (pos >= 0 && pos < TOUCHPAD_MAX_SLOT) return pos + 1;
    const used = new Set(padOrder.map((_, idx) => idx + 1));
    for (let slot = 1; slot <= TOUCHPAD_MAX_SLOT; slot++) {
      if (!used.has(slot)) return slot;
    }
    return 1;
  }

  function touchPadNeutral() {
    touchPadAxes = [0, 0, 0, 0];
    touchPadButtons = new Array(17).fill(0);
    touchPadTriggers = [0, 0];
  }

  function touchPadMessage(slot) {
    const msg = {
      t: "pad",
      slot,
      a: touchPadAxes.map((v) => Math.round(v * 1000) / 1000),
      b: touchPadButtons.slice(),
      tr: touchPadTriggers.map((v) => Math.round(v * 1000) / 1000),
    };
    if (clientStationId) {
      msg.station_id = clientStationId;
      msg.key = "touchpad";
      msg.pc_name = pcDisplayName();
      msg.name = "Manette tactile";
    }
    return JSON.stringify(msg);
  }

  function touchPadActive() {
    return (
      touchPadPointers.size > 0 ||
      touchPadAxes.some((v) => v !== 0) ||
      touchPadButtons.some((v) => v !== 0)
    );
  }

  function sendTouchPad(force = false) {
    if (pointerLockActive && touchPadActive()) releasePointerLock("touchpad");
    if (!touchPadVisible && !touchPadActive()) return;
    if (touchPadActive() && !touchPadRosterActive()) {
      touchPadClaimed = true;
      sendPadsRoster();
      renderPads();
    }
    const slot = touchPadSlot();
    if (lastTouchPadSlot !== null && slot !== lastTouchPadSlot && inputWsOpen()) {
      sendInputString(neutralMessage(lastTouchPadSlot));
    }
    const msg = touchPadMessage(slot);
    if (!force && msg === lastTouchPadMsg && slot === lastTouchPadSlot) return;
    lastTouchPadMsg = msg;
    lastTouchPadSlot = slot;
    if (inputWsOpen()) sendInputString(msg);
  }

  function releaseTouchPadPointers(sendNeutral = true) {
    touchPadPointers.clear();
    touchPadNeutral();
    if (touchPadEl) {
      touchPadEl.querySelectorAll(".tpBtn.pressed").forEach((b) => b.classList.remove("pressed"));
      touchPadEl.querySelectorAll(".tpStick").forEach((s) => {
        s.classList.remove("active");
        s.style.transform = "";
        const knob = s.querySelector(".tpKnob");
        if (knob) knob.style.transform = "translate(0px, 0px)";
      });
    }
    const neutralMsg = lastTouchPadSlot !== null ? touchPadMessage(lastTouchPadSlot) : null;
    if (sendNeutral && lastTouchPadSlot !== null && inputWsOpen() && lastTouchPadMsg !== neutralMsg) {
      sendInputString(neutralMessage(lastTouchPadSlot));
    }
    lastTouchPadMsg = neutralMsg;
  }

  function setTouchButton(idx, down) {
    const v = down ? 1 : 0;
    if (idx === 6) {
      touchPadButtons[6] = v;
      touchPadTriggers[0] = v;
    } else if (idx === 7) {
      touchPadButtons[7] = v;
      touchPadTriggers[1] = v;
    } else {
      touchPadButtons[idx] = v;
    }
  }

  function hasButtonPointer(idx) {
    for (const rec of touchPadPointers.values()) {
      if (rec.kind === "button" && rec.index === idx) return true;
    }
    return false;
  }

  function bindTouchPadControls() {
    if (!touchPadEl) return;
    touchPadEl.addEventListener("contextmenu", (ev) => ev.preventDefault());
    // Android : annuler le touchstart (non passif) des contrôles tactiles
    // empêche l'appui long d'ouvrir le menu contextuel / de déclencher sa
    // vibration haptique pendant qu'on maintient un bouton.
    touchPadEl.addEventListener(
      "touchstart",
      (ev) => {
        if (
          ev.target &&
          ev.target.closest &&
          ev.target.closest("[data-tp-btn], .tpSide, .tpCenter, .tpStick, .tpDpad, .tpFace")
        ) {
          ev.preventDefault();
        }
      },
      { passive: false }
    );

    // --- Boutons : pression immédiate, glissement possible entre A/B/X/Y ---
    touchPadEl.querySelectorAll("[data-tp-btn]").forEach((btn) => {
      if (btn.closest(".tpDpad")) return; // croix gérée en 8 directions ci-dessous
      const idx = parseInt(btn.dataset.tpBtn, 10);
      if (!Number.isFinite(idx)) return;
      btn.addEventListener("pointerdown", (ev) => {
        if (ev.button !== undefined && ev.button !== 0 && ev.pointerType === "mouse") return;
        ev.preventDefault();
        ev.stopPropagation();
        try { btn.setPointerCapture(ev.pointerId); } catch (_) {}
        const rec = {
          kind: "button",
          index: idx,
          el: btn,
          originEl: btn,
          slideFace: !!btn.closest(".tpFace"),
        };
        touchPadPointers.set(ev.pointerId, rec);
        setTouchButton(idx, true);
        btn.classList.add("pressed");
        sendTouchPad();
      });
      btn.addEventListener("pointermove", (ev) => {
        const rec = touchPadPointers.get(ev.pointerId);
        if (!rec || rec.kind !== "button" || rec.originEl !== btn || !rec.slideFace) return;
        ev.preventDefault();
        let under = null;
        try { under = document.elementFromPoint(ev.clientX, ev.clientY); } catch (_) {}
        const next = under && under.closest ? under.closest("[data-tp-btn]") : null;
        if (!next || next === rec.el) return;
        if (next.closest(".tpFace") !== rec.originEl.closest(".tpFace")) return;
        const nextIdx = parseInt(next.dataset.tpBtn, 10);
        if (!Number.isFinite(nextIdx) || nextIdx === rec.index) return;
        const oldIdx = rec.index;
        const oldEl = rec.el;
        rec.index = nextIdx;
        rec.el = next;
        if (!hasButtonPointer(oldIdx)) {
          setTouchButton(oldIdx, false);
          oldEl.classList.remove("pressed");
        }
        setTouchButton(nextIdx, true);
        next.classList.add("pressed");
        sendTouchPad();
      });
      const end = (ev) => {
        const rec = touchPadPointers.get(ev.pointerId);
        if (!rec || rec.kind !== "button" || rec.originEl !== btn) return;
        ev.preventDefault();
        touchPadPointers.delete(ev.pointerId);
        const curIdx = rec.index;
        const curEl = rec.el;
        if (!hasButtonPointer(curIdx)) {
          setTouchButton(curIdx, false);
          if (curEl) curEl.classList.remove("pressed");
        }
        sendTouchPad();
      };
      btn.addEventListener("pointerup", end);
      btn.addEventListener("pointercancel", end);
      btn.addEventListener("lostpointercapture", end);
    });

    // --- Croix directionnelle : zone unique 8 directions (glissement fluide,
    // diagonales quand le doigt est proche d'un coin, sans viser un petit bouton).
    const dpadEl = touchPadEl.querySelector(".tpDpad");
    if (dpadEl) {
      const dpadButtons = new Map();
      dpadEl.querySelectorAll("[data-tp-btn]").forEach((b) => {
        const idx = parseInt(b.dataset.tpBtn, 10);
        if (Number.isFinite(idx)) dpadButtons.set(idx, b);
      });
      const applyDpad = (rec, ev) => {
        const nx = (ev.clientX - rec.cx) / (rec.halfW || 1);
        const ny = (ev.clientY - rec.cy) / (rec.halfH || 1);
        let dx = 0;
        let dy = 0;
        const mag = Math.hypot(nx, ny);
        if (mag >= 0.2) {
          dx = Math.abs(nx) >= 0.16 ? Math.sign(nx) : 0;
          dy = Math.abs(ny) >= 0.16 ? Math.sign(ny) : 0;
          if (dx && dy) {
            const ax = Math.abs(nx);
            const ay = Math.abs(ny);
            if (Math.min(ax, ay) / Math.max(ax, ay) < 0.45) {
              if (ax > ay) dy = 0;
              else dx = 0;
            }
          }
        }
        const want = new Set();
        if (dx < 0) want.add(14);
        if (dx > 0) want.add(15);
        if (dy < 0) want.add(12);
        if (dy > 0) want.add(13);
        let changed = false;
        for (const idx of [12, 13, 14, 15]) {
          const on = want.has(idx);
          const was = rec.pressed.has(idx);
          if (on === was) continue;
          changed = true;
          if (on) rec.pressed.add(idx);
          else rec.pressed.delete(idx);
          setTouchButton(idx, on);
          const b = dpadButtons.get(idx);
          if (b) b.classList.toggle("pressed", on);
        }
        return changed;
      };
      const releaseDpad = (rec) => {
        for (const idx of rec.pressed) {
          setTouchButton(idx, false);
          const b = dpadButtons.get(idx);
          if (b) b.classList.remove("pressed");
        }
        rec.pressed.clear();
      };
      dpadEl.addEventListener("pointerdown", (ev) => {
        if (ev.button !== undefined && ev.button !== 0 && ev.pointerType === "mouse") return;
        ev.preventDefault();
        ev.stopPropagation();
        const busy = Array.from(touchPadPointers.values()).some((r) => r.kind === "dpad");
        if (busy) return;
        try { dpadEl.setPointerCapture(ev.pointerId); } catch (_) {}
        const rect = dpadEl.getBoundingClientRect();
        const rec = {
          kind: "dpad",
          el: dpadEl,
          pressed: new Set(),
          cx: rect.left + rect.width / 2,
          cy: rect.top + rect.height / 2,
          halfW: rect.width / 2,
          halfH: rect.height / 2,
        };
        touchPadPointers.set(ev.pointerId, rec);
        applyDpad(rec, ev);
        sendTouchPad();
      });
      dpadEl.addEventListener("pointermove", (ev) => {
        const rec = touchPadPointers.get(ev.pointerId);
        if (!rec || rec.kind !== "dpad" || rec.el !== dpadEl) return;
        ev.preventDefault();
        if (applyDpad(rec, ev)) sendTouchPad();
      });
      const end = (ev) => {
        const rec = touchPadPointers.get(ev.pointerId);
        if (!rec || rec.kind !== "dpad" || rec.el !== dpadEl) return;
        ev.preventDefault();
        releaseDpad(rec);
        touchPadPointers.delete(ev.pointerId);
        sendTouchPad();
      };
      dpadEl.addEventListener("pointerup", end);
      dpadEl.addEventListener("pointercancel", end);
      dpadEl.addEventListener("lostpointercapture", end);
    }

    // --- Joysticks : grande zone tactile par moitié d'écran. Un appui sur la
    // base garde le centre fixe ; un appui ailleurs dans la moitié fait
    // apparaître la base sous le pouce (origine relative au premier contact),
    // puis le pouce pilote immédiatement sans devoir viser un petit cercle.
    touchPadEl.querySelectorAll("[data-tp-zone]").forEach((sideEl) => {
      const side = sideEl.dataset.tpZone === "right" ? "right" : "left";
      const stick = sideEl.querySelector(`[data-tp-stick="${side}"]`);
      if (!stick) return;
      const knob = stick.querySelector(".tpKnob");
      const updateStick = (rec, ev) => {
        const dx = ev.clientX - rec.originX;
        const dy = ev.clientY - rec.originY;
        const rawMag = Math.hypot(dx, dy);
        const ux = rawMag > 0 ? dx / rawMag : 0;
        const uy = rawMag > 0 ? dy / rawMag : 0;
        const norm = Math.min(1, rawMag / rec.radius);
        if (knob) {
          knob.style.transform = `translate(${(ux * norm * rec.radius).toFixed(1)}px, ${(uy * norm * rec.radius).toFixed(1)}px)`;
        }
        let out = 0;
        if (norm > TOUCHPAD_DEADZONE) {
          out = (norm - TOUCHPAD_DEADZONE) / (1 - TOUCHPAD_DEADZONE);
        }
        const a0 = side === "left" ? 0 : 2;
        const x = Math.round(ux * out * 1000) / 1000;
        const y = Math.round(uy * out * 1000) / 1000;
        const changed = touchPadAxes[a0] !== x || touchPadAxes[a0 + 1] !== y;
        touchPadAxes[a0] = x;
        touchPadAxes[a0 + 1] = y;
        return changed;
      };
      sideEl.addEventListener("pointerdown", (ev) => {
        if (ev.button !== undefined && ev.button !== 0 && ev.pointerType === "mouse") return;
        if (
          ev.target &&
          ev.target.closest &&
          ev.target.closest("[data-tp-btn], .tpTriggers, .tpDpad, .tpFace, .tpSmall")
        ) {
          return;
        }
        if (Array.from(touchPadPointers.values()).some((r) => r.kind === "stick" && r.side === side)) return;
        ev.preventDefault();
        ev.stopPropagation();
        try { sideEl.setPointerCapture(ev.pointerId); } catch (_) {}
        const rect = stick.getBoundingClientRect();
        const baseR = Math.min(rect.width, rect.height) / 2 || 48;
        const homeCx = rect.left + rect.width / 2;
        const homeCy = rect.top + rect.height / 2;
        let originX = ev.clientX;
        let originY = ev.clientY;
        if (Math.hypot(ev.clientX - homeCx, ev.clientY - homeCy) <= baseR * 1.05) {
          originX = homeCx;
          originY = homeCy;
        }
        const knobSize = knob ? knob.offsetWidth || baseR * 0.4 : 0;
        const radius = Math.max(24, baseR - knobSize / 2 - 2);
        const rec = {
          kind: "stick",
          side,
          el: sideEl,
          stick,
          originX,
          originY,
          radius,
        };
        touchPadPointers.set(ev.pointerId, rec);
        stick.style.transform = `translate(${(originX - homeCx).toFixed(1)}px, ${(originY - homeCy).toFixed(1)}px)`;
        stick.classList.add("active");
        updateStick(rec, ev);
        sendTouchPad();
      });
      sideEl.addEventListener("pointermove", (ev) => {
        const rec = touchPadPointers.get(ev.pointerId);
        if (!rec || rec.kind !== "stick" || rec.side !== side) return;
        ev.preventDefault();
        updateStick(rec, ev);
        sendTouchPad();
      });
      const end = (ev) => {
        const rec = touchPadPointers.get(ev.pointerId);
        if (!rec || rec.kind !== "stick" || rec.side !== side) return;
        ev.preventDefault();
        touchPadPointers.delete(ev.pointerId);
        stick.classList.remove("active");
        stick.style.transform = "";
        if (knob) knob.style.transform = "translate(0px, 0px)";
        const a0 = side === "left" ? 0 : 2;
        touchPadAxes[a0] = 0;
        touchPadAxes[a0 + 1] = 0;
        sendTouchPad();
      };
      sideEl.addEventListener("pointerup", end);
      sideEl.addEventListener("pointercancel", end);
      sideEl.addEventListener("lostpointercapture", end);
    });
  }

  // ----- Poste / noms propres des manettes (TK-20) -----
  const STORAGE_PC_NAME = "gshine.pcName";
  const STORAGE_PAD_ORDER = "gshine.padOrder";
  const STORAGE_CLIENT_STATION = "gshine.stationId";

  function cleanPadName(gpOrId) {
    const raw = typeof gpOrId === "string" ? gpOrId : (gpOrId && gpOrId.id) || "";
    let name = String(raw || "").replace(/\s+/g, " ").trim();
    name = name.replace(
      /\s*\([^()]*?(?:STANDARD GAMEPAD|Vendor:|Product:|Gshine)[^()]*?\)\s*/gi,
      " "
    );
    name = name.replace(/\s*\((?:Gshine|gshine)\)\s*/g, " ");
    name = name.replace(/^[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-/, "");
    name = name.replace(
      /\s*(?:STANDARD GAMEPAD\s+)?Vendor:\s*[0-9a-fA-F]+\s+Product:\s*[0-9a-fA-F]+\s*/gi,
      " "
    );
    name = name
      .replace(/\s+/g, " ")
      .replace(/^[\s\-–—:]+|[\s\-–—:]+$/g, "")
      .trim();
    if (!name) name = "Manette";
    return name.slice(0, 48);
  }

  function sanitizePcName(raw) {
    return String(raw == null ? "" : raw)
      .replace(/\s+/g, " ")
      .trim()
      .slice(0, 32);
  }

  function defaultPcNameFromStation(stationId) {
    const tail = String(stationId || "")
      .replace(/^cli-/, "")
      .slice(-6);
    return ("Joueur " + (tail || "local")).slice(0, 32);
  }

  function ensureClientStationId() {
    try {
      let id = localStorage.getItem(STORAGE_CLIENT_STATION);
      if (!id || !/^[A-Za-z0-9_-]{4,64}$/.test(id)) {
        const rnd =
          window.crypto && typeof window.crypto.randomUUID === "function"
            ? window.crypto.randomUUID().replace(/-/g, "").slice(0, 12)
            : Math.random().toString(36).slice(2, 12);
        id = "cli-" + rnd;
        localStorage.setItem(STORAGE_CLIENT_STATION, id);
      }
      return id;
    } catch (_) {
      return "cli-" + Math.random().toString(36).slice(2, 12);
    }
  }

  let clientDeviceKeyCache = "";
  let profileSaveTimer = null;
  function clientDeviceKey() {
    if (clientDeviceKeyCache) return clientDeviceKeyCache;
    const parts = [];
    try {
      const uad = navigator.userAgentData;
      if (uad) parts.push(String(uad.platform || ""), uad.mobile ? "m" : "d");
    } catch (_) {}
    parts.push(
      String(navigator.userAgent || ""),
      String(navigator.platform || ""),
      String(navigator.language || ""),
      Array.isArray(navigator.languages) ? navigator.languages.join(",") : "",
      String(navigator.hardwareConcurrency || 0),
      String(navigator.maxTouchPoints || 0),
      String(new Date().getTimezoneOffset())
    );
    try {
      parts.push(
        String(window.screen ? window.screen.width : 0),
        String(window.screen ? window.screen.height : 0),
        String(window.screen ? window.screen.colorDepth : 0),
        String(window.devicePixelRatio || 1)
      );
    } catch (_) {}
    const text = parts.join("|");
    let h1 = 0xdeadbeef;
    let h2 = 0x41c6ce57;
    for (let i = 0; i < text.length; i++) {
      const ch = text.charCodeAt(i);
      h1 = Math.imul(h1 ^ ch, 2654435761);
      h2 = Math.imul(h2 ^ ch, 1597334677);
    }
    h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507);
    h1 ^= Math.imul(h2 ^ (h2 >>> 13), 3266489909);
    h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507);
    h2 ^= Math.imul(h1 ^ (h1 >>> 13), 3266489909);
    const val = 4294967296 * (2097151 & h2) + (h1 >>> 0);
    clientDeviceKeyCache = "dev-" + val.toString(36);
    return clientDeviceKeyCache;
  }

  async function fetchClientProfile(key) {
    if (!key) return null;
    let timer = null;
    const controller = typeof AbortController !== "undefined" ? new AbortController() : null;
    if (controller) timer = setTimeout(() => { try { controller.abort(); } catch (_) {} }, 3000);
    try {
      const resp = await fetch("/api/client-profile?key=" + encodeURIComponent(key), {
        cache: "no-store",
        credentials: "same-origin",
        signal: controller ? controller.signal : undefined,
      });
      if (!resp.ok) return null;
      const data = await resp.json();
      return data && data.profile ? data.profile : null;
    } catch (_) {
      return null;
    } finally {
      if (timer != null) clearTimeout(timer);
    }
  }

  function saveClientProfileNow() {
    if (!pcNameManual || !clientStationId) return;
    const key = clientDeviceKey();
    if (!key) return;
    const params = new URLSearchParams();
    params.set("key", key);
    params.set("station_id", clientStationId);
    params.set("pc_name", pcDisplayName());
    fetch("/api/client-profile?" + params.toString(), {
      cache: "no-store",
      credentials: "same-origin",
    }).catch(() => {});
  }

  function saveClientProfileStreamStats(enabled) {
    const key = clientDeviceKey();
    if (!key) return;
    const params = new URLSearchParams();
    params.set("key", key);
    params.set("stream_stats", enabled ? "1" : "0");
    fetch("/api/client-profile?" + params.toString(), {
      cache: "no-store",
      credentials: "same-origin",
    }).catch(() => {});
  }

  function queueClientProfileSave() {
    if (profileSaveTimer) clearTimeout(profileSaveTimer);
    profileSaveTimer = setTimeout(() => {
      profileSaveTimer = null;
      saveClientProfileNow();
    }, 250);
  }

  function flushClientProfileSave() {
    if (profileSaveTimer) {
      clearTimeout(profileSaveTimer);
      profileSaveTimer = null;
    }
    saveClientProfileNow();
  }

  function pcDisplayName() {
    return pcName || defaultPcName || "Joueur local";
  }

  function loadSavedPadOrder() {
    savedPadOrder = [];
    try {
      const raw = JSON.parse(localStorage.getItem(STORAGE_PAD_ORDER) || "[]");
      if (Array.isArray(raw)) {
        savedPadOrder = raw.filter((x) => typeof x === "string").slice(0, 8);
      }
    } catch (_) {
      savedPadOrder = [];
    }
  }

  function padKeyBase(gp) {
    const raw = String((gp && gp.id) || "manette");
    const lower = raw.trim().toLowerCase();
    let h = 2166136261;
    for (let i = 0; i < lower.length; i++) {
      h ^= lower.charCodeAt(i);
      h = Math.imul(h, 16777619);
    }
    const hash = (h >>> 0).toString(36);
    const slug =
      cleanPadName(raw)
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-+|-+$/g, "")
        .slice(0, 24) || "manette";
    return `${slug}-${hash}`;
  }

  function padKeyMapFor(connected) {
    const counts = new Map();
    const map = new Map();
    const sorted = connected.slice().sort((a, b) => a.index - b.index);
    for (const gp of sorted) {
      const base = padKeyBase(gp);
      const n = (counts.get(base) || 0) + 1;
      counts.set(base, n);
      map.set(gp.index, `${base}#${n}`);
    }
    return map;
  }

  function rosterEntriesSorted() {
    return serverRoster
      .filter((e) => e && e.station_id && e.key)
      .slice()
      .sort((a, b) => (a.slot || 0) - (b.slot || 0));
  }

  function syncLocalOrderFromRoster() {
    if (!serverRoster.length || !clientStationId) return;
    const own = rosterEntriesSorted().filter(
      (e) => e && e.station_id === clientStationId
    );
    if (!own.length) return;
    savedPadOrder = own.map((e) => e.key);
    try {
      localStorage.setItem(STORAGE_PAD_ORDER, JSON.stringify(savedPadOrder));
    } catch (_) {}
    if (!localPadKeys.size) return;
    const next = [];
    for (const e of own) {
      if (e.key === "touchpad") continue;
      const idx = localIndexForKey(e.key);
      if (idx != null && !next.includes(idx)) next.push(idx);
    }
    for (const [idx, key] of localPadKeys.entries()) {
      if (!removedPadKeys.has(key) && !next.includes(idx)) next.push(idx);
    }
    if (next.length) {
      padOrder = next;
      refreshPadOrderKey();
    }
  }

  function localOrderKeysForPayload() {
    const physical = [];
    for (const idx of padOrder) {
      const key = localPadKeys.get(idx);
      if (key && !removedPadKeys.has(key) && !physical.includes(key)) physical.push(key);
    }
    for (const key of localPadKeys.values()) {
      if (key && !removedPadKeys.has(key) && !physical.includes(key)) physical.push(key);
    }
    const physicalSet = new Set(physical);
    const touchActive = touchPadRosterActive();
    const source =
      serverRoster.length && clientStationId
        ? rosterEntriesSorted()
            .filter((e) => e && e.station_id === clientStationId)
            .map((e) => e.key)
        : savedPadOrder.slice();
    const order = [];
    for (const key of source) {
      if (key === "touchpad") {
        if (touchActive && !order.includes("touchpad")) order.push("touchpad");
      } else if (physicalSet.has(key) && !order.includes(key)) {
        order.push(key);
      }
    }
    for (const key of physical) {
      if (!order.includes(key)) order.push(key);
    }
    if (touchActive && !order.includes("touchpad")) order.push("touchpad");
    return order;
  }

  function savePadOrder(connected, keyMap) {
    const conn = connected || padsSnapshot;
    const km = keyMap || padKeyMapFor(conn);
    const physOrder = padOrder.filter((i) => km.has(i)).map((i) => km.get(i));
    const physicalSet = new Set(physOrder);
    const touchActive = touchPadRosterActive();
    const previous = savedPadOrder.slice();
    const tokens = [];
    let touchPlaced = false;
    if (touchActive && previous.includes("touchpad")) {
      let beforeCount = 0;
      for (const k of previous) {
        if (k === "touchpad") break;
        if (physicalSet.has(k)) beforeCount++;
      }
      tokens.push(...physOrder.slice(0, beforeCount));
      tokens.push("touchpad");
      tokens.push(...physOrder.slice(beforeCount));
      touchPlaced = true;
    } else {
      tokens.push(...physOrder);
    }
    if (touchActive && !touchPlaced) tokens.push("touchpad");
    savedPadOrder = tokens;
    try {
      localStorage.setItem(STORAGE_PAD_ORDER, JSON.stringify(savedPadOrder));
    } catch (_) {}
  }

  // Ordre local affiché avant toute connexion WS (ou jeu lancé) : manettes
  // physiques + manette tactile, en respectant savedPadOrder/padOrder.
  function localOrderTokens() {
    const present = padOrder.filter((idx) => padsSnapshot.some((p) => p.index === idx));
    const keyToIdx = new Map();
    for (const idx of present) {
      const key = localPadKeys.get(idx);
      if (key) keyToIdx.set(key, idx);
    }
    const touchVisible = touchPadEffectiveVisible();
    const tokens = [];
    const pushPad = (idx) => {
      if (!present.includes(idx)) return;
      if (tokens.some((t) => t.kind === "pad" && t.index === idx)) return;
      tokens.push({ kind: "pad", index: idx, key: localPadKeys.get(idx) || "" });
    };
    const pushTouch = () => {
      if (!touchVisible) return;
      if (tokens.some((t) => t.kind === "touchpad")) return;
      tokens.push({ kind: "touchpad" });
    };
    for (const key of savedPadOrder) {
      if (key === "touchpad") {
        pushTouch();
        continue;
      }
      const idx = keyToIdx.get(key);
      if (idx != null) pushPad(idx);
    }
    for (const idx of present) pushPad(idx);
    pushTouch();
    return tokens;
  }

  function setLocalOrderTokens(tokens) {
    const nextPadOrder = [];
    const keys = [];
    for (const t of tokens) {
      if (t.kind === "touchpad") {
        keys.push("touchpad");
        continue;
      }
      nextPadOrder.push(t.index);
      const key = localPadKeys.get(t.index);
      if (key) keys.push(key);
    }
    padOrder = nextPadOrder;
    savedPadOrder = keys;
    try { localStorage.setItem(STORAGE_PAD_ORDER, JSON.stringify(keys)); } catch (_) {}
    refreshPadOrderKey();
    sendPadReset();
    optimisticReorderRoster();
    sendPadsRoster();
    renderPads();
    updatePadIndicator();
  }

  function reorderLocalEntry(desc, delta) {
    const tokens = localOrderTokens();
    const find = (d) => {
      if (!d) return -1;
      if (d.key === "touchpad" || d.key === "") {
        if (d.key === "touchpad") return tokens.findIndex((t) => t.kind === "touchpad");
      }
      if (d.index != null) {
        const pos = tokens.findIndex((t) => t.kind === "pad" && t.index === d.index);
        if (pos >= 0) return pos;
      }
      if (d.key) return tokens.findIndex((t) => t.kind === "pad" && t.key === d.key);
      return -1;
    };
    const pos = find(desc);
    if (pos < 0) return false;
    const target = pos + delta;
    if (target < 0 || target >= tokens.length) return false;
    const moved = tokens[pos];
    [tokens[pos], tokens[target]] = [tokens[target], tokens[pos]];
    setLocalOrderTokens(tokens);
    const gp =
      moved.kind === "pad"
        ? padsSnapshot.find((p) => p.index === moved.index)
        : null;
    const label = moved.kind === "touchpad" ? "Manette tactile" : gp ? cleanPadName(gp) : "Manette";
    notifyToast(`${label} → Joueur ${target + 1}`, {
      title: "Manettes réordonnées",
      kind: "info",
    });
    return true;
  }

  function localRosterPayload() {
    const byKey = new Map();
    for (const [idx, key] of localPadKeys.entries()) {
      if (removedPadKeys.has(key)) continue;
      const gp = padsSnapshot.find((p) => p.index === idx);
      if (gp) byKey.set(key, gp);
    }
    const pads = [];
    for (const key of localOrderKeysForPayload()) {
      if (key === "touchpad") {
        if (touchPadRosterActive()) pads.push({ key: "touchpad", name: "Manette tactile" });
        continue;
      }
      const gp = byKey.get(key);
      if (gp) pads.push({ key, name: cleanPadName(gp) });
    }
    return pads.slice(0, 4);
  }

  function sendPadsRoster() {
    if (!ws || ws.readyState !== WebSocket.OPEN || !clientStationId) return;
    ws.send(
      JSON.stringify({
        t: "pads",
        station_id: clientStationId,
        pc_name: pcDisplayName(),
        pads: localRosterPayload(),
      })
    );
  }

  function optimisticOwnRoster() {
    if (!serverRoster.length) return;
    const payload = localRosterPayload();
    const ownKeys = new Set(payload.map((p) => p.key));
    const nameByKey = new Map(payload.map((p) => [p.key, p.name]));
    const pc = pcDisplayName();
    let changed = false;
    const next = [];
    for (const entry of serverRoster) {
      if (!entry || entry.station_id !== clientStationId) {
        next.push(entry);
        continue;
      }
      if (!ownKeys.has(entry.key)) {
        changed = true;
        continue;
      }
      const nm = nameByKey.get(entry.key);
      if (entry.pc_name !== pc || (nm && entry.name !== nm)) {
        changed = true;
        next.push(Object.assign({}, entry, { pc_name: pc, name: nm || entry.name }));
      } else {
        next.push(entry);
      }
    }
    if (changed) serverRoster = next;
  }

  function setPcName(value, opts = {}) {
    const persist = opts.persist !== false;
    const manual = opts.manual !== false;
    const clean = sanitizePcName(value);
    if (manual) pcNameManual = true;
    if (manual && pseudoModalEl && !pseudoModalEl.hidden) {
      hidePseudoPrompt();
    }
    if (clean) {
      pcName = clean;
      if (persist) {
        try { localStorage.setItem(STORAGE_PC_NAME, clean); } catch (_) {}
      }
    } else if (manual) {
      pcName = defaultPcName || "Joueur local";
      if (persist) {
        try { localStorage.removeItem(STORAGE_PC_NAME); } catch (_) {}
      }
    }
    if (pcNameInputEl && !opts.fromInput) {
      pcNameInputEl.value = manual ? clean || pcName : pcDisplayName();
    }
    if (padsPanelEl) padsPanelEl.dataset.pcName = pcDisplayName();
    if (manual) queueClientProfileSave();
    optimisticOwnRoster();
    renderPads();
    updatePadIndicator();
    if (opts.broadcast !== false) sendPadsRoster();
  }

  let pseudoPromptSeen = false;
  function showPseudoPrompt() {
    if (!pseudoModalEl || !pseudoInputEl) return;
    pseudoPromptSeen = true;
    pseudoInputEl.value = pcDisplayName();
    pseudoModalEl.hidden = false;
    if (!isMobileDevice()) {
      try { pseudoInputEl.focus(); pseudoInputEl.select(); } catch (_) {}
    }
  }
  function hidePseudoPrompt() {
    if (pseudoModalEl) pseudoModalEl.hidden = true;
  }
  window.__gshinePseudoPromptState = () => ({
    visible: !!(pseudoModalEl && !pseudoModalEl.hidden),
    inputValue: pseudoInputEl ? pseudoInputEl.value : "",
    storedName: (() => { try { return localStorage.getItem(STORAGE_PC_NAME); } catch (_) { return null; } })(),
    pcName: pcDisplayName(),
  });
  window.__lgpWebstreamPseudoPromptState = window.__gshinePseudoPromptState;
  if (pseudoFormEl) {
    pseudoFormEl.addEventListener("submit", (ev) => {
      ev.preventDefault();
      const clean = sanitizePcName(pseudoInputEl ? pseudoInputEl.value : "");
      const finalName = clean || defaultPcName || "Joueur";
      setPcName(finalName, { persist: true, manual: true, broadcast: true });
      flushClientProfileSave();
      hidePseudoPrompt();
      pseudoPromptSeen = true;
    });
  }

  async function initPcState() {
    clientStationId = ensureClientStationId();
    // Pseudo par défaut propre à ce navigateur (le nom d'hôte de l'URL est
    // celui du serveur, pas du joueur) ; éditable et mémorisé.
    defaultPcName = defaultPcNameFromStation(clientStationId);
    let saved = null;
    try { saved = localStorage.getItem(STORAGE_PC_NAME); } catch (_) {}
    let hasSavedPcName = false;
    if (saved) {
      const clean = sanitizePcName(saved);
      if (clean) {
        pcNameManual = true;
        pcName = clean;
        hasSavedPcName = true;
      }
    }
    if (!pcNameManual) pcName = defaultPcName;
    if (pcNameInputEl) {
      pcNameInputEl.value = pcDisplayName();
      pcNameInputEl.addEventListener("input", () => {
        // Ne pas réécrire le champ pendant la frappe : sinon l'espace en fin
        // de mot est supprimé à chaque touche et le champ vide se remplit
        // aussitôt du pseudo par défaut (impossible de taper « Jean Pierre »).
        setPcName(pcNameInputEl.value, { persist: true, manual: true, fromInput: true });
      });
      pcNameInputEl.addEventListener("change", () => {
        const clean = sanitizePcName(pcNameInputEl.value);
        pcNameInputEl.value = clean || pcDisplayName();
        flushClientProfileSave();
      });
    }
    if (padsPanelEl) padsPanelEl.dataset.pcName = pcDisplayName();
    loadSavedPadOrder();
    if (!hasSavedPcName) {
      // Nouvelle origine (tunnel Cloudflare, local, Tailscale) : le profil
      // serveur indexé par l'empreinte de l'appareil restaure pseudo + station
      // sans redemander le nom.
      const profile = await fetchClientProfile(clientDeviceKey());
      if (profile && typeof profile.stream_stats === "boolean") {
        let localStats = null;
        try { localStats = localStorage.getItem("gshine.streamStats"); } catch (_) {}
        if (localStats !== "0" && localStats !== "1") {
          setStreamStatsEnabled(profile.stream_stats, { fromProfile: true });
        }
      }
      if (profile && typeof profile.pc_name === "string") {
        const clean = sanitizePcName(profile.pc_name);
        if (clean) {
          if (
            typeof profile.station_id === "string" &&
            /^[A-Za-z0-9_-]{4,64}$/.test(profile.station_id)
          ) {
            clientStationId = profile.station_id;
            try { localStorage.setItem(STORAGE_CLIENT_STATION, clientStationId); } catch (_) {}
            defaultPcName = defaultPcNameFromStation(clientStationId);
          }
          pcName = clean;
          pcNameManual = true;
          hasSavedPcName = true;
          try { localStorage.setItem(STORAGE_PC_NAME, clean); } catch (_) {}
          if (pcNameInputEl) pcNameInputEl.value = clean;
          if (padsPanelEl) padsPanelEl.dataset.pcName = clean;
        }
      }
      if (!hasSavedPcName) {
        // Premier login : pas de dialogue, pseudo aléatoire « Joueur xxxxxx »
        // (suffixe du stationId) mémorisé et modifiable plus tard dans le chat.
        pcName = defaultPcName;
        pcNameManual = true;
        hasSavedPcName = true;
        try { localStorage.setItem(STORAGE_PC_NAME, pcName); } catch (_) {}
        if (pcNameInputEl) pcNameInputEl.value = pcName;
        if (padsPanelEl) padsPanelEl.dataset.pcName = pcName;
        queueClientProfileSave();
      }
    } else {
      queueClientProfileSave();
    }
  }

  function padShortName(gp) {
    return cleanPadName(gp).slice(0, 44);
  }

  function rosterSlotForOwnKey(key) {
    if (serverRoster.length && clientStationId) {
      const entry = serverRoster.find(
        (e) => e && e.station_id === clientStationId && e.key === key
      );
      if (entry && entry.slot) return entry.slot;
    }
    return null;
  }

  function localSlotForPad(pad) {
    const key = pad && localPadKeys.get(pad.index);
    const rosterSlot = key ? rosterSlotForOwnKey(key) : null;
    if (rosterSlot != null) return rosterSlot;
    const pos = pad ? padOrder.indexOf(pad.index) : -1;
    return pos >= 0 ? pos + 1 : 1;
  }

  function updatePadIndicator() {
    if (!padStatusEl) return;
    const pads = padsSnapshot;
    let physicalText;
    if (!pads.length) {
      physicalText = "manette : aucune";
    } else if (pads.length === 1) {
      physicalText = `manette : Joueur ${localSlotForPad(pads[0])} · ${padShortName(pads[0])}`;
    } else {
      physicalText =
        `manettes : ${pads.length} · ` +
        pads.map((p) => `J${localSlotForPad(p)} ${padShortName(p)}`).join(", ");
    }
    const visible = touchPadEffectiveVisible();
    const touchSlot = rosterSlotForOwnKey("touchpad") || touchPadSlot();
    const touchText = visible
      ? `tactile : active (Joueur ${touchSlot})`
      : "tactile : masquée";
    const text = physicalText + " · " + touchText;
    const slots = pads.map((p) => localSlotForPad(p)).sort((a, b) => a - b);
    padStatusEl.dataset.slots = String(slots.length ? slots[0] : 0);
    padStatusEl.dataset.slotList = slots.join(",");
    if (touchPadEl) touchPadEl.dataset.slotColor = String(touchSlot);
    if (text === padStatusKey) return;
    padStatusKey = text;
    padStatusEl.textContent = text;
    padStatusEl.dataset.physical = String(pads.length);
    padStatusEl.dataset.touch = visible ? "on" : "off";
  }

  function updateTouchPadUi() {
    if (touchPadEl) touchPadEl.hidden = !touchPadVisible;
    if (touchPadBtnEl) {
      touchPadBtnEl.setAttribute("aria-expanded", touchPadVisible ? "true" : "false");
      touchPadBtnEl.title = touchPadVisible
        ? "Masquer la manette tactile"
        : "Afficher la manette tactile";
    }
    updateMobileGameToolsUi();
    updatePadIndicator();
  }

  function setTouchPadVisible(show, persist = true, manual = true) {
    if (manual) {
      touchPadManual = show ? "on" : "off";
      if (persist) {
        try { localStorage.setItem("gshine.touchPad", touchPadManual); } catch (_) {}
      }
    }
    touchPadVisible = !!show;
    if (touchPadVisible) touchPadRemoved = false;
    if (!touchPadVisible) {
      touchPadClaimed = false;
      releaseTouchPadPointers(true);
    }
    updateTouchPadUi();
    optimisticOwnRoster();
    renderPads();
    sendPadsRoster();
  }

  function syncTouchPadAuto() {
    // Appelée par updateLaunchUi() dès le chargement de l'état initial, avant
    // initTouchPad() et donc avant l'initialisation des constantes du pad
    // tactile (TDZ sur TOUCHPAD_MAX_SLOT) : ne rien faire tant que le pad
    // n'est pas initialisé.
    if (!touchPadInitialized) return;
    if (touchPadManual !== null) return;
    const want = touchPadAutoVisible();
    if (want === touchPadVisible) return;
    touchPadVisible = want;
    if (!touchPadVisible) {
      touchPadClaimed = false;
      releaseTouchPadPointers(false);
    }
    updateTouchPadUi();
    optimisticOwnRoster();
    renderPads();
    sendPadsRoster();
  }

  function initTouchPad() {
    try {
      const savedTouch = localStorage.getItem("gshine.touchPad");
      if (savedTouch === "on" || savedTouch === "off") touchPadManual = savedTouch;
    } catch (_) {}
    touchPadVisible = touchPadEffectiveVisible();
    if (touchPadBtnEl) {
      touchPadBtnEl.addEventListener("click", () => {
        setTouchPadVisible(!touchPadEffectiveVisible(), true, true);
      });
    }
    bindTouchPadControls();
    touchPadInitialized = true;
    updateTouchPadUi();
    renderPads();
    syncTouchPadAuto();
  }

  function localIndexForKey(key) {
    for (const [idx, k] of localPadKeys.entries()) {
      if (k === key) return idx;
    }
    return null;
  }

  function appendPadInfo(li, displayName, pcLabel, rawTitle) {
    const info = document.createElement("span");
    info.className = "pad-info";
    const name = document.createElement("span");
    name.className = "pad-name";
    name.title = rawTitle || displayName;
    name.textContent = displayName;
    const pc = document.createElement("span");
    pc.className = "pad-pc";
    pc.textContent = "Pseudo : " + pcLabel;
    info.append(name, pc);
    li.append(info);
  }

  function appendRemovePadButton(li, slotNumber, displayName, stationId, key) {
    const remove = document.createElement("button");
    remove.type = "button";
    remove.className = "pad-remove-btn";
    remove.dataset.station = stationId || "";
    remove.dataset.padKey = key || "";
    remove.dataset.slot = String(slotNumber);
    remove.textContent = "Retirer";
    remove.title = `Retirer ${displayName} (libère Joueur ${slotNumber})`;
    remove.setAttribute(
      "aria-label",
      `Retirer ${displayName} (Joueur ${slotNumber})`
    );
    li.append(remove);
  }

  function appendRemovedPadRow(stationId, key, displayName) {
    const li = document.createElement("li");
    li.className = "pad-row pad-removed-row";
    li.dataset.slotColor = "removed";
    li.dataset.local = "0";
    li.dataset.station = stationId || clientStationId;
    li.dataset.padKey = key || "";
    const spacer = document.createElement("span");
    spacer.className = "pad-handle-spacer";
    spacer.textContent = "🎮";
    spacer.setAttribute("aria-hidden", "true");
    li.append(spacer);
    const slot = document.createElement("span");
    slot.className = "pad-slot";
    slot.textContent = "Retirée";
    li.append(slot);
    appendPadInfo(li, displayName, pcDisplayName(), displayName);
    const readd = document.createElement("button");
    readd.type = "button";
    readd.className = "pad-readd-btn";
    readd.dataset.station = stationId || clientStationId;
    readd.dataset.padKey = key || "";
    readd.textContent = "Réattribuer";
    readd.title = `Réattribuer ${displayName}`;
    readd.setAttribute("aria-label", `Réattribuer ${displayName}`);
    li.append(readd);
    padsListEl.append(li);
  }

  function focusPadHandle(desc) {
    if (!padsListEl || !desc) return;
    const handles = Array.from(padsListEl.querySelectorAll(".pad-handle"));
    const handle =
      handles.find((h) => {
        if (desc.index != null && h.dataset.index === String(desc.index)) return true;
        return (
          desc.key &&
          (h.dataset.padKey || "") === desc.key &&
          (!desc.station || (h.dataset.station || "") === desc.station)
        );
      }) || null;
    if (handle) handle.focus();
  }

  function appendTouchRow(slotNumber, pcLabel, opts = {}) {
    const li = document.createElement("li");
    li.className = "pad-row pad-touch-row";
    li.dataset.slotColor = String(slotNumber);
    li.dataset.local = "0";
    const rowStation = opts.stationId || clientStationId;
    const rowKey = opts.key || "touchpad";
    li.dataset.station = rowStation;
    li.dataset.padKey = rowKey;
    const handle = document.createElement("button");
    handle.type = "button";
    handle.className = "pad-handle pad-grip";
    handle.dataset.station = rowStation;
    handle.dataset.padKey = rowKey;
    handle.textContent = "⋮⋮";
    handle.title = "Glisser pour réordonner (flèches clavier)";
    handle.setAttribute("aria-label", "Glisser pour réordonner Manette tactile");
    attachPadDragHandle(handle, li, { index: null, station: rowStation, key: rowKey });
    li.append(handle);
    const slot = document.createElement("span");
    slot.className = "pad-slot";
    slot.textContent = "Joueur " + slotNumber;
    li.append(slot);
    appendPadInfo(li, "Manette tactile", pcLabel, "Manette tactile");
    const kind = document.createElement("span");
    kind.className = "game-kind";
    kind.textContent = "tactile";
    li.append(kind);
    const up = document.createElement("button");
    up.type = "button";
    up.className = "pad-btn pad-up";
    up.dataset.station = rowStation;
    up.dataset.padKey = rowKey;
    up.textContent = "↑";
    up.title = "Monter";
    up.hidden = !!opts.upDisabled;
    up.setAttribute("aria-disabled", opts.upDisabled ? "true" : "false");
    const down = document.createElement("button");
    down.type = "button";
    down.className = "pad-btn pad-down";
    down.dataset.station = rowStation;
    down.dataset.padKey = rowKey;
    down.textContent = "↓";
    down.title = "Descendre";
    down.hidden = !!opts.downDisabled;
    down.setAttribute("aria-disabled", opts.downDisabled ? "true" : "false");
    li.append(up, down);
    appendRemovePadButton(li, slotNumber, "Manette tactile", rowStation, rowKey);
    padsListEl.append(li);
  }

  function attachPadDragHandle(handle, li, descriptor) {
    const desc =
      typeof descriptor === "number" || descriptor == null
        ? {
            index: descriptor,
            station: li.dataset.station || clientStationId,
            key: li.dataset.padKey || "",
          }
        : descriptor;
    handle.addEventListener("pointerdown", (ev) => {
      if (ev.button !== undefined && ev.button !== 0 && ev.pointerType === "mouse") return;
      ev.preventDefault();
      ev.stopPropagation();
      startPadDrag(ev, handle, li, desc);
    });
    handle.addEventListener("keydown", (ev) => {
      if (ev.key !== "ArrowUp" && ev.key !== "ArrowDown") return;
      ev.preventDefault();
      const delta = ev.key === "ArrowUp" ? -1 : 1;
      if (serverRoster.length && desc.key && desc.station) {
        if (reorderRosterEntry(desc.station, desc.key, delta)) focusPadHandle(desc);
        return;
      }
      if (desc.index != null || desc.key === "touchpad") {
        if (reorderLocalEntry(desc, delta)) focusPadHandle(desc);
      }
    });
  }

  function appendPhysicalPadRow(idx, slotNumber, displayName, pcLabel, opts = {}) {
    const li = document.createElement("li");
    const isLocal = !!opts.local;
    const rowStation = opts.stationId || clientStationId;
    const key = opts.key || (isLocal ? localPadKeys.get(idx) : "") || "";
    li.className = "pad-row" + (isLocal ? "" : " pad-remote");
    li.dataset.slotColor = String(slotNumber);
    li.dataset.local = isLocal ? "1" : "0";
    li.dataset.padKey = key;
    li.dataset.station = rowStation;
    if (isLocal && idx != null) li.dataset.index = String(idx);
    const handle = document.createElement("button");
    handle.type = "button";
    handle.className = "pad-handle pad-grip";
    if (isLocal && idx != null) handle.dataset.index = String(idx);
    handle.dataset.station = rowStation;
    handle.dataset.padKey = key;
    handle.textContent = "⋮⋮";
    handle.title = "Glisser pour réordonner (flèches clavier)";
    handle.setAttribute("aria-label", `Glisser pour réordonner ${displayName}`);
    attachPadDragHandle(handle, li, {
      index: isLocal && idx != null ? idx : null,
      station: rowStation,
      key,
    });
    li.append(handle);
    const slot = document.createElement("span");
    slot.className = "pad-slot";
    slot.textContent = "Joueur " + slotNumber;
    li.append(slot);
    appendPadInfo(li, displayName, pcLabel, opts.rawTitle);
    const up = document.createElement("button");
    up.type = "button";
    up.className = "pad-btn pad-up";
    if (isLocal && idx != null) up.dataset.index = String(idx);
    up.dataset.station = rowStation;
    up.dataset.padKey = key;
    up.textContent = "↑";
    up.title = "Monter";
    up.hidden = !!opts.upDisabled;
    up.setAttribute("aria-disabled", opts.upDisabled ? "true" : "false");
    const down = document.createElement("button");
    down.type = "button";
    down.className = "pad-btn pad-down";
    if (isLocal && idx != null) down.dataset.index = String(idx);
    down.dataset.station = rowStation;
    down.dataset.padKey = key;
    down.textContent = "↓";
    down.title = "Descendre";
    down.hidden = !!opts.downDisabled;
    down.setAttribute("aria-disabled", opts.downDisabled ? "true" : "false");
    li.append(up, down);
    appendRemovePadButton(li, slotNumber, displayName, rowStation, key);
    padsListEl.append(li);
  }

  function renderPads() {
    if (!padsListEl) return;
    const active = document.activeElement;
    const focusedHandle =
      active && active.classList && active.classList.contains("pad-handle")
        ? {
            index: active.dataset.index || null,
            station: active.dataset.station || "",
            key: active.dataset.padKey || "",
          }
        : null;
    padsListEl.textContent = "";
    const byIndex = new Map(padsSnapshot.map((p) => [p.index, p]));
    const rows = padOrder.filter((idx) => byIndex.has(idx));
    if (serverRoster.length) {
      const entries = rosterEntriesSorted();
      const total = entries.length;
      const usedLocalIdx = new Set();
      entries.forEach((entry, pos) => {
        const pcLabel = entry.pc_name || pcDisplayName();
        if (entry.key === "touchpad") {
          appendTouchRow(entry.slot, pcLabel, {
            stationId: entry.station_id,
            key: entry.key,
            upDisabled: pos <= 0,
            downDisabled: pos >= total - 1,
          });
          return;
        }
        const own = entry.station_id === clientStationId;
        let idx = own ? localIndexForKey(entry.key) : null;
        if (own && (idx === null || !byIndex.has(idx) || usedLocalIdx.has(idx))) {
          // Repli si la clé a changé (index de manette différent, ancien
          // roster) : apparier par nom puis par première manette locale libre.
          const free = padOrder.filter((i) => byIndex.has(i) && !usedLocalIdx.has(i));
          const byName = free.find((i) => cleanPadName(byIndex.get(i)) === entry.name);
          idx = byName != null ? byName : (free.length === 1 ? free[0] : null);
        }
        if (own && idx !== null && byIndex.has(idx)) {
          usedLocalIdx.add(idx);
          appendPhysicalPadRow(idx, entry.slot, entry.name || cleanPadName(byIndex.get(idx)), pcLabel, {
            local: true,
            key: entry.key,
            stationId: entry.station_id,
            rawTitle: byIndex.get(idx).id || "",
            upDisabled: pos <= 0,
            downDisabled: pos >= total - 1,
          });
        } else {
          appendPhysicalPadRow(null, entry.slot, entry.name || "Manette", pcLabel, {
            local: false,
            key: entry.key,
            stationId: entry.station_id,
            upDisabled: pos <= 0,
            downDisabled: pos >= total - 1,
          });
        }
      });
    } else {
      const tokens = localOrderTokens();
      const total = tokens.length;
      tokens.forEach((tok, pos) => {
        if (tok.kind === "touchpad") {
          appendTouchRow(pos + 1, pcDisplayName(), {
            stationId: clientStationId,
            key: "touchpad",
            upDisabled: pos <= 0,
            downDisabled: pos >= total - 1,
          });
          return;
        }
        const idx = tok.index;
        const gp = byIndex.get(idx);
        if (!gp) return;
        appendPhysicalPadRow(idx, pos + 1, cleanPadName(gp), pcDisplayName(), {
          local: true,
          key: localPadKeys.get(idx),
          stationId: clientStationId,
          rawTitle: gp.id || "",
          upDisabled: pos <= 0,
          downDisabled: pos >= total - 1,
        });
      });
    }
    for (const [key, info] of removedPadInfo.entries()) {
      if (!removedPadKeys.has(key)) continue;
      appendRemovedPadRow(clientStationId, key, info.name || "Manette");
    }
    if (touchPadRemoved) {
      appendRemovedPadRow(clientStationId, "touchpad", "Manette tactile");
    }
    if (!padsListEl.children.length) {
      const li = document.createElement("li");
      li.className = "pad-empty";
      li.textContent = "aucune manette";
      padsListEl.append(li);
    }
    if (focusedHandle) {
      focusPadHandle(focusedHandle);
    }
  }

  function clearPadDropUi() {
    if (!padsListEl) return;
    padsListEl.querySelectorAll(".pad-row").forEach((li) => {
      li.classList.remove("pad-drop-before", "pad-drop-after", "pad-dragging");
    });
  }

  function padDropTargetAt(clientX, clientY) {
    if (!padDrag || !padsListEl) return null;
    let best = null;
    padsListEl
      .querySelectorAll(".pad-row[data-station][data-pad-key]:not(.pad-removed-row)")
      .forEach((li) => {
        if (li === padDrag.el) return;
        const rowStation = li.dataset.station || "";
        const rowKey = li.dataset.padKey || "";
        if (!rowStation || !rowKey) return;
        if (rowStation === padDrag.station && rowKey === padDrag.key) return;
        const idxRaw = li.dataset.index;
        const idx = idxRaw != null && idxRaw !== "" ? parseInt(idxRaw, 10) : null;
        const r = li.getBoundingClientRect();
        const dx = clientX < r.left ? r.left - clientX : clientX > r.right ? clientX - r.right : 0;
        const dy = clientY < r.top ? r.top - clientY : clientY > r.bottom ? clientY - r.bottom : 0;
        const dist = Math.hypot(dx, dy);
        if (!best || dist < best.dist) {
          const slotEl = li.querySelector(".pad-slot");
          best = {
            li,
            index: Number.isFinite(idx) ? idx : null,
            station: rowStation,
            key: rowKey,
            slotText: slotEl ? slotEl.textContent : "",
            rect: r,
            dist,
          };
        }
      });
    if (!best || best.dist > 24) return null;
    const after = clientY > best.rect.top + best.rect.height / 2;
    return {
      li: best.li,
      index: best.index,
      station: best.station,
      key: best.key,
      slotText: best.slotText,
      after,
    };
  }

  function movePadDragGhost(clientX, clientY) {
    if (!padDragGhostEl) return;
    padDragGhostEl.style.left = Math.round(clientX) + "px";
    padDragGhostEl.style.top = Math.round(clientY) + "px";
  }

  function startPadDrag(ev, handle, li, descriptor) {
    if (padDrag) return;
    const desc =
      typeof descriptor === "number" || descriptor == null
        ? {
            index: descriptor,
            station: li.dataset.station || clientStationId,
            key: li.dataset.padKey || "",
          }
        : descriptor;
    const rowName =
      ((li.querySelector(".pad-name") || {}).textContent || "").trim() || "Manette";
    try { handle.setPointerCapture(ev.pointerId); } catch (_) {}
    padDrag = {
      pointerId: ev.pointerId,
      index: desc.index != null ? desc.index : null,
      station: desc.station || "",
      key: desc.key || "",
      el: li,
      handle,
      target: null,
    };
    li.classList.add("pad-dragging");
    if (padDragGhostEl) {
      padDragGhostEl.textContent = rowName + " — déposer sur un joueur";
      padDragGhostEl.hidden = false;
      movePadDragGhost(ev.clientX, ev.clientY);
    }
    const clearIndicators = () => {
      padsListEl
        .querySelectorAll(".pad-drop-before, .pad-drop-after")
        .forEach((node) => node.classList.remove("pad-drop-before", "pad-drop-after"));
    };
    const onMove = (e) => {
      if (!padDrag || e.pointerId !== padDrag.pointerId) return;
      e.preventDefault();
      const target = padDropTargetAt(e.clientX, e.clientY);
      clearIndicators();
      if (target) target.li.classList.add(target.after ? "pad-drop-after" : "pad-drop-before");
      padDrag.target = target
        ? {
            index: target.index,
            station: target.station,
            key: target.key,
            after: target.after,
          }
        : null;
      movePadDragGhost(e.clientX, e.clientY);
      if (padDragGhostEl) {
        padDragGhostEl.textContent = target
          ? `${rowName} → ${target.slotText || "Joueur " + ((target.index != null ? target.index : 0) + 1)}`
          : rowName + " — déposer sur un joueur";
      }
    };
    const finish = (e) => {
      if (!padDrag || (e && e.pointerId !== padDrag.pointerId)) return;
      const drag = padDrag;
      padDrag = null;
      document.removeEventListener("pointermove", onMove);
      document.removeEventListener("pointerup", finish);
      document.removeEventListener("pointercancel", finish);
      try { handle.releasePointerCapture(drag.pointerId); } catch (_) {}
      clearIndicators();
      li.classList.remove("pad-dragging");
      padsListEl
        .querySelectorAll(".pad-dragging")
        .forEach((node) => node.classList.remove("pad-dragging"));
      if (padDragGhostEl) padDragGhostEl.hidden = true;
      if (e && e.type === "pointerup" && drag.target) {
        applyPadDrop(
          { index: drag.index, station: drag.station, key: drag.key },
          drag.target,
          drag.target.after
        );
      }
    };
    document.addEventListener("pointermove", onMove);
    document.addEventListener("pointerup", finish);
    document.addEventListener("pointercancel", finish);
  }

  function optimisticReorderRoster() {
    if (!serverRoster.length) return;
    const ownPhys = serverRoster.filter(
      (e) => e && e.station_id === clientStationId && e.key !== "touchpad"
    );
    if (!ownPhys.length) return;
    const ownKeys = ownPhys.map((e) => e.key);
    // Ordre voulu : clés des manettes locales dans l'ordre de padOrder, puis
    // d'éventuelles entrées du roster pas encore présentes localement.
    const orderedKeys = padOrder
      .map((idx) => localPadKeys.get(idx))
      .filter((k) => k && ownKeys.includes(k));
    for (const k of ownKeys) {
      if (!orderedKeys.includes(k)) orderedKeys.push(k);
    }
    const slots = ownPhys.map((e) => e.slot).sort((a, b) => a - b);
    serverRoster = serverRoster.map((e) => {
      if (e && e.station_id === clientStationId && e.key !== "touchpad") {
        const pos = orderedKeys.indexOf(e.key);
        if (pos >= 0 && slots[pos] != null) {
          return Object.assign({}, e, { slot: slots[pos] });
        }
      }
      return e;
    });
  }

  function refreshPadOrderKey() {
    padOrderKey = padOrder
      .map((i) => `${i}:${localPadKeys.get(i) || ""}`)
      .join(",");
  }

  function applyRosterOrder(entries, movedEntry) {
    if (!entries || entries.length < 2) return false;
    const before = rosterEntriesSorted();
    const slots = entries
      .map((e) => (e && typeof e.slot === "number" ? e.slot : null))
      .filter((s) => s != null)
      .sort((a, b) => a - b);
    const slotList = slots.length === entries.length ? slots : entries.map((_, i) => i + 1);
    const next = entries.map((e, i) => Object.assign({}, e, { slot: slotList[i] }));
    const same =
      before.length === next.length &&
      before.every(
        (e, i) =>
          e.station_id === next[i].station_id &&
          e.key === next[i].key &&
          e.slot === next[i].slot
      );
    if (same) return false;
    serverRoster = next;
    syncLocalOrderFromRoster();
    refreshPadOrderKey();
    sendPadReset();
    optimisticOwnRoster();
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(
        JSON.stringify({
          t: "pad_reorder",
          order: next.map((e) => ({ station_id: e.station_id, key: e.key })),
        })
      );
    }
    renderPads();
    updatePadIndicator();
    if (movedEntry) {
      const updated = next.find(
        (e) => e.station_id === movedEntry.station_id && e.key === movedEntry.key
      );
      const gp =
        movedEntry.localIndex != null
          ? padsSnapshot.find((p) => p.index === movedEntry.localIndex)
          : null;
      const label =
        movedEntry.key === "touchpad"
          ? "Manette tactile"
          : gp
            ? cleanPadName(gp)
            : movedEntry.name || "Manette";
      if (updated) {
        notifyToast(`${label} → Joueur ${updated.slot}`, {
          title: "Manettes réordonnées",
          kind: "info",
        });
      }
    }
    return true;
  }

  function reorderRosterEntry(stationId, key, delta) {
    const entries = rosterEntriesSorted();
    const pos = entries.findIndex(
      (e) => e.station_id === stationId && e.key === key
    );
    if (pos < 0) return false;
    const target = pos + delta;
    if (target < 0 || target >= entries.length) return false;
    const moved = entries[pos];
    [entries[pos], entries[target]] = [entries[target], entries[pos]];
    const localIndex = key !== "touchpad" ? localIndexForKey(key) : null;
    applyRosterOrder(entries, {
      station_id: moved.station_id,
      key: moved.key,
      localIndex,
      name: moved.name,
    });
    return true;
  }

  function applyPadDrop(source, target, after) {
    const src = source && typeof source === "object" ? source : { index: source };
    const tgt = target && typeof target === "object" ? target : { index: target };
    if (serverRoster.length) {
      const entries = rosterEntriesSorted();
      const findEntry = (desc) => {
        if (desc.station && desc.key) {
          return (
            entries.find(
              (e) => e.station_id === desc.station && e.key === desc.key
            ) || null
          );
        }
        if (desc.index != null) {
          const key = localPadKeys.get(desc.index);
          if (key) {
            return (
              entries.find(
                (e) => e.station_id === clientStationId && e.key === key
              ) || null
            );
          }
        }
        return null;
      };
      const srcEntry = findEntry(src);
      const tgtEntry = findEntry(tgt);
      if (!srcEntry || !tgtEntry || srcEntry === tgtEntry) return;
      const srcPos = entries.indexOf(srcEntry);
      const tgtPos = entries.indexOf(tgtEntry);
      if (srcPos < 0 || tgtPos < 0) return;
      const without = entries.filter((e) => e !== srcEntry);
      const restPos = without.indexOf(tgtEntry);
      if (restPos < 0) return;
      // Déposer sur une carte place la manette sur ce numéro de joueur
      // (les autres glissent d'un cran).
      const insertAt = srcPos < tgtPos ? restPos + 1 : restPos;
      without.splice(insertAt, 0, srcEntry);
      const localIndex =
        srcEntry.key !== "touchpad" ? localIndexForKey(srcEntry.key) : null;
      applyRosterOrder(without, {
        station_id: srcEntry.station_id,
        key: srcEntry.key,
        localIndex,
        name: srcEntry.name,
      });
      return;
    }
    const tokens = localOrderTokens();
    const findTok = (d) => {
      if (!d) return null;
      if (d.key === "touchpad") return tokens.find((t) => t.kind === "touchpad") || null;
      if (d.index != null) {
        return tokens.find((t) => t.kind === "pad" && t.index === d.index) || null;
      }
      if (d.key) return tokens.find((t) => t.kind === "pad" && t.key === d.key) || null;
      return null;
    };
    const srcTok = findTok(src);
    const tgtTok = findTok(tgt);
    if (!srcTok || !tgtTok || srcTok === tgtTok) return;
    const srcPos = tokens.indexOf(srcTok);
    const tgtPos = tokens.indexOf(tgtTok);
    const without = tokens.filter((t) => t !== srcTok);
    const restPos = without.indexOf(tgtTok);
    if (restPos < 0) return;
    const insertAt = srcPos < tgtPos ? restPos + 1 : restPos;
    without.splice(insertAt, 0, srcTok);
    setLocalOrderTokens(without);
    const gp = srcTok.kind === "pad" ? padsSnapshot.find((p) => p.index === srcTok.index) : null;
    const label = srcTok.kind === "touchpad" ? "Manette tactile" : gp ? cleanPadName(gp) : "Manette";
    notifyToast(`${label} → Joueur ${insertAt + 1}`, {
      title: "Manettes réordonnées",
      kind: "info",
    });
  }

  function reorderPads(index, delta, opts = {}) {
    if (serverRoster.length) {
      const key = localPadKeys.get(index);
      if (key) {
        const entry = rosterEntriesSorted().find(
          (e) => e.station_id === clientStationId && e.key === key
        );
        if (entry) {
          const ok = reorderRosterEntry(clientStationId, key, delta);
          if (ok && opts.focusHandle) {
            focusPadHandle({ index, station: clientStationId, key });
          }
          return;
        }
      }
    }
    const key = localPadKeys.get(index) || "";
    if (reorderLocalEntry({ index, key }, delta) && opts.focusHandle) {
      focusPadHandle({ index, station: clientStationId, key });
    }
  }

  function applyLocalPadRemoval(key, opts = {}) {
    if (!key) return false;
    if (key === "touchpad") {
      if (touchPadManual === "off" && !touchPadEffectiveVisible() && !touchPadRosterActive()) {
        return false;
      }
      setTouchPadVisible(false, true, true);
      touchPadRemoved = true;
      renderPads();
      return true;
    }
    if (opts.suppress !== false) removedPadKeys.add(key);
    const idx = localIndexForKey(key);
    let changed = false;
    if (idx !== null) {
      const gp = padsSnapshot.find((p) => p.index === idx);
      const infoName = gp ? cleanPadName(gp) : "";
      if (infoName) {
        removedPadInfo.set(key, { key, index: idx, name: infoName });
      } else if (!removedPadInfo.has(key)) {
        removedPadInfo.set(key, { key, index: idx, name: "Manette" });
      }
      const before = padOrder.length;
      padOrder = padOrder.filter((i) => i !== idx);
      if (padOrder.length !== before) changed = true;
      padsSnapshot = padsSnapshot.filter((p) => p.index !== idx);
      lastPadMsgs = new Map();
      lastPadStates = new Map();
      savePadOrder();
      padOrderKey = padOrder
        .map((i) => `${i}:${localPadKeys.get(i) || ""}`)
        .join(",");
    }
    optimisticOwnRoster();
    syncTouchPadAuto();
    updatePadIndicator();
    return changed || idx !== null;
  }

  function readdPadEntry(stationId, key) {
    if (!key) return;
    if (key === "touchpad") {
      touchPadRemoved = false;
      setTouchPadVisible(true, true, true);
      notifyToast("Manette tactile réattribuée", {
        title: "Manette réattribuée",
        kind: "info",
      });
      return;
    }
    removedPadKeys.delete(key);
    const info = removedPadInfo.get(key);
    removedPadInfo.delete(key);
    const idx = info && info.index != null ? info.index : localIndexForKey(key);
    if (idx != null && navigator.getGamepads) {
      const all = Array.from(navigator.getGamepads());
      const gp = all.find((p) => p && p.index === idx && p.connected);
      if (gp && !padsSnapshot.some((p) => p.index === idx)) {
        padsSnapshot = padsSnapshot.concat([gp]).sort((a, b) => a.index - b.index);
      }
    }
    if (idx != null && !padOrder.includes(idx)) {
      padOrder = padOrder.concat([idx]);
      lastPadMsgs = new Map();
      lastPadStates = new Map();
      padOrderKey = padOrder
        .map((i) => `${i}:${localPadKeys.get(i) || ""}`)
        .join(",");
      savePadOrder();
    }
    optimisticOwnRoster();
    syncTouchPadAuto();
    renderPads();
    updatePadIndicator();
    sendPadsRoster();
    const label = info && info.name ? info.name : "Manette";
    notifyToast(`${label} réattribuée`, {
      title: "Manette réattribuée",
      kind: "info",
    });
  }

  function removePadEntry(entry) {
    const stationId = entry && entry.station_id ? entry.station_id : "";
    const key = entry && entry.key ? entry.key : "";
    if (!stationId || !key) return;
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(JSON.stringify({ t: "pad_remove", station_id: stationId, key }));
    }
    if (stationId === clientStationId) {
      applyLocalPadRemoval(key, { suppress: true });
    }
    serverRoster = serverRoster.filter(
      (e) => !(e && e.station_id === stationId && e.key === key)
    );
    renderPads();
    updatePadIndicator();
    notifyToast(
      entry.slot ? `Joueur ${entry.slot} libéré` : "Manette retirée",
      { title: "Manette retirée", kind: "info" }
    );
  }

  if (padsListEl) {
    padsListEl.addEventListener("click", (ev) => {
      const readdBtn =
        ev.target && ev.target.closest ? ev.target.closest(".pad-readd-btn") : null;
      if (readdBtn) {
        ev.preventDefault();
        ev.stopPropagation();
        readdPadEntry(
          readdBtn.dataset.station || clientStationId,
          readdBtn.dataset.padKey || ""
        );
        return;
      }
      const removeBtn =
        ev.target && ev.target.closest ? ev.target.closest(".pad-remove-btn") : null;
      if (removeBtn) {
        ev.preventDefault();
        ev.stopPropagation();
        removePadEntry({
          station_id: removeBtn.dataset.station || "",
          key: removeBtn.dataset.padKey || "",
          slot: removeBtn.dataset.slot ? parseInt(removeBtn.dataset.slot, 10) : null,
        });
        return;
      }
      const btn = ev.target && ev.target.closest ? ev.target.closest(".pad-btn") : null;
      if (!btn) return;
      const delta = btn.classList.contains("pad-up") ? -1 : 1;
      const rowStation = btn.dataset.station || "";
      const rowKey = btn.dataset.padKey || "";
      const idxRaw = btn.dataset.index;
      const idx =
        idxRaw != null && idxRaw !== "" ? parseInt(idxRaw, 10) : null;
      if (serverRoster.length && rowStation && rowKey) {
        reorderRosterEntry(rowStation, rowKey, delta);
        return;
      }
      if (Number.isFinite(idx) || rowKey === "touchpad") {
        reorderLocalEntry({ index: Number.isFinite(idx) ? idx : null, key: rowKey }, delta);
      }
    });
  }

  // Les manettes virtuelles créées par Gshine réapparaissent dans la
  // Gamepad API du navigateur : les ignorer pour ne pas créer de faux joueurs.
  const OWN_PAD_MARKER = "gshine";
  function isOwnVirtualPad(gp) {
    return !!(gp && gp.id && gp.id.toLowerCase().includes(OWN_PAD_MARKER));
  }

  // gwine --xbox lance ds2xbox, qui expose un Xbox 360 virtuel en miroir de la
  // manette Sony locale : le masquer quand une manette Sony est branchée.
  function isDs2xboxMirror(gp, allPads) {
    if (!gp || gp.id !== "045e-028e-Xbox 360 Controller") return false;
    return allPads.some(
      (p) => p && p.connected && !isOwnVirtualPad(p) && /^054c-/i.test(p.id || "")
    );
  }

  function syncPadOrder(allPads) {
    const connectedAll = allPads.filter(
      (p) => p && p.connected && !isOwnVirtualPad(p) && !isDs2xboxMirror(p, allPads)
    );
    const allKeyMap = padKeyMapFor(connectedAll);
    const presentKeys = new Set(allKeyMap.values());
    for (const removedKey of Array.from(removedPadKeys)) {
      if (!presentKeys.has(removedKey)) {
        removedPadKeys.delete(removedKey);
        removedPadInfo.delete(removedKey);
      }
    }
    for (const gp of connectedAll) {
      const key = allKeyMap.get(gp.index);
      if (removedPadKeys.has(key) && !removedPadInfo.has(key)) {
        removedPadInfo.set(key, { key, index: gp.index, name: cleanPadName(gp) });
      }
    }
    // TK-52 : notification toast temporaire aux connexions/déconnexions.
    const currentPadKeys = new Set(allKeyMap.values());
    const currentPadNames = new Map(
      connectedAll.map((p) => [allKeyMap.get(p.index), cleanPadName(p)])
    );
    if (padToastKeys === null) {
      padToastKeys = currentPadKeys;
      padToastNames = currentPadNames;
    } else {
      for (const k of currentPadKeys) {
        if (!padToastKeys.has(k)) {
          notifyToast(`Manette connectée : ${currentPadNames.get(k) || "Manette"}`, {
            title: "Manette connectée",
            kind: "success",
          });
        }
      }
      for (const k of padToastKeys) {
        if (!currentPadKeys.has(k)) {
          notifyToast(`Manette déconnectée : ${padToastNames.get(k) || "Manette"}`, {
            title: "Manette déconnectée",
            kind: "warning",
          });
        }
      }
      padToastKeys = currentPadKeys;
      padToastNames = currentPadNames;
    }
    const connected = connectedAll.filter(
      (p) => !removedPadKeys.has(allKeyMap.get(p.index))
    );
    const ids = connected.map((p) => p.index).sort((a, b) => a - b);
    const keyMap = allKeyMap;
    let next = padOrder.filter((i) => ids.includes(i));
    for (const id of ids) {
      if (!next.includes(id)) next.push(id);
    }
    if (savedPadOrder.length) {
      const remaining = next.slice();
      const ordered = [];
      for (const savedKey of savedPadOrder) {
        const pos = remaining.findIndex((i) => keyMap.get(i) === savedKey);
        if (pos >= 0) ordered.push(remaining.splice(pos, 1)[0]);
      }
      ordered.push(...remaining);
      next = ordered;
    }
    const key = next.map((i) => `${i}:${keyMap.get(i) || ""}`).join(",");
    const changed = key !== padOrderKey;
    padOrder = next;
    padOrderKey = key;
    padsSnapshot = connected;
    localPadKeys = keyMap;
    // Masquer/libérer la tactile auto AVANT d'envoyer le roster : une
    // manette physique qui arrive doit prendre le slot 1, pas le slot 2.
    syncTouchPadAuto();
    if (changed) {
      savePadOrder(connected, keyMap);
      sendPadReset();
      optimisticOwnRoster();
      sendPadsRoster();
      renderPads();
    }
    updatePadIndicator();
    return connected;
  }

  function makePadState() {
    return { a: [0, 0, 0, 0], b: new Array(17).fill(0), tr: [0, 0] };
  }

  // Met à jour l'état compact sans rien allouer s'il n'a pas changé.
  function updatePadState(gp, st) {
    let changed = false;
    for (let i = 0; i < 4; i++) {
      const v = Math.round((gp.axes[i] || 0) * 1000) / 1000;
      if (st.a[i] !== v) {
        st.a[i] = v;
        changed = true;
      }
    }
    for (let i = 0; i < 17; i++) {
      const btn = gp.buttons[i];
      let v = 0;
      if (btn) {
        v = i === 6 || i === 7 ? Math.round((btn.value || 0) * 1000) / 1000 : btn.pressed ? 1 : 0;
      }
      if (st.b[i] !== v) {
        st.b[i] = v;
        changed = true;
      }
    }
    const tr0 = st.b[6];
    const tr1 = st.b[7];
    if (st.tr[0] !== tr0 || st.tr[1] !== tr1) {
      st.tr[0] = tr0;
      st.tr[1] = tr1;
      changed = true;
    }
    return changed;
  }

  let padPollTimer = null;
  let padPollFast = false;
  let padPollFastTimer = null;
  let padPollFastGen = 0;
  let padPollChannel = null;
  function scheduleFastPadTick(gen) {
    if (!padPollFast || gen !== padPollFastGen) return;
    // setTimeout créé depuis un message MessageChannel (et non depuis un
    // callback de timer) n'est pas concerné par le clamp Chromium à 4 ms des
    // timers imbriqués : le polling réel tourne à ~1 ms sans busy loop.
    padPollFastTimer = setTimeout(() => {
      padPollFastTimer = null;
      if (!padPollFast || gen !== padPollFastGen) return;
      padPollChannel.port2.postMessage(gen);
    }, 1);
  }
  function schedulePadPolling() {
    // 1 ms quand une manette est branchée (latence TK-10), 200 ms sinon pour
    // ne pas réveiller le thread principal 1000 fois/s sans manette.
    const gen = ++padPollFastGen;
    if (padPollTimer != null) {
      clearInterval(padPollTimer);
      padPollTimer = null;
    }
    if (padPollFastTimer != null) {
      clearTimeout(padPollFastTimer);
      padPollFastTimer = null;
    }
    padPollFast = padOrder.length > 0;
    if (!padPollFast) {
      padPollTimer = setInterval(pollGamepad, 200);
      return;
    }
    if (!padPollChannel && typeof MessageChannel !== "undefined") {
      padPollChannel = new MessageChannel();
      padPollChannel.port1.onmessage = (ev) => {
        if (!padPollFast || ev.data !== padPollFastGen) return;
        pollGamepad();
        scheduleFastPadTick(ev.data);
      };
    }
    if (padPollChannel) {
      padPollChannel.port2.postMessage(gen);
    } else {
      padPollTimer = setInterval(pollGamepad, 2);
    }
  }

  function pollGamepad() {
    if (!navigator.getGamepads) return;
    const now = performance.now();
    if (!padOrder.length && !padPollFast && now - padScanAt < 500) return;
    const all = Array.from(navigator.getGamepads());
    let needSync = now - padScanAt >= 500;
    if (!needSync) {
      for (const idx of padOrder) {
        const gp = all[idx];
        if (!gp || !gp.connected) {
          needSync = true;
          break;
        }
      }
    }
    if (needSync) {
      padScanAt = now;
      const connected = syncPadOrder(all);
      padConnected = connected.length > 0;
      const wantFast = padOrder.length > 0;
      if (wantFast !== padPollFast) {
        schedulePadPolling();
        if (!wantFast) return;
      }
    } else {
      const connected = [];
      for (const idx of padOrder) {
        const gp = all[idx];
        if (gp && gp.connected) connected.push(gp);
      }
      padsSnapshot = connected;
      padConnected = connected.length > 0;
    }
    if (!padOrder.length) return;
    if (!ws || ws.readyState !== WebSocket.OPEN) return;
    for (let pos = 0; pos < padOrder.length; pos++) {
      const gp = all[padOrder[pos]];
      if (!gp || !gp.connected) continue;
      const slot = pos + 1;
      let st = lastPadStates.get(slot);
      if (!st) {
        st = makePadState();
        lastPadStates.set(slot, st);
      }
      const changed = updatePadState(gp, st);
      if (changed && pointerLockActive) {
        const moved =
          gp.axes.some((a) => Math.abs(Number(a) || 0) > 0.12) ||
          gp.buttons.some((b) => b && (b.pressed || Number(b.value) > 0.1));
        if (moved) releasePointerLock("manette");
      }
      if (changed || !lastPadMsgs.has(slot)) {
        const msg = readGamepad(gp, slot);
        if (lastPadMsgs.get(slot) !== msg) {
          sendInputString(msg);
          lastPadMsgs.set(slot, msg);
        }
      }
    }
  }

  window.addEventListener("gamepadconnected", () => {
    padScanAt = 0;
    updatePadIndicator();
    schedulePadPolling();
  });
  window.addEventListener("gamepaddisconnected", () => {
    padScanAt = 0;
    updatePadIndicator();
    schedulePadPolling();
  });
  const pcStateReady = initPcState();
  initTouchPad();
  initMobileKeyboard();

  schedulePadPolling();

  fsBtn.disabled = false;

  // Hooks de test : injecter l'état d'une manette sans matériel, etc.
  window.__gshineSendPad = (pad) => {
    if (ws && ws.readyState === WebSocket.OPEN) {
      sendInputMsg({ t: "pad", ...pad });
    }
  };
  window.__gshinePadOrder = () => padOrder.slice();
  window.__gshinePads = () => padsSnapshot.map((p) => ({ index: p.index, id: p.id }));
  window.__gshineReorderPad = (index, delta) => reorderPads(index, delta);
  window.__gshineCleanPadName = (x) => cleanPadName(x);
  window.__gshinePcName = () => pcDisplayName();
  window.__gshineSetPcName = (name) => {
    setPcName(name, { persist: true, manual: true });
    return pcDisplayName();
  };
  window.__gshinePadDragState = () =>
    padDrag
      ? {
          index: padDrag.index,
          station: padDrag.station || null,
          key: padDrag.key || null,
          target: padDrag.target
            ? { index: padDrag.target.index, after: padDrag.target.after }
            : null,
        }
      : null;
  window.__gshinePadUiState = () => ({
    pcName: pcDisplayName(),
    defaultPcName,
    pcNameManual,
    clientStationId,
    serverStation: serverStation ? Object.assign({}, serverStation) : null,
    order: padOrder.slice(),
    keys: Array.from(localPadKeys.entries()).map(([index, key]) => ({ index, key })),
    removedKeys: Array.from(removedPadKeys),
    removedPads: Array.from(removedPadInfo.values()).map((e) => Object.assign({}, e)),
    touchPadRemoved,
    roster: serverRoster.map((e) => Object.assign({}, e)),
    drag: window.__gshinePadDragState(),
    rows: padsListEl
      ? Array.from(padsListEl.querySelectorAll(".pad-row")).map((li) => ({
          local: li.dataset.local === "1",
          index: li.dataset.index || null,
          padKey: li.dataset.padKey || "",
          station: li.dataset.station || "",
          slot: (li.querySelector(".pad-slot") || {}).textContent || "",
          name: (li.querySelector(".pad-name") || {}).textContent || "",
          pc: (li.querySelector(".pad-pc") || {}).textContent || "",
          dropBefore: li.classList.contains("pad-drop-before"),
          dropAfter: li.classList.contains("pad-drop-after"),
          dragging: li.classList.contains("pad-dragging"),
        }))
      : [],
    removeButtons: padsListEl
      ? Array.from(padsListEl.querySelectorAll(".pad-remove-btn")).map((btn) => ({
          station: btn.dataset.station || "",
          key: btn.dataset.padKey || "",
          slot: btn.dataset.slot || null,
          label: btn.getAttribute("aria-label") || "",
        }))
      : [],
    readdButtons: padsListEl
      ? Array.from(padsListEl.querySelectorAll(".pad-readd-btn")).map((btn) => ({
          station: btn.dataset.station || "",
          key: btn.dataset.padKey || "",
          label: btn.getAttribute("aria-label") || "",
        }))
      : [],
  });
  window.__gshineTouchPadState = () => ({
    visible: touchPadEffectiveVisible(),
    elementHidden: touchPadEl ? !!touchPadEl.hidden : null,
    manual: touchPadManual,
    rosterActive: touchPadRosterActive(),
    removed: touchPadRemoved,
    slot: touchPadSlot(),
    physical: padsSnapshot.length,
    pointerCount: touchPadPointers.size,
    axes: touchPadAxes.slice(),
    buttons: touchPadButtons.slice(),
    triggers: touchPadTriggers.slice(),
    indicatorText: padStatusEl ? padStatusEl.textContent : "",
    touchBtnExpanded: touchPadBtnEl ? touchPadBtnEl.getAttribute("aria-expanded") : null,
    floatBtnExpanded: touchPadFloatBtnEl
      ? touchPadFloatBtnEl.getAttribute("aria-expanded")
      : null,
  });
  window.__gshineTestAudioChunk = (frames = 480, rate = 48000, channels = 2) => {
    const chunk = {
      numberOfChannels: channels,
      numberOfFrames: frames,
      sampleRate: rate,
      copyTo() {},
      close() {},
    };
    onWsAudioData(chunk);
    return {
      frames: wsAudioFrames,
      resyncs: wsAudioResyncs,
      dropped: wsAudioDropped,
      aheadS: wsAudioAheadS,
      aheadSmoothS: wsAudioAheadSmoothS,
      rate: wsAudioRate,
      maxAheadS: wsAudioMaxAheadS,
      ctxState: wsAudioCtx ? wsAudioCtx.state : null,
    };
  };
  window.__gshineMobileUiState = () => ({
    mobileLayout: isMobileLayout(),
    portrait: isPortraitViewport(),
    orientationTarget: mobileOrientationTarget,
    orientationLocked: mobileOrientationLocked,
    orientationError: mobileOrientationError,
    touchPadVisible: touchPadEffectiveVisible(),
    touchPadElementHidden: touchPadEl ? !!touchPadEl.hidden : null,
    touchPadFloatExpanded: touchPadFloatBtnEl
      ? touchPadFloatBtnEl.getAttribute("aria-expanded")
      : null,
    rotateLabel: rotateBtnEl ? rotateBtnEl.getAttribute("aria-label") : null,
    toolsDisplay: mobileHeaderToolsEl
      ? getComputedStyle(mobileHeaderToolsEl).display
      : null,
    fullscreenMode: document.body.classList.contains("fs-mode"),
    hideUi: document.body.classList.contains("fs-hide-ui"),
    mobileGameLabel: mobileGameBtnLabelEl ? mobileGameBtnLabelEl.textContent : null,
    mobileGameExpanded: mobileGameBtnEl
      ? mobileGameBtnEl.getAttribute("aria-expanded")
      : null,
    keyboardOpen: mobileKeyboardOpen,
    keyboardBtnExpanded: keyboardBtnEl
      ? keyboardBtnEl.getAttribute("aria-expanded")
      : null,
    headerHidden: mobileHeaderHidden,
    headerVisible: !mobileHeaderHidden,
    headerRevealVisible: !!mobileHeaderRevealBtnEl &&
      getComputedStyle(mobileHeaderRevealBtnEl).display !== "none",
    chatBtnVisible: mobileChatBtnEl
      ? getComputedStyle(mobileChatBtnEl).display !== "none"
      : false,
  });
  window.__gshineToggleOrientation = () => toggleMobileOrientation();
  window.__gshineTouchPadSet = (show) => setTouchPadVisible(!!show, true, true);
  window.__gshineChatState = () => ({
    open: !!(chatPanelEl && !chatPanelEl.hidden),
    unread: unreadChat,
    badgeVisible: !!(chatBadgeEl && !chatBadgeEl.hidden),
    badge: chatBadgeEl ? chatBadgeEl.textContent : "",
    you: pcDisplayName(),
    id: myChatId,
    messages: chatMessagesEl
      ? Array.from(chatMessagesEl.children).map((li) => li.textContent || "")
      : [],
  });
  window.__gshineChatOpen = (open) => setChatOpen(!!open);
  window.__gshinePanelsState = () => ({
    gamesOpen: !!(gamesPanelEl && !gamesPanelEl.hidden),
    chatOpen: !!(chatPanelEl && !chatPanelEl.hidden),
    gamesBtnExpanded: toggleGamesBtnEl ? toggleGamesBtnEl.getAttribute("aria-expanded") : null,
    chatBtnExpanded: chatBtnEl ? chatBtnEl.getAttribute("aria-expanded") : null,
    headerSheetOpen: mobileSheetOpen,
    headerSheetBtnExpanded: mobileMenuBtnEl ? mobileMenuBtnEl.getAttribute("aria-expanded") : null,
    mobileLayout: isMobileLayout(),
    fullscreenMode: document.body.classList.contains("fs-mode"),
  });
  window.__gshineFullscreenState = () => {
    const cs = (sel) => {
      const el = document.querySelector(sel);
      if (!el) return null;
      const style = getComputedStyle(el);
      const r = el.getBoundingClientRect();
      return {
        display: style.display,
        hidden: !!el.hidden,
        visible: style.display !== "none" && style.visibility !== "hidden" && !el.hidden,
        width: Math.round(r.width),
        height: Math.round(r.height),
      };
    };
    return {
      active: document.body.classList.contains("fs-mode"),
      menuRevealed: document.body.classList.contains("fs-reveal-menu"),
      menuClosing: document.body.classList.contains("fs-reveal-closing"),
      fullscreenElement: document.fullscreenElement ? document.fullscreenElement.tagName : null,
      header: cs("header"),
      gamesPanel: cs("#gamesPanel"),
      chatPanel: cs("#chatPanel"),
      touchPad: cs("#touchPad"),
      toasts: cs("#toasts"),
      main: cs("main"),
      videoWrap: cs(".videoWrap"),
      canvas: cs("#wsCanvas"),
      video: cs("#video"),
    };
  };
  window.__gshineTestRumble = (payload) => {
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(JSON.stringify({ t: "test_rumble", ...payload }));
    }
  };
  window.__gshineSetRumble = (enabled) => {
    if (!rumbleToggleEl) return;
    rumbleToggleEl.checked = !!enabled;
    rumbleToggleEl.dispatchEvent(new Event("change"));
  };
  window.__gshineRumbleState = () => ({
    enabled: rumbleEnabled,
    active: activeRumbleActuators.size,
    touchSupported: touchVibrationSupported(),
    touchActive: touchVibrationActive,
    touchVibrations: rumbleDiag.touchVibrations,
    lastTouchPattern: touchVibrationLastPattern,
    diag: Object.assign({}, rumbleDiag, {
      lastParams: rumbleDiag.lastParams ? Object.assign({}, rumbleDiag.lastParams) : null,
    }),
    pads: padsSnapshot.map((p) => {
      const act = p && p.vibrationActuator;
      let effects = null;
      try {
        effects = act && act.effects ? Array.from(act.effects) : null;
      } catch (_) {}
      let legacyPulse = false;
      if (p && !act) {
        try {
          const list = p.hapticActuators ? Array.from(p.hapticActuators) : [];
          legacyPulse = list.some((a) => a && typeof a.pulse === "function");
        } catch (_) {}
      }
      return {
        index: p.index,
        id: p.id,
        actuator: !!(act || legacyPulse),
        type: act && act.type ? act.type : null,
        effects,
        playEffect: !!(act && typeof act.playEffect === "function"),
        legacyPulse,
      };
    }),
  });
  window.__gshineInputState = () => ({
    enabled: inputEnabled,
    capturing: inputCapturing(),
    activeElement: document.activeElement ? document.activeElement.id || document.activeElement.tagName : null,
    keys: Array.from(heldKeys),
    buttons: Array.from(heldButtons),
    lastKey: lastKeySent,
    lastMouse: lastMouseSent,
    pointerLock: pointerLockActive,
    pointerLockElement: document.pointerLockElement ? (document.pointerLockElement.id || document.pointerLockElement.tagName) : null,
    pointerLockError,
    pointerLockSpikesDropped,
    cursorHidden: gameCursorHidden,
    button: mouseGrabBtnEl
      ? { disabled: mouseGrabBtnEl.disabled, pressed: mouseGrabBtnEl.getAttribute("aria-pressed"), visible: getComputedStyle(mouseGrabBtnEl).display !== "none" }
      : null,
  });
  window.__gshineCursorState = () => ({
    hidden: gameCursorHidden,
    hideDelayMs: GAME_CURSOR_HIDE_IDLE_MS,
    overGameArea: gameCursorOverArea,
    classActive: !!(videoWrapEl && videoWrapEl.classList.contains("cursor-hidden")),
    cursor: videoWrapEl ? getComputedStyle(videoWrapEl).cursor : null,
    videoCursor: getComputedStyle(video).cursor,
  });
  window.__gshineSetVideoUi = (state, title, detail) => {
    setVideoUi(state || "idle", title || "", detail || "");
    return videoState;
  };
  window.__gshineWakeLockState = () => ({
    supported: !!(typeof navigator !== "undefined" && navigator.wakeLock),
    wanted: wakeLockWanted(),
    active: !!wakeLockSentinel,
    requesting: wakeLockRequesting,
    acquiredCount: wakeLockAcquiredCount,
    error: wakeLockError,
  });
  window.__gshineSendKey = (code, down) => {
    if (inputWsOpen()) {
      sendInputMsg({ t: "key", code, down: !!down });
    }
  };
  window.__gshineSendMouse = (payload) => {
    if (inputWsOpen()) {
      sendInputMsg({ t: "mouse", ...payload });
    }
  };
  window.__gshineTogglePointerLock = () => {
    requestPointerLockMode();
    return pointerLockActive;
  };
  window.__gshineReleasePointerLock = () => { releasePointerLock("hook"); return pointerLockActive; };
  window.__gshineSetInput = (enabled) => {
    inputEnabled = !!enabled;
    if (!inputEnabled) releaseAllInputs();
    return inputEnabled;
  };
  window.__gshineInputReset = () => releaseAllInputs();
  window.__gshineAudioState = () => ({
    enabled: audioEnabled,
    videoMuted: !!video.muted,
    audioMutedByPolicy,
    wsAudioCtxState: wsAudioCtx ? wsAudioCtx.state : null,
    audioBlockedByAutoplay,
    audioBlockedHintVisible: !!audioBlockedHintEl && !audioBlockedHintEl.hidden,
    audioBlockedHintText: audioBlockedHintEl ? audioBlockedHintEl.textContent.trim() : "",
    wsAudioDropped,
    button: audioBtnEl
      ? {
          text: audioBtnEl.textContent,
          pressed: audioBtnEl.getAttribute("aria-pressed"),
          label: audioBtnEl.getAttribute("aria-label"),
          visible: getComputedStyle(audioBtnEl).display !== "none",
        }
      : null,
  });
  window.__lgpWebstreamAudioState = window.__gshineAudioState;
  window.__gshineState = () => ({
    ws: ws ? ws.readyState : -1,
    pc: "none",
    transport: "ws",
    videoWidth: wsCanvas ? wsCanvas.width : video.videoWidth,
    videoHeight: wsCanvas ? wsCanvas.height : video.videoHeight,
    readyState: wsDecodedFrames > 0 ? 4 : 0,
    currentTime: video.currentTime,
    frames: wsDecodedFrames,
  });
  window.__gshineStreamStatsState = () => ({
    enabled: streamStatsEnabled,
    checked: streamStatsToggleEl ? !!streamStatsToggleEl.checked : null,
    visible: streamStatsOverlayEl ? !streamStatsOverlayEl.hidden : null,
    text: streamStatsOverlayEl ? streamStatsOverlayEl.textContent.replace(/\s+/g, " ").trim() : "",
    quality: ssQualityEl ? ssQualityEl.textContent : "",
    resolution: ssResolutionEl ? ssResolutionEl.textContent : "",
    fps: ssFpsEl ? ssFpsEl.textContent : "",
    bitrate: ssBitrateEl ? ssBitrateEl.textContent : "",
    latency: ssLatencyEl ? ssLatencyEl.textContent : "",
    transport: ssTransportEl ? ssTransportEl.textContent : "",
    decode: ssDecodeEl ? ssDecodeEl.textContent : "",
    present: ssPresentEl ? ssPresentEl.textContent : "",
    latencyMs: wsLastLatencyMs,
    latencyMedianMs: streamStatsLatencyMedian(),
    transportMedianMs: streamStatsSampleMedian(wsTransportSamples),
    decodeMedianMs: streamStatsSampleMedian(wsDecodeSamples),
    presentWaitMedianMs: streamStatsSampleMedian(wsPresentWaitSamples),
    latencyMaxMs: wsLatencySamples.length ? Math.max.apply(null, wsLatencySamples) : null,
    clockOffsetMs: wsClockOffsetMs,
    rtt: ssRttEl ? ssRttEl.textContent : "",
    rttMs: wsRttMs,
    audio: ssAudioEl ? ssAudioEl.textContent : "",
    audioLatencyMs: streamStatsAudioLatencyMs(),
    input: ssInputEl ? ssInputEl.textContent : "",
    inputLatencyMs: streamStatsSampleMedian(wsInputLatencySamples),
    historyPoints: streamStatsHistory.length,
    graphStutterPoints: streamStatsHistory.filter((p) => p.stutters || p.maxGap).length,
    stutterBaselineMs: wsStutterBaselineMs(),
    stutterEventThresholdMs: wsStutterThresholds().eventMs,
    stutterLogThresholdMs: wsStutterThresholds().logMs,
    queue: ssQueueEl ? ssQueueEl.textContent : "",
    skipped: ssSkippedEl ? ssSkippedEl.textContent : "",
  });
  window.__gshineSetStreamStats = (enabled) => {
    if (typeof enabled === "boolean") setStreamStatsEnabled(enabled);
    return streamStatsEnabled;
  };
  window.__gshineRequestKeyframe = () => requestWsKeyframe();
  window.__gshineWsQueueGuard = (enabled) => {
    if (typeof enabled === "boolean") wsQueueGuardEnabled = enabled;
    return wsQueueGuardEnabled;
  };
  window.__gshineTransport = () => ({
    mode: "ws",
    serverDefault: "ws",
    requested: new URLSearchParams(location.search).get("transport"),
    webCodecs: webCodecsAvailable(),
    videoCodec: wsVideoCodec,
    width: wsVideoWidth,
    height: wsVideoHeight,
    frames: wsDecodedFrames,
    audioFrames: wsAudioFrames,
    videoBytes: wsVideoBytes,
    audioBytes: wsAudioBytes,
    inits: wsInits,
    keyRequests: wsKeyRequests,
    errors: wsErrors.slice(0, 10),
    fallback: false,
    jitterMs: wsJitterMs,
    rttMs: wsRttMs,
    latencyMs: wsLastLatencyMs,
    latencyMedianMs: streamStatsLatencyMedian(),
    presentWaitMedianMs: (() => {
      const w = wsPresentWaitSamples.slice();
      if (!w.length) return null;
      w.sort((a, b) => a - b);
      return w[Math.floor(w.length / 2)];
    })(),
    decoderQueue: wsVideoDecoder ? wsVideoDecoder.decodeQueueSize : null,
    queueMax: wsQueueMax,
    queuePeak: wsQueuePeak,
    resyncs: wsResyncs,
    skippedFrames: wsSkippedFrames,
    awaitKeyframe: wsAwaitKeyframe,
    audioCtxState: wsAudioCtx ? wsAudioCtx.state : null,
    audioResyncs: wsAudioResyncs,
    audioDropped: wsAudioDropped,
    audioAheadS: wsAudioAheadS,
    audioAheadSmoothS: wsAudioAheadSmoothS,
    audioRate: wsAudioRate,
    audioMaxAheadS: wsAudioMaxAheadS,
    audioBaseLatency:
      wsAudioCtx && typeof wsAudioCtx.baseLatency === "number" ? wsAudioCtx.baseLatency : null,
    audioOutputLatency:
      wsAudioCtx && typeof wsAudioCtx.outputLatency === "number"
        ? wsAudioCtx.outputLatency
        : null,
    audioDecoderQueue: wsAudioDecoder ? wsAudioDecoder.decodeQueueSize : null,
    videoRxBytes: wsVideoRxBytes,
    serverDropped: wsServerDropped,
    pingAgeMs: wsPingOldestAgeMs(),
    audioSocket: wsAudioSocket ? wsAudioSocket.readyState : null,
    badge: transportBadgeEl
      ? { hidden: !!transportBadgeEl.hidden, text: transportBadgeEl.textContent }
      : null,
  });
  function sampleWsCanvasNonBlack() {
    if (!wsCanvas) return null;
    try {
      const ctx = wsCanvas.getContext("2d", { alpha: false });
      const d = ctx.getImageData(0, 0, wsCanvas.width, wsCanvas.height).data;
      let nonBlack = 0;
      for (let i = 0; i < d.length; i += 4 * 97) {
        if (d[i] + d[i + 1] + d[i + 2] > 30) nonBlack++;
      }
      return nonBlack;
    } catch (_) {
      return null;
    }
  }
  window.__gshineVideoUi = () => {
    const overlayStyle = videoOverlayEl ? getComputedStyle(videoOverlayEl) : null;
    return {
      state: videoState,
      replaceSurfaceCleared,
      wsSuppressed: wsSuppressRender,
      canvasNonBlack: sampleWsCanvasNonBlack(),
      title: videoOverlayTitleEl ? videoOverlayTitleEl.textContent : "",
      detail: videoOverlayDetailEl ? videoOverlayDetailEl.textContent : "",
      overlayHidden: videoOverlayEl ? !!videoOverlayEl.hidden : null,
      overlayDisplay: overlayStyle ? overlayStyle.display : null,
      overlayBackground: overlayStyle ? overlayStyle.backgroundColor : null,
      spinnerVisible: !!(videoSpinnerEl && !videoSpinnerEl.hidden),
      hasSrcObject: false,
      srcObjectTracks: 0,
      readyState: video.readyState,
      videoWidth: video.videoWidth,
      videoHeight: video.videoHeight,
      paused: video.paused,
      muted: video.muted,
      audioMutedByPolicy,
      userGestureSeen,
      frames: currentVideoFrames(),
    };
  };
  window.__gshinePcInfo = () => null;
  window.__gshineStats = async () => ({
    video: {
      framesDecoded: wsDecodedFrames,
      bytesReceived: wsVideoBytes,
      codec: wsVideoCodec,
      width: wsVideoWidth,
      height: wsVideoHeight,
    },
    audio: {
      framesDecoded: wsAudioFrames,
      bytesReceived: wsAudioBytes,
    },
  });
  window.__gshineGames = () => ({ total: allGames.length, games: allGames, apps: allApps });
  window.__gshineSelectGame = (path) => selectGame(path);
  window.__gshineSelectedGame = () => selectedPath;
  window.__gshineLaunchUi = () => ({
    selected: selectedPath,
    launchDisabled: launchBtnEl ? launchBtnEl.disabled : null,
    launchLabel: launchBtnEl ? launchBtnEl.textContent : "",
    launchAction: launchButtonAction(),
    launchDatasetAction: launchBtnEl ? launchBtnEl.dataset.action || "" : "",
    selectedText: selectedGameEl ? selectedGameEl.textContent : "",
    currentText: currentGameEl ? currentGameEl.textContent : "",
    currentGame: currentGame ? currentGame.name : null,
    launchInProgress,
    gameStartedAtMs,
    elapsedSeconds: gameStartedAtMs
      ? Math.max(0, Math.floor((Date.now() - gameStartedAtMs) / 1000))
      : null,
  });
  window.__gshineLaunch = (path) => launchGame(path);
  window.__gshineStop = () => stopBtn.click();
  window.__gshineCurrentGame = () => currentGame;
  window.__gshineSettings = () => currentSettings();
  window.__gshineStreamSettings = () => ({
    size: streamSizeChoice,
    selectValue: streamSizeSelect ? streamSizeSelect.value : null,
    fps: streamFpsChoice,
    fpsSelectValue: streamFpsSelect ? streamFpsSelect.value : null,
  });
  window.__gshineClientProfile = () => ({
    mobile: isMobileDevice(),
    mobilePresetApplied,
    mobilePreset: Object.assign({}, MOBILE_DEFAULT_SETTINGS),
    streamSize: streamSizeChoice,
    streamFps: streamFpsChoice,
  });
  window.__gshinePendingSettings = () => ({
    pending: pendingRestart,
    text: pendingSettingsEl ? pendingSettingsEl.textContent : "",
    textHidden: pendingSettingsEl ? !!pendingSettingsEl.hidden : null,
    buttonHidden: applyRestartBtn ? !!applyRestartBtn.hidden : null,
    buttonDisabled: applyRestartBtn ? !!applyRestartBtn.disabled : null,
    settings: currentSettings(),
    active: activeGameSettings ? Object.assign({}, activeGameSettings) : null,
  });
  window.__gshineAdaptiveState = () => ({
    activeQualityMode,
    paused: adaptivePaused,
    controller: adaptiveController ? adaptiveController.state() : null,
    serverQuality: lastServerQuality ? Object.assign({}, lastServerQuality) : null,
    uiText: qualityEffectiveEl
      ? qualityEffectiveEl.getAttribute("aria-label") || qualityEffectiveEl.textContent || ""
      : "",
    uiHidden: qualityEffectiveEl ? !!qualityEffectiveEl.hidden : null,
    uiLevel: qualityEffectiveEl ? qualityEffectiveEl.dataset.level || null : null,
    uiHealth: qualityEffectiveEl ? qualityEffectiveEl.dataset.health || null : null,
    uiReasons: qualityEffectiveEl ? qualityEffectiveEl.dataset.reasons || "" : "",
    uiBarsOn: qualityEffectiveEl
      ? qualityEffectiveEl.querySelectorAll(".qBar.on").length
      : 0,
    selectQuality: qualitySelect ? qualitySelect.dataset.quality || null : null,
    selectEffective: qualitySelect ? qualitySelect.dataset.effective || null : null,
    selectHealth: qualitySelect ? qualitySelect.dataset.health || null : null,
  });
  window.__gshineAdaptiveFeed = (sample, nowMs) => {
    if (!adaptiveController) return null;
    const t = typeof nowMs === "number" ? nowMs : performance.now();
    const res = adaptiveController.sample(sample || {}, t);
    updateQualityEffectiveUi();
    return Object.assign({}, res, { state: adaptiveController.state() });
  };
  window.__gshineAdaptivePause = (paused) => {
    adaptivePaused = !!paused;
    return adaptivePaused;
  };
  window.__gshineAdaptiveReset = () => {
    resetAdaptiveController();
    return adaptiveController ? adaptiveController.state() : null;
  };
  window.__gshineNotify = (text, opts) => notifyToast(text, opts || {});
  window.__gshineToastsState = () => ({
    count: toastItems.size,
    max: TOAST_MAX,
    durationMs: TOAST_DURATION_MS,
    containerLive: toastsEl ? toastsEl.getAttribute("aria-live") : null,
    containerRole: toastsEl ? toastsEl.getAttribute("role") : null,
    items: Array.from(toastItems.values()).map((t) => ({
      id: t.id,
      kind: t.kind,
      title: t.title,
      text: t.text,
      leaving: t.leaving,
    })),
  });
  window.__gshineClearToasts = (immediate = true) => {
    clearToasts(!!immediate);
    return window.__gshineToastsState();
  };

  // Alias de compatibilité pour les anciens scripts de test.
  window.__lgpWebstreamSendPad = window.__gshineSendPad;
  window.__lgpWebstreamPadOrder = window.__gshinePadOrder;
  window.__lgpWebstreamPads = window.__gshinePads;
  window.__lgpWebstreamReorderPad = window.__gshineReorderPad;
  window.__lgpWebstreamCleanPadName = window.__gshineCleanPadName;
  window.__lgpWebstreamPcName = window.__gshinePcName;
  window.__lgpWebstreamSetPcName = window.__gshineSetPcName;
  window.__lgpWebstreamPadDragState = window.__gshinePadDragState;
  window.__lgpWebstreamPadUiState = window.__gshinePadUiState;
  window.__lgpWebstreamTouchPadState = window.__gshineTouchPadState;
  window.__lgpWebstreamTouchPadSet = window.__gshineTouchPadSet;
  window.__lgpWebstreamChatState = window.__gshineChatState;
  window.__lgpWebstreamChatOpen = window.__gshineChatOpen;
  window.__lgpWebstreamPanelsState = window.__gshinePanelsState;
  window.__lgpWebstreamFullscreenState = window.__gshineFullscreenState;
  window.__lgpWebstreamMobileUiState = window.__gshineMobileUiState;
  window.__lgpWebstreamTestAudioChunk = window.__gshineTestAudioChunk;
  window.__lgpWebstreamToggleOrientation = window.__gshineToggleOrientation;
  window.__lgpWebstreamTestRumble = window.__gshineTestRumble;
  window.__lgpWebstreamSetRumble = window.__gshineSetRumble;
  window.__lgpWebstreamRumbleState = window.__gshineRumbleState;
  window.__lgpWebstreamInputState = window.__gshineInputState;
  window.__lgpWebstreamSendKey = window.__gshineSendKey;
  window.__lgpWebstreamSendMouse = window.__gshineSendMouse;
  window.__lgpWebstreamSetInput = window.__gshineSetInput;
  window.__lgpWebstreamInputReset = window.__gshineInputReset;
  window.__lgpWebstreamState = window.__gshineState;
  window.__lgpWebstreamTransport = window.__gshineTransport;
  window.__lgpWebstreamVideoUi = window.__gshineVideoUi;
  window.__lgpWebstreamPcInfo = window.__gshinePcInfo;
  window.__lgpWebstreamStats = window.__gshineStats;
  window.__lgpWebstreamGames = window.__gshineGames;
  window.__lgpWebstreamSelectGame = window.__gshineSelectGame;
  window.__lgpWebstreamSelectedGame = window.__gshineSelectedGame;
  window.__lgpWebstreamLaunchUi = window.__gshineLaunchUi;
  window.__lgpWebstreamLaunch = window.__gshineLaunch;
  window.__lgpWebstreamStop = window.__gshineStop;
  window.__lgpWebstreamCurrentGame = window.__gshineCurrentGame;
  window.__lgpWebstreamSettings = window.__gshineSettings;
  window.__lgpWebstreamClientProfile = window.__gshineClientProfile;
  window.__lgpWebstreamAdaptiveState = window.__gshineAdaptiveState;
  window.__lgpWebstreamAdaptiveFeed = window.__gshineAdaptiveFeed;
  window.__lgpWebstreamAdaptivePause = window.__gshineAdaptivePause;
  window.__lgpWebstreamAdaptiveReset = window.__gshineAdaptiveReset;
  window.__lgpWebstreamNotify = window.__gshineNotify;
  window.__lgpWebstreamToastsState = window.__gshineToastsState;
  window.__lgpWebstreamClearToasts = window.__gshineClearToasts;

  cleanupPeer();
  setVideoUi("idle", "Aucun flux", "Sélectionnez un jeu puis cliquez sur Lancer.");
  // La liste des jeux et l'état du flux ne dépendent pas du profil client :
  // un /api/client-profile lent (tunnel, nouvelle origine) ne doit jamais
  // laisser la liste sur « chargement… » après un F5.
  loadGames();
  loadStatus();
  Promise.resolve(pcStateReady)
    .catch(() => {})
    .finally(() => {
      renderPads();
      sendPadsRoster();
    });
})();
