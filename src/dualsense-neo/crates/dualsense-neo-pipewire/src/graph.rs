//! The process-wide PipeWire graph: one main loop, one core connection, any
//! number of streams.
//!
//! One process may expose several nodes at once - the unified sink registers
//! the audio sink, the haptics sink and the mic source together - and they
//! must share a single main loop. Streams only push into / pull from the
//! lock-free rings ([`crate::ring`]); the device threads never appear here.
//!
//! Every `process` callback runs on PipeWire's realtime data thread
//! (`RT_PROCESS`): no locks, no allocation - the SPSC ring and the in-place
//! S16LE conversion are the whole budget.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use pipewire as pw;
use pw::spa;
use spa::pod::Pod;

use crate::ring;
use dualsense_neo_audio::encoder;

/// An `Audio/Sink` node: the graph delivers S16LE stereo, we ring it onward.
pub(crate) struct SinkSpec {
    pub producer: ring::Producer,
    pub name: String,
    pub desc: String,
    /// Operating latency published as ProcessLatency (see the sink's writer).
    pub latency_ms: u64,
}

/// An `Audio/Source` node: we fill the graph's buffers from the ring.
pub(crate) struct SourceSpec {
    pub consumer: Arc<Mutex<ring::Consumer>>,
    /// Set while the graph actually drives this stream (state == Streaming),
    /// i.e. some client is capturing. The writer keys the mic gate on it, so
    /// the pad's microphone - and its firmware-blinking LED - only runs while
    /// something records.
    pub active: Arc<AtomicBool>,
    pub name: String,
    pub desc: String,
}

/// Source casque ajoutée/retirée à chaud selon le statut micro casque de la
/// DualSense Bluetooth (canal booléen lecteur -> boucle PipeWire).
pub(crate) struct DynamicSource {
    pub spec: SourceSpec,
    pub rx: pw::channel::Receiver<bool>,
    pub initial_present: bool,
}

/// Nom PipeWire de la source micro DualSense Bluetooth.
pub(crate) fn mic_description(headset_mic: bool) -> &'static str {
    if headset_mic {
        "DualSense Headset Microphone (Bluetooth)"
    } else {
        "DualSense Internal Microphone (Bluetooth)"
    }
}

/// Crée le flux PipeWire `Audio/Source` du micro (nom + description).
fn create_source_stream(
    core: &pw::core::Core,
    name: &str,
    desc: &str,
    consumer: Arc<Mutex<ring::Consumer>>,
    active: Arc<AtomicBool>,
    controller_mac: Option<&str>,
) -> Result<(pw::stream::Stream, pw::stream::StreamListener<()>)> {
    let mut props = pw::properties::properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CLASS => "Audio/Source",
        *pw::keys::AUDIO_CHANNELS => "1",
        *pw::keys::NODE_LATENCY => "480/48000",
    };
    props.insert(*pw::keys::NODE_NAME, name);
    props.insert(*pw::keys::NODE_DESCRIPTION, desc);
    // Même priorité que le sink BT : le micro BT reste choisi par défaut
    // même si la carte USB DualSense (1100) apparaît en charge.
    props.insert(*pw::keys::PRIORITY_SESSION, "1500");
    // Même groupe que le sink : le graphe micro reste sur Dummy-Driver
    // quand l'applet son de KDE capture aussi des sources à 25 Hz.
    props.insert(*pw::keys::NODE_GROUP, "pipewire.dummy");
    // MAC du contrôleur (HID_UNIQ) : WirePlumber ne masque que la carte USB
    // de la même manette quand son audio Bluetooth est actif.
    if let Some(mac) = controller_mac {
        props.insert("gablue.controller.mac", mac);
    }

    let stream = pw::stream::Stream::new(core, name, props)
        .with_context(|| format!("creating stream {name}"))?;
    let listener = stream
        .add_local_listener_with_user_data(())
        .state_changed({
            let active = active.clone();
            move |_stream, (), _old, new| {
                // Streaming = a client is actually capturing; anything
                // else means the mic can rest (and its LED stop blinking).
                active.store(
                    matches!(new, pw::stream::StreamState::Streaming),
                    Ordering::Relaxed,
                );
            }
        })
        .process(move |stream, ()| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            // Fill what the follower wants this cycle; filling the whole
            // mapped buffer (often several quanta) drains the ring in
            // bursts that then silence-pad - chopped-up capture.
            let requested = buffer.requested() as usize;
            let datas = buffer.datas_mut();
            let Some(data) = datas.first_mut() else {
                return;
            };
            let stride = 2usize; // S16 mono
            let n_frames = if let Some(slice) = data.data() {
                let mut n = slice.len() / stride;
                if requested > 0 {
                    n = n.min(requested);
                }
                // Real samples then silence padding. Le consommateur est
                // partagé (Arc<Mutex>) pour pouvoir recréer le nœud lors d'un
                // changement de micro casque/interne sans couper le sink.
                match consumer.lock() {
                    Ok(mut consumer) => {
                        consumer.pull_upto_le_bytes(&mut slice[..n * stride]);
                    }
                    Err(_) => slice[..n * stride].fill(0),
                }
                n
            } else {
                0
            };
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = stride as _;
            *chunk.size_mut() = (stride * n_frames) as _;
        })
        .register()
        .with_context(|| format!("registering listener for {name}"))?;

    let values = format_pod(1)?;
    let mut params = [Pod::from_bytes(&values).context("format POD is invalid")?];
    stream
        .connect(
            spa::utils::Direction::Output,
            None,
            pw::stream::StreamFlags::AUTOCONNECT
                | pw::stream::StreamFlags::MAP_BUFFERS
                | pw::stream::StreamFlags::RT_PROCESS,
            &mut params,
        )
        .with_context(|| format!("connecting source stream {name}"))?;
    Ok((stream, listener))
}

