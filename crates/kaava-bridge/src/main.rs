//! `kaava-bridge --state <dir> [--port <n>] [--channel noise|plaintext-test]`: the phone
//! companion's PC side (see the library's docs). Started by the supervisor with its stdin a pipe:
//! the bridge exits when that closes (the supervisor stopped it, or ended), so it never outlives
//! the supervisor. It listens on 127.0.0.1 only, on the port saved in the state folder (`port.rs`:
//! chosen once, picked again only if taken; `--port` overrides it and saves nothing), and writes
//! `bridge.json` (its pid and port) to the state folder.
//!
//! Its stdin and stdout are also the supervisor's control link (Task 6; `kaava_ipc::phone_pair`):
//! one JSON line each way, the PC's keys and the device list in ([`kaava_ipc::ToBridge`]), what
//! pairing did out ([`kaava_ipc::FromBridge`]). A line that isn't a message is skipped. Nothing is
//! printed but those lines (no log: a key or a code never reaches one).

use std::{path::PathBuf, sync::Arc};

use anyhow::{Context, Result, bail};
use kaava_bridge::{
    BRIDGE_FILE, Config, channel,
    devices::{Pc, now_ms},
    power, serve, tailscale,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::broadcast,
};

struct Args {
    state: PathBuf,
    port: Option<u16>,
    channel: String,
}

fn args() -> Result<Args> {
    let mut a = Args { state: PathBuf::new(), port: None, channel: "noise".into() };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let value = it.next().with_context(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--state" => a.state = PathBuf::from(value),
            "--port" => a.port = Some(value.parse().context("--port")?),
            "--channel" => a.channel = value,
            other => bail!("unknown argument {other:?}"),
        }
    }
    if a.state.as_os_str().is_empty() {
        bail!("--state is needed");
    }
    Ok(a)
}

fn main() {
    if let Err(e) = run() {
        eprintln!("kaava-bridge: {e:#}");
        std::process::exit(2);
    }
}

fn run() -> Result<()> {
    let a = args()?;
    let (pc, mut events) = Pc::new(now_ms);
    // Before anything listens: a release build refuses the plaintext channel.
    let kind = channel::by_name(&a.channel, Arc::clone(&pc))?;
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async move {
        let (listener, serve_info) = kaava_bridge::port::listen(&a.state, a.port).await?;
        let port = serve_info.port;
        let (tx, _) = broadcast::channel(4);
        if let Err(e) = power::register(tx.clone()) {
            eprintln!("kaava-bridge: no suspend notices: {e:#}");
        }
        let pc_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into());
        let cfg = Arc::new(Config { state_dir: a.state.clone(), channel: kind, pc_name, transport: kaava_ipc::Transport::Tailscale, power: tx, serve: serve_info });
        let file = a.state.join(BRIDGE_FILE);
        let tmp = a.state.join(format!("{BRIDGE_FILE}.tmp"));
        std::fs::write(&tmp, serde_json::json!({ "pid": std::process::id(), "port": port }).to_string())?;
        std::fs::rename(&tmp, &file)?;
        // One Tailscale check at a time (read-only, only when the supervisor asks): one asked for
        // while another runs is answered by that one.
        let checking = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let control = async {
            let mut lines = BufReader::new(tokio::io::stdin()).lines();
            // EOF (or an error) on stdin: the supervisor is gone or stopped us.
            while let Ok(Some(line)) = lines.next_line().await {
                match serde_json::from_str::<kaava_ipc::ToBridge>(&line) {
                    Ok(kaava_ipc::ToBridge::ServeCheck) => {
                        if !checking.swap(true, std::sync::atomic::Ordering::SeqCst) {
                            let (cfg, pc, checking) = (Arc::clone(&cfg), Arc::clone(&pc), Arc::clone(&checking));
                            tokio::spawn(async move {
                                let (state, host) = tailscale::check(tailscale::find(), cfg.serve.port).await;
                                cfg.serve.learned(host, matches!(state, kaava_ipc::ServeState::Ready { .. }));
                                checking.store(false, std::sync::atomic::Ordering::SeqCst);
                                pc.tell(kaava_ipc::FromBridge::Serve { serve: state, port: cfg.serve.port, moved_from: cfg.serve.moved_from() });
                            });
                        }
                    }
                    Ok(m) => pc.control(m),
                    Err(_) => {}
                }
            }
        };
        let tell = async {
            let mut out = tokio::io::stdout();
            while let Some(m) = events.recv().await {
                let mut line = serde_json::to_string(&m).expect("serializable");
                line.push('\n');
                if out.write_all(line.as_bytes()).await.is_err() || out.flush().await.is_err() {
                    break;
                }
            }
            std::future::pending::<()>().await
        };
        // An offer's deadline: a timer only while an offer has one (none: no wakeups).
        let expiry = async {
            loop {
                match pc.expire() {
                    Some(at) => {
                        let wait = std::time::Duration::from_millis(at.saturating_sub(now_ms()));
                        tokio::select! {
                            () = tokio::time::sleep(wait) => {}
                            () = pc.deadline_changed() => {}
                        }
                    }
                    None => pc.deadline_changed().await,
                }
            }
        };
        let result = tokio::select! {
            r = serve::serve(listener, Arc::clone(&cfg)) => r,
            () = control => Ok(()),
            () = tell => Ok(()),
            () = expiry => Ok(()),
        };
        let _ = std::fs::remove_file(&file);
        result
    })?;
    // tokio's stdin reader is a blocking read on a thread of its own: leave without waiting for it.
    std::process::exit(0);
}
