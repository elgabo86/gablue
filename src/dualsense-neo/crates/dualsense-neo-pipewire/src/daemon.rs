//! `daemon` mode: supervise the audio sink across controller connect/disconnect.
//!
//! Intended to run as a **`systemd --user`** service (see
//! `packaging/dualsense-neo.service`). PipeWire is per-user, so this must run in the
//! user's session, not as a system daemon. It waits for the DualSense to appear
//! on Bluetooth, runs the sink as a child process, restarts it on reconnect, and
//! tears it down on SIGINT/SIGTERM.
//!
//! The sink runs as a **child process** rather than in-thread: killing a child is
//! a clean teardown, and it sidesteps re-initialising PipeWire in one process
//! across many connect/disconnect cycles.

use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};

use dualsense_neo::device;

const POLL: Duration = Duration::from_millis(500);

/// Supervise `dualsense-neo sink <sink_args>` across pad connect/disconnect.
///
/// With `exit_on_disconnect` the daemon returns as soon as the controller is
/// gone (and immediately if it is absent at startup): used by the systemd
/// path unit `dualsense-neo.path`, which starts the service when the
/// Bluetooth DualSense appears, so no process stays alive without a pad.
pub fn run(
    sink_args: Vec<String>,
    device_override: Option<std::path::PathBuf>,
    exit_on_disconnect: bool,
) -> Result<()> {
    let shutdown = Arc::new(AtomicBool::new(false));
    install_signals(shutdown.clone());

    let exe = std::env::current_exe().context("finding our own binary")?;
    println!("daemon:   supervising the DualSense audio sink (SIGINT/SIGTERM to stop)");

    while !shutdown.load(Ordering::Relaxed) {
        if !pad_present(&device_override) {
            if exit_on_disconnect {
                break;
            }
            thread::sleep(POLL);
            continue;
        }
        println!("daemon:   controller connected - starting sink");
        let mut child = spawn_sink(&exe, &sink_args, &device_override)?;

        // Run until the pad disconnects, the child exits, or we're asked to stop.
        while !shutdown.load(Ordering::Relaxed) {
            if let Some(status) = child.try_wait().context("polling the sink child")? {
                println!("daemon:   sink exited ({status}) - will retry when reconnected");
                break;
            }
            if !pad_present(&device_override) {
                println!("daemon:   controller disconnected - stopping sink");
                stop_child(&mut child);
                if exit_on_disconnect {
                    println!("daemon:   stopped");
                    return Ok(());
                }
                break;
            }
            thread::sleep(POLL);
        }
        if shutdown.load(Ordering::Relaxed) {
            stop_child(&mut child);
        }
    }
    println!("daemon:   stopped");
    Ok(())
}

fn pad_present(device_override: &Option<std::path::PathBuf>) -> bool {
    match device_override {
        Some(p) => p.exists(),
        None => device::find_node().is_ok(),
    }
}

fn spawn_sink(
    exe: &std::path::Path,
    sink_args: &[String],
    device_override: &Option<std::path::PathBuf>,
) -> Result<Child> {
    let mut cmd = Command::new(exe);
    if let Some(p) = device_override {
        cmd.arg("--device").arg(p);
    }
    cmd.arg("sink").args(sink_args);
    cmd.spawn().context("spawning the sink child process")
}

/// Ask the child to shut down cleanly (SIGINT → its PipeWire handler), reap it,
/// and SIGKILL if it does not exit within ~2 s.
fn stop_child(child: &mut Child) {
    // SAFETY: kill(2) targeting our own child's pid.
    unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGINT);
    }
    for _ in 0..20 {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Block SIGINT/SIGTERM process-wide and set `shutdown` when one arrives.
///
/// A dedicated `sigwait` thread consumes the (blocked) signal. The child sink
/// inherits the blocked mask and handles its own copy via its PipeWire signalfd,
/// so a terminal Ctrl-C or a systemd cgroup SIGTERM cleanly stops both.
fn install_signals(shutdown: Arc<AtomicBool>) {
    // SAFETY: standard POSIX signal-mask setup, then a blocking sigwait.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        thread::spawn(move || {
            let mut sig: libc::c_int = 0;
            libc::sigwait(&set, &mut sig);
            shutdown.store(true, Ordering::Relaxed);
        });
    }
}