/// Serialize the fixed S16LE / 48 kHz format POD for `channels` channels.
fn format_pod(channels: u32) -> Result<Vec<u8>> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::S16LE);
    info.set_rate(encoder::SAMPLE_RATE);
    info.set_channels(channels);
    let obj = spa::pod::Value::Object(spa::pod::Object {
        type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    });
    Ok(
        spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &obj)
            .context("serializing format POD")?
            .0
            .into_inner(),
    )
}

/// Publish the sink's real output delay as ProcessLatency: without it the
/// graph sees ~0 and a video player has no way to lip-sync against a sink
/// that is actually `latency_ms` behind. The pad's own buffer sits on top
/// and is not observable (SPEC §4.2), so this is a lower bound. Failure is
/// logged, not fatal: audio works without it, only sync suffers.
fn publish_process_latency(stream: &pw::stream::Stream, latency_ms: u64) -> Result<()> {
    // `SPA_PARAM_PROCESS_LATENCY_ns` from spa/param/latency.h; libspa-sys 0.8
    // does not export the property enum, so it is pinned here.
    const SPA_PARAM_PROCESS_LATENCY_NS: u32 = 3;
    let process_latency = spa::pod::Value::Object(spa::pod::Object {
        type_: spa::utils::SpaTypes::ObjectParamProcessLatency.as_raw(),
        id: spa::param::ParamType::ProcessLatency.as_raw(),
        properties: vec![spa::pod::Property::new(
            SPA_PARAM_PROCESS_LATENCY_NS,
            spa::pod::Value::Long(latency_ms as i64 * 1_000_000),
        )],
    });
    let values: Vec<u8> = spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &process_latency,
    )
    .context("serializing ProcessLatency POD")?
    .0
    .into_inner();
    let pod = Pod::from_bytes(&values).context("ProcessLatency POD is invalid")?;
    stream
        .update_params(&mut [pod])
        .context("publishing ProcessLatency")?;
    Ok(())
}

