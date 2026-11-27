//! `kaava-bridge --state <dir> [--port <n>] [--channel noise|plaintext-test]`: the phone
//! companion's PC side (see the library's docs). Started by the supervisor with its stdin a pipe:
//! the bridge exits when that closes (the supervisor stopped it, or ended), so it never outlives
//! the supervisor. It listens on 127.0.0.1 only and writes `bridge.json` (its pid and port) to the
//! state folder.

use std::{path::PathBuf, sync::Arc};

use anyhow::{Context, Result, bail};
use kaava_bridge::{BRIDGE_FILE, Config, channel, power, serve};
use tokio::{io::AsyncReadExt, net::TcpListener, sync::broadcast};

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
    // Before anything listens: a release build refuses the plaintext channel.
    let kind = channel::by_name(&a.channel)?;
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
        let mut stdin = tokio::io::stdin();
        let mut buf = [0u8; 64];
        let result = tokio::select! {
            r = serve::serve(listener, cfg) => r,
            // EOF (or an error) on stdin: the supervisor is gone or stopped us.
            _ = async { while matches!(stdin.read(&mut buf).await, Ok(n) if n > 0) {} } => Ok(()),
        };
        let _ = std::fs::remove_file(&file);
        result
    })?;
    // tokio's stdin reader is a blocking read on a thread of its own: leave without waiting for it.
    std::process::exit(0);
}
