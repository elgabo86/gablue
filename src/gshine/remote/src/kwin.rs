//! Pont vers KWin : capture d'une sortie via `zkde_screencast_unstable_v1`
//! (node PipeWire, sans dialogue de permission) et injection clavier/souris
//! via `org_kde_kwin_fake_input`. Tout se fait dans un thread dédié qui possède
//! la connexion Wayland ; le serveur lui envoie des commandes et reçoit les
//! événements de source (prête / fermée).

use std::collections::HashSet;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::{
    self, OrgKdeKwinFakeInput,
};
use wayland_protocols_plasma::screencast::v1::client::zkde_screencast_stream_unstable_v1::{
    self, ZkdeScreencastStreamUnstableV1,
};
use wayland_protocols_plasma::screencast::v1::client::zkde_screencast_unstable_v1::{
    self, ZkdeScreencastUnstableV1,
};

#[derive(Clone, Debug)]
pub enum KwinMode {
    /// Sortie physique existante : la primaire du bureau (KScreen), repli
    /// première sortie non virtuelle.
    Physical,
    /// Session hors écran créée par gremote-session@ : sortie « Virtual-0 ».
    Virtual,
    /// Aucune sortie exploitable : créer une sortie virtuelle à la demande et
    /// la capturer (`stream_virtual_output`).
    ForceVirtual,
}

