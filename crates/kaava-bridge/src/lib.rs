//! `kaava-bridge`: the phone companion's PC side (docs/plans/2026-11-27-phone-companion.md, §2.9,
//! Task 5). A separate process the supervisor starts only while Phone is on (`bridge_host.rs` in
//! the supervisor) and stops when it turns off: off is no process, no port, no thread.
//!
//! - [`serve`]: one port on 127.0.0.1 only: the PWA's files, and the phone's channel; [`port`]
//!   keeps that port the same across restarts (Tailscale Serve points at it).
//! - [`tailscale`]: the read-only Tailscale Serve check, run only when the supervisor asks.
//! - [`channel`]: the channel behind a trait: [`noise`]'s Noise, pairing with [`pair`]'s offers,
//!   then each paired device's connection ([`devices`]: the keys and the device list, given by the
//!   supervisor). The bridge's own tests can also use a plaintext channel that exists only in a
//!   test build.
//! - [`relay`]: what passes between a phone and the supervisor, pure.
//! - [`phone`]: one phone's connection, with its own supervisor connection ([`supervisor`]), as
//!   `role: "bridge"`, whose allow-list the supervisor enforces.
//! - [`slots`]: which connections may stay.
//! - [`power`]: the suspend notice, the PC's last word to each phone.
//!
//! All the companion's network code lives here; the supervisor's own egress stays
//! `notify/egress.rs`.

pub mod channel;
pub mod devices;
pub mod noise;
pub mod pair;
pub mod phone;
pub mod port;
pub mod power;
pub mod relay;
pub mod serve;
pub mod slots;
pub mod supervisor;
pub mod tailscale;

use std::path::PathBuf;

use tokio::sync::broadcast;

/// A power notice, with its time (Unix ms).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    Suspend(u64),
    Resume(u64),
}

/// What every connection shares.
pub struct Config {
    /// The supervisor's state folder: its endpoint file is there.
    pub state_dir: PathBuf,
    pub channel: Box<dyn channel::ChannelKind>,
    pub pc_name: String,
    pub transport: kaava_ipc::Transport,
    /// The power notices, to every phone.
    pub power: broadcast::Sender<Power>,
    /// The loopback port, and the PC's `ts.net` name as the last Serve check read it.
    pub serve: port::ServeInfo,
}

/// The file the bridge writes in the state folder once it listens: `{ "pid", "port" }`.
pub const BRIDGE_FILE: &str = "bridge.json";