/// Register every requested stream on one main loop and run it until
/// SIGINT/SIGTERM. Sets `stop` on the way out so device threads wind down.
pub(crate) fn run(
    sinks: Vec<SinkSpec>,
    sources: Vec<SourceSpec>,
    dynamic_source: Option<DynamicSource>,
    stop: &Arc<AtomicBool>,
    controller_mac: Option<String>,
) -> Result<()> {
    pw::init();
    let main_loop = pw::main_loop::MainLoop::new(None).context("creating PipeWire main loop")?;
    let context = pw::context::Context::new(&main_loop).context("creating PipeWire context")?;
    let core = context.connect(None).context("connecting to PipeWire")?;

    // Quit the loop on Ctrl-C / SIGTERM; the device threads see `stop` and
    // wind down. `add_signal_local` lives on the LoopRef reached via `.loop_()`
    // and consumes the (process-wide blocked) signal via signalfd.
    let _sigint = {
        let lp = main_loop.downgrade();
        main_loop
            .loop_()
            .add_signal_local(pw::loop_::Signal::SIGINT, move || {
                if let Some(lp) = lp.upgrade() {
                    lp.quit();
                }
            })
    };
    let _sigterm = {
        let lp = main_loop.downgrade();
        main_loop
            .loop_()
            .add_signal_local(pw::loop_::Signal::SIGTERM, move || {
                if let Some(lp) = lp.upgrade() {
                    lp.quit();
                }
            })
    };

    // Streams and listeners must outlive the loop; dropping either detaches it.
    let mut streams = Vec::new();
    let mut listeners = Vec::new();

    for spec in sinks {
        let SinkSpec {
            mut producer,
            name,
            desc,
            latency_ms,
        } = spec;
        let mut props = pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_CLASS => "Audio/Sink",
            *pw::keys::AUDIO_CHANNELS => "2",
            // Ask the graph to drive us in ~10 ms quanta to match the report cadence.
            *pw::keys::NODE_LATENCY => "480/48000",
        };
        props.insert(*pw::keys::NODE_NAME, name.as_str());
        props.insert(*pw::keys::NODE_DESCRIPTION, desc.as_str());
        // Priorité au Bluetooth quand la DualSense est aussi branchée en USB
        // (la carte ALSA UCM USB est à 1100) : le câble ne sert qu'à charger.
        props.insert(*pw::keys::PRIORITY_SESSION, "1500");
        // Graphe isolé sur le Dummy-Driver : sans groupe, les noeuds non liés
        // à un driver sont rattachés au premier driver actif (HDMI/ALSA dès
        // que l'applet son de KDE crée ses volume meters à 25 Hz), et le
        // sink s'arrête (vérifié 30/12/2026 : VacuumTube cesse d'émettre,
        // le signal radio se vide). Même groupe que Dummy-Driver
        // (pipewire.dummy) : notre graphe garde son propre driver.
        props.insert(*pw::keys::NODE_GROUP, "pipewire.dummy");
        if let Some(mac) = controller_mac.as_deref() {
            props.insert("gablue.controller.mac", mac);
        }

        let stream = pw::stream::Stream::new(&core, &name, props)
            .with_context(|| format!("creating stream {name}"))?;
        let listener = stream
            .add_local_listener_with_user_data(())
            .process(move |stream, ()| {
                let Some(mut buffer) = stream.dequeue_buffer() else {
                    return;
                };
                let datas = buffer.datas_mut();
                let Some(data) = datas.first_mut() else {
                    return;
                };
                // The graph's valid samples start at chunk.offset() within the
                // mapped buffer, NOT at 0. `data()` returns the whole region,
                // which PipeWire reuses cycle to cycle - reading from 0 pulls
                // stale bytes from an earlier cycle, heard as overlaid audio.
                let (offset, size) = {
                    let chunk = data.chunk();
                    (chunk.offset() as usize, chunk.size() as usize)
                };
                if let Some(slice) = data.data() {
                    let start = offset.min(slice.len());
                    let end = (offset + size).min(slice.len());
                    // Negotiated as S16LE stereo; two bytes per sample.
                    producer.push_le_bytes(&slice[start..end]);
                }
            })
            .register()
            .with_context(|| format!("registering listener for {name}"))?;

        let values = format_pod(2)?;
        let mut params = [Pod::from_bytes(&values).context("format POD is invalid")?];
        stream
            .connect(
                spa::utils::Direction::Input,
                None,
                // RT_PROCESS: run `process` on the data thread, not bounced to
                // this main-loop thread and its scheduling jitter.
                pw::stream::StreamFlags::AUTOCONNECT
                    | pw::stream::StreamFlags::MAP_BUFFERS
                    | pw::stream::StreamFlags::RT_PROCESS,
                &mut params,
            )
            .with_context(|| format!("connecting sink stream {name}"))?;

        if let Err(e) = publish_process_latency(&stream, latency_ms) {
            eprintln!("note: {name}: {e:#}; A/V sync will not see our {latency_ms} ms delay");
        }
        streams.push(stream);
        listeners.push(listener);
    }

    let mut static_sources = Vec::new();
    for spec in sources {
        let SourceSpec {
            consumer,
            active,
            name,
            desc,
        } = spec;
        static_sources.push(create_source_stream(
            &core,
            &name,
            &desc,
            consumer,
            active,
            controller_mac.as_deref(),
        )?);
    }

    // Source casque optionnelle (DualSense Bluetooth) : créée/retirée à chaud
    // quand le statut micro casque change, sans toucher aux autres nœuds.
    let dynamic_slot: Rc<RefCell<Option<(pw::stream::Stream, pw::stream::StreamListener<()>)>>> =
        Rc::new(RefCell::new(None));
    let mut dynamic_guard = None;
    if let Some(dynsrc) = dynamic_source {
        let DynamicSource {
            spec,
            rx,
            initial_present,
        } = dynsrc;
        let SourceSpec {
            consumer,
            active,
            name,
            desc,
        } = spec;
        if initial_present {
            *dynamic_slot.borrow_mut() = Some(create_source_stream(
                &core,
                &name,
                &desc,
                consumer.clone(),
                active.clone(),
                controller_mac.as_deref(),
            )?);
        }
        let slot = dynamic_slot.clone();
        let core_cb = core.clone();
        let name_cb = name.clone();
        let desc_cb = desc.clone();
        let consumer_cb = consumer.clone();
        let active_cb = active.clone();
        let mac_cb = controller_mac.clone();
        dynamic_guard = Some(rx.attach(main_loop.loop_(), move |present: bool| {
            if present {
                if slot.borrow().is_none() {
                    match create_source_stream(
                        &core_cb,
                        &name_cb,
                        &desc_cb,
                        consumer_cb.clone(),
                        active_cb.clone(),
                        mac_cb.as_deref(),
                    ) {
                        Ok(pair) => {
                            println!("mic:      source casque détectée - \"{desc_cb}\" ajoutée");
                            *slot.borrow_mut() = Some(pair);
                        }
                        Err(e) => eprintln!("mic:      erreur ajout source casque : {e:#}"),
                    }
                }
            } else {
                active_cb.store(false, Ordering::Relaxed);
                *slot.borrow_mut() = None;
                println!("mic:      source casque retirée");
            }
        }));
    }

    main_loop.run(); // blocks until SIGINT/SIGTERM quits it
    drop(dynamic_guard);
    drop(dynamic_slot);
    drop(static_sources);
    stop.store(true, Ordering::Relaxed);
    Ok(())
}
