//! `kaava-bridge --state <dir> [--port <n>] [--channel noise|plaintext-test]`: the phone
//! companion's PC side (see the library's docs). Started by the supervisor with its stdin a pipe:
//! the bridge exits when that closes (the supervisor stopped it, or ended), so it never outlives
//! the supervisor. It listens on 127.0.0.1 only and writes `bridge.json` (its pid and port) to the
//! state folder.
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
    power, serve,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::broadcast,
};

struct Args {
    state: PathBuf,
    port: u16,
    channel: String,
}

fn args() -> Result<Args> {
    let mut a = Args { state: PathBuf::new(), port: 0, channel: "noise".into() };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let value = it.next().with_context(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--state" => a.state = PathBuf::from(value),
            "--port" => a.port = value.parse().context("--port")?,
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
        let listener = TcpListener::bind(("127.0.0.1", a.port)).await.context("listen on 127.0.0.1")?;
        let port = listener.local_addr()?.port();
        let (tx, _) = broadcast::channel(4);
        if let Err(e) = power::register(tx.clone()) {
            eprintln!("kaava-bridge: no suspend notices: {e:#}");
        }
        let pc_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into());
        let cfg = Arc::new(Config { state_dir: a.state.clone(), channel: kind, pc_name, transport: kaava_ipc::Transport::Tailscale, power: tx });
        let file = a.state.join(BRIDGE_FILE);
        let tmp = a.state.join(format!("{BRIDGE_FILE}.tmp"));
        std::fs::write(&tmp, serde_json::json!({ "pid": std::process::id(), "port": port }).to_string())?;
        std::fs::rename(&tmp, &file)?;
        let control = async {
            let mut lines = BufReader::new(tokio::io::stdin()).lines();
            // EOF (or an error) on stdin: the supervisor is gone or stopped us.
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(m) = serde_json::from_str::<kaava_ipc::ToBridge>(&line) {
                    pc.control(m);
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
            r = serve::serve(listener, cfg) => r,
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