#[derive(Clone, Debug)]
pub struct KwinConfig {
    pub mode: KwinMode,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

#[derive(Clone, Debug)]
pub enum InputEvent {
    MouseAbs { nx: f64, ny: f64 },
    MouseRel { dx: f64, dy: f64 },
    MouseButton { code: u32, down: bool },
    Axis { axis: u32, value: f64 },
    Key { code: u32, down: bool },
    Reset,
}

#[derive(Clone, Debug)]
pub enum KwinCmd {
    Input(InputEvent),
    /// Nouvelle taille logique de la sortie (pour normaliser les coordonnées).
    SetSize { width: u32, height: u32 },
    /// Recrée un flux sur une sortie virtuelle (bascule écran disparu).
    CreateVirtual { width: u32, height: u32, name: String },
    Shutdown,
}

#[derive(Clone, Debug)]
pub enum KwinEvent {
    SourceReady {
        node_id: u32,
        serial: String,
        output_name: String,
        virtual_output: bool,
    },
    SourceClosed {
        reason: String,
    },
    Error {
        message: String,
    },
}

pub struct KwinBridge {
    pub tx: Sender<KwinCmd>,
    join: Option<thread::JoinHandle<()>>,
}

impl KwinBridge {
    pub fn spawn(config: KwinConfig, events: Sender<KwinEvent>) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<KwinCmd>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let join = thread::Builder::new()
            .name("gremote-kwin".to_string())
            .spawn(move || match Worker::new(config, events, rx) {
                Ok(mut worker) => {
                    let _ = ready_tx.send(Ok(()));
                    worker.run();
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| format!("thread KWin : {}", e))?;
        match ready_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => Ok(KwinBridge {
                tx,
                join: Some(join),
            }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("initialisation KWin expirée".to_string()),
        }
    }

    pub fn send(&self, cmd: KwinCmd) {
        let _ = self.tx.send(cmd);
    }
}

impl Drop for KwinBridge {
    fn drop(&mut self) {
        let _ = self.tx.send(KwinCmd::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// Résout le `object.serial` PipeWire d'un nœud (ce que GStreamer nomme
/// « source name/serial » dans `pipewiresrc target-object=`) à partir de son
/// identifiant de registre. KWin crée le nœud de façon asynchrone : on réessaie
/// un court instant.
pub fn resolve_pw_serial(node_id: u32) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Ok(out) = Command::new("pw-dump").output() {
            if out.status.success() {
                if let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                    if let Some(items) = json.as_array() {
                        for item in items {
                            if item.get("type").and_then(|v| v.as_str())
                                != Some("PipeWire:Interface:Node")
                            {
                                continue;
                            }
                            let id = item.get("id").and_then(|v| v.as_u64());
                            let props = item
                                .get("info")
                                .and_then(|i| i.get("props"))
                                .and_then(|p| p.as_object());
                            let serial = props
                                .and_then(|p| p.get("object.serial"))
                                .and_then(|v| {
                                    v.as_u64()
                                        .map(|n| n.to_string())
                                        .or_else(|| v.as_str().map(|s| s.to_string()))
                                });
                            let object_id = props
                                .and_then(|p| p.get("object.id"))
                                .and_then(|v| v.as_u64());
                            if id == Some(node_id as u64) || object_id == Some(node_id as u64) {
                                if let Some(serial) = serial {
                                    return Some(serial);
                                }
                            }
                        }
                    }
                }
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

struct State {
    cast: Option<ZkdeScreencastUnstableV1>,
    fake: Option<OrgKdeKwinFakeInput>,
    outputs: Vec<(u32, WlOutput, Option<String>)>,
    stream: Option<ZkdeScreencastStreamUnstableV1>,
    node: Option<u32>,
    failed: Option<String>,
    closed: Option<String>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlOutput, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &WlOutput,
        event: wl_output::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event {
            if let Some(entry) = state.outputs.iter_mut().find(|(_, o, _)| o == proxy) {
                entry.2 = Some(name);
            } else {
                // Repli si le proxy n'a pas été enregistré (ne devrait pas arriver).
                state.outputs.push((0, proxy.clone(), Some(name)));
            }
        }
    }
}

impl Dispatch<ZkdeScreencastUnstableV1, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &ZkdeScreencastUnstableV1,
        _event: zkde_screencast_unstable_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZkdeScreencastStreamUnstableV1, ()> for State {
    fn event(
        state: &mut Self,
        _proxy: &ZkdeScreencastStreamUnstableV1,
        event: zkde_screencast_stream_unstable_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        use zkde_screencast_stream_unstable_v1::Event;
        match event {
            Event::Created { node } => state.node = Some(node),
            Event::Closed => state.closed = Some("flux fermé par KWin".to_string()),
            Event::Failed { error } => state.failed = Some(error),
            _ => {}
        }
    }
}

impl Dispatch<OrgKdeKwinFakeInput, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &OrgKdeKwinFakeInput,
        _event: org_kde_kwin_fake_input::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

struct Worker {
    conn: Connection,
    queue: wayland_client::EventQueue<State>,
    state: State,
    config: KwinConfig,
    events: Sender<KwinEvent>,
    cmds: Receiver<KwinCmd>,
    width: u32,
    height: u32,
    scale: f64,
    held_keys: HashSet<u32>,
    held_buttons: HashSet<u32>,
    virtual_output: bool,
    output_name: String,
}

impl Worker {
    fn new(
        config: KwinConfig,
        events: Sender<KwinEvent>,
        cmds: Receiver<KwinCmd>,
    ) -> Result<Self, String> {
        let conn = Connection::connect_to_env()
            .map_err(|e| format!("connexion Wayland de la session impossible : {}", e))?;
        let (globals, queue) = registry_queue_init::<State>(&conn)
            .map_err(|e| format!("registre Wayland : {}", e))?;
        let qh = queue.handle();
        let cast: ZkdeScreencastUnstableV1 = globals
            .bind(&qh, 1..=4, ())
            .map_err(|e| format!("zkde_screencast_unstable_v1 indisponible : {}", e))?;
        let fake: OrgKdeKwinFakeInput = globals
            .bind(&qh, 1..=5, ())
            .map_err(|e| format!("org_kde_kwin_fake_input indisponible : {}", e))?;
        let mut state = State {
            cast: Some(cast),
            fake: Some(fake),
            outputs: Vec::new(),
            stream: None,
            node: None,
            failed: None,
            closed: None,
        };
        // Toutes les sorties exposées (nom lisible utile pour kscreen-doctor).
        for g in globals.contents().clone_list() {
            if g.interface == "wl_output" {
                if let Ok(output) = globals.bind::<WlOutput, State, ()>(&qh, 1..=4, ()) {
                    state.outputs.push((g.name, output, None));
                }
            }
        }
        let mut queue = queue;
        for _ in 0..8 {
            queue
                .roundtrip(&mut state)
                .map_err(|e| format!("échange Wayland : {}", e))?;
            if state.outputs.iter().all(|(_, _, name)| name.is_some()) {
                break;
            }
            thread::sleep(Duration::from_millis(30));
        }
        if let Some(fake) = state.fake.as_ref() {
            fake.authenticate(
                "gremote".to_string(),
                "Bureau distant Gablue".to_string(),
            );
        }
        let width = config.width.max(16);
        let height = config.height.max(16);
        let scale = if config.scale > 0.0 { config.scale } else { 1.0 };
        Ok(Self {
            conn,
            queue,
            state,
            config,
            events,
            cmds,
            width,
            height,
            scale,
            held_keys: HashSet::new(),
            held_buttons: HashSet::new(),
            virtual_output: false,
            output_name: String::new(),
        })
    }

    fn choose_output(&self) -> Option<(String, WlOutput)> {
        let first_any = self
            .state
            .outputs
            .iter()
            .find_map(|(_, o, name)| name.clone().map(|n| (n, o.clone())));
        match self.config.mode {
            KwinMode::Physical => {
                let primary = crate::output::primary_name();
                if let Some(name) = primary.as_deref() {
                    if let Some(hit) = self.state.outputs.iter().find_map(|(_, o, n)| {
                        n.as_deref()
                            .filter(|n| *n == name && !n.starts_with("Virtual"))
                            .map(|n| (n.to_string(), o.clone()))
                    }) {
                        return Some(hit);
                    }
                }
                self.state
                    .outputs
                    .iter()
                    .filter_map(|(_, o, name)| {
                        name.clone()
                            .filter(|n| !n.starts_with("Virtual"))
                            .map(|n| (n, o.clone()))
                    })
                    .next()
                    .or(first_any)
            }
            KwinMode::Virtual => self
                .state
                .outputs
                .iter()
                .filter_map(|(_, o, name)| {
                    name.clone()
                        .filter(|n| n.starts_with("Virtual"))
                        .map(|n| (n, o.clone()))
                })
                .next()
                .or(first_any),
            KwinMode::ForceVirtual => None,
        }
    }

    fn create_stream(&mut self) -> Result<(), String> {
        let qh = self.queue.handle();
        let cast = self.state.cast.clone().ok_or("screencast absent")?;
        self.state.node = None;
        self.state.failed = None;
        self.state.closed = None;
        let force_virtual = matches!(self.config.mode, KwinMode::ForceVirtual);
        let chosen = if force_virtual { None } else { self.choose_output() };
        let stream = if let Some((name, output)) = chosen {
            self.output_name = name;
            self.virtual_output = self.output_name.starts_with("Virtual");
            cast.stream_output(
                &output,
                zkde_screencast_unstable_v1::Pointer::Metadata.into(),
                &qh,
                (),
            )
        } else {
            self.output_name = "Virtual-gremote".to_string();
            self.virtual_output = true;
            cast.stream_virtual_output(
                "gremote".to_string(),
                self.width as i32,
                self.height as i32,
                self.scale,
                zkde_screencast_unstable_v1::Pointer::Metadata.into(),
                &qh,
                (),
            )
        };
        self.state.stream = Some(stream);
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            let _ = self.queue.roundtrip(&mut self.state);
            if let Some(err) = self.state.failed.take() {
                return Err(format!("screencast refusé par KWin : {}", err));
            }
            if let Some(node) = self.state.node.take() {
                let serial = resolve_pw_serial(node)
                    .ok_or_else(|| format!("nœud PipeWire {} introuvable dans pw-dump", node))?;
                let _ = self.events.send(KwinEvent::SourceReady {
                    node_id: node,
                    serial,
                    output_name: self.output_name.clone(),
                    virtual_output: self.virtual_output,
                });
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err("KWin n'a pas créé de flux screencast (délai dépassé)".to_string());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn run(&mut self) {
        if let Err(e) = self.create_stream() {
            let _ = self.events.send(KwinEvent::Error { message: e });
            return;
        }
        loop {
            match self.cmds.recv_timeout(Duration::from_millis(20)) {
                Ok(KwinCmd::Shutdown) => break,
                Ok(cmd) => self.apply_cmd(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            let _ = self.queue.dispatch_pending(&mut self.state);
            let _ = self.conn.flush();
            if let Some(err) = self.state.failed.take() {
                let _ = self.events.send(KwinEvent::SourceClosed { reason: err });
            }
            if let Some(reason) = self.state.closed.take() {
                let _ = self.events.send(KwinEvent::SourceClosed { reason });
            }
        }
        self.release_all();
        let _ = self.conn.flush();
    }

    fn apply_cmd(&mut self, cmd: KwinCmd) {
        match cmd {
            KwinCmd::Input(event) => self.apply_input(event),
            KwinCmd::SetSize { width, height } => {
                self.width = width.max(16);
                self.height = height.max(16);
            }
            KwinCmd::CreateVirtual { width, height, name } => {
                self.config.mode = KwinMode::ForceVirtual;
                self.width = width.max(16);
                self.height = height.max(16);
                if !name.is_empty() {
                    self.output_name = name;
                }
                self.virtual_output = true;
                if let Err(e) = self.create_stream() {
                    let _ = self.events.send(KwinEvent::Error { message: e });
                }
            }
            KwinCmd::Shutdown => {}
        }
    }

    fn apply_input(&mut self, event: InputEvent) {
        let Some(fake) = self.state.fake.clone() else { return };
        match event {
            InputEvent::MouseAbs { nx, ny } => {
                let nx = nx.clamp(0.0, 1.0);
                let ny = ny.clamp(0.0, 1.0);
                let lw = (self.width as f64 / self.scale).max(1.0);
                let lh = (self.height as f64 / self.scale).max(1.0);
                fake.pointer_motion_absolute(nx * lw, ny * lh);
            }
            InputEvent::MouseRel { dx, dy } => {
                fake.pointer_motion(dx, dy);
            }
            InputEvent::MouseButton { code, down } => {
                if down {
                    self.held_buttons.insert(code);
                } else {
                    self.held_buttons.remove(&code);
                }
                fake.button(code, if down { 1 } else { 0 });
            }
            InputEvent::Axis { axis, value } => {
                fake.axis(axis, value);
            }
            InputEvent::Key { code, down } => {
                if down {
                    self.held_keys.insert(code);
                } else {
                    self.held_keys.remove(&code);
                }
                fake.keyboard_key(code, if down { 1 } else { 0 });
            }
            InputEvent::Reset => self.release_all(),
        }
    }

    fn release_all(&mut self) {
        let Some(fake) = self.state.fake.clone() else {
            return;
        };
        let keys: Vec<u32> = self.held_keys.drain().collect();
        let buttons: Vec<u32> = self.held_buttons.drain().collect();
        for k in keys {
            fake.keyboard_key(k, 0);
        }
        for b in buttons {
            fake.button(b, 0);
        }
    }
}
