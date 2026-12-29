//! Lecture audio du client natif : décodage Opus (libopus) et envoi PCM
//! s16le 48 kHz stéréo à `pacat` (repli `pw-cat`), processus créé à la
//! première trame reçue.

use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, SyncSender};
use std::thread;

use gshine_core::media::OpusDecoder;

pub enum AudioCmd {
    Packet(Vec<u8>),
    Shutdown,
}

fn spawn_player() -> Option<Child> {
    let pacat = Command::new("pacat")
        .args([
            "--playback",
            "--raw",
            "--format=s16le",
            "--rate=48000",
            "--channels=2",
            "--latency-msec=20",
            "--client-name=gremote-client",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(child) = pacat {
        return Some(child);
    }
    Command::new("pw-cat")
        .args([
            "--playback",
            "--raw",
            "--format",
            "s16le",
            "--rate",
            "48000",
            "--channels",
            "2",
            "--latency",
            "20ms",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// Thread de lecture audio ; canal borné (le réseau abandonne une trame si
/// le lecteur est saturé, jamais de retard cumulé).
pub fn spawn_audio() -> SyncSender<AudioCmd> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<AudioCmd>(64);
    thread::Builder::new()
        .name("gremote-audio".to_string())
        .spawn(move || audio_loop(rx))
        .ok();
    tx
}

fn audio_loop(rx: Receiver<AudioCmd>) {
    let decoder = match OpusDecoder::new() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("[AUDIO] décodeur Opus indisponible : {}", e);
            return;
        }
    };
    let mut player: Option<Child> = None;
    loop {
        match rx.recv() {
            Ok(AudioCmd::Shutdown) | Err(_) => break,
            Ok(AudioCmd::Packet(packet)) => {
                if player.is_none() {
                    player = spawn_player();
                    if player.is_none() {
                        eprintln!("[AUDIO] ni pacat ni pw-cat disponible — son coupé");
                        return;
                    }
                }
                let Some(pcm) = decoder.decode(&packet, 960) else {
                    continue;
                };
                let Some(child) = player.as_mut() else {
                    break;
                };
                let Some(stdin) = child.stdin.as_mut() else {
                    break;
                };
                let bytes = unsafe {
                    std::slice::from_raw_parts(pcm.as_ptr() as *const u8, pcm.len() * 2)
                };
                if stdin.write_all(bytes).is_err() {
                    // Le lecteur est mort (serveur audio disparu) : on le
                    // relancera à la prochaine trame.
                    let _ = child.wait();
                    player = None;
                }
            }
        }
    }
    if let Some(mut child) = player.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}
