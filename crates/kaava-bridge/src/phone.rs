//! One phone's connection: its channel's frames in and out, [`crate::relay::Relay`] in between,
//! and its own supervisor connection. The bridge pings a connected phone ([`Limits::ping`]; any browser
//! answers by itself while its page runs), and closes one silent for [`Limits::silent`]: a phone that
//! went out of reach, or whose page iOS put to sleep, says nothing as it goes. It connects again when
//! it is back. With no phone connected there is no timer. A handshake ([`HANDSHAKE_WAIT`]), a pairing's
//! wait for Pair, and every send ([`Limits::send`]) are bounded too.
//!
//! - **A pairing channel** (Task 6) ends in `pair_wait`, then `paired` or `pair_refused`, then
//!   closes: no supervisor connection, nothing of the workspace.
//! - **Revoke** closes a connection at once: the device list's change wakes it, and the channel
//!   refuses every frame of a device no longer listed either way.

use std::{sync::Arc, time::Duration};

use anyhow::{Result, bail};
use futures_util::{SinkExt, StreamExt};
use kaava_ipc::{PairEnd, PcState, PhoneServerMsg, ServerMsg};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::{broadcast, watch},
    time::{Instant, MissedTickBehavior},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        protocol::{CloseFrame, frame::coding::CloseCode},
    },
};

use crate::{
    Config, Power,
    channel::{Channel, NOT_PAIRED, Opened, REPLACED},
    devices::Outcome,
    relay::{FromPhone, Relay},
    slots::{Kick, Slot},
};

/// How long a handshake may take, from the connection's first frame to its last handshake frame.
pub const HANDSHAKE_WAIT: Duration = Duration::from_secs(15);

/// How long the bridge waits for a phone.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Between two pings.
    pub ping: Duration,
    /// Nothing heard for this long (several pings): it is gone.
    pub silent: Duration,
    /// One frame may take this long to go: a phone that has stopped reading holds nothing up.
    pub send: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { ping: Duration::from_secs(25), silent: Duration::from_secs(80), send: Duration::from_secs(10) }
    }
}

/// How long the last word and the close may take.
const CLOSE_WAIT: Duration = Duration::from_secs(2);

/// The phone's end of the socket.
struct Line<S> {
    ws: WebSocketStream<S>,
    revoked: Option<watch::Receiver<u64>>,
    limits: Limits,
}

impl<S> Line<S>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    async fn send(&mut self, channel: &mut dyn Channel, text: &str) -> Result<()> {
        for frame in channel.seal(text)? {
            self.put(channel, Message::Binary(frame.into())).await?;
        }
        Ok(())
    }

    /// Sends `m`, unless the phone doesn't take it in time or is revoked meanwhile.
    async fn put(&mut self, channel: &mut dyn Channel, m: Message) -> Result<()> {
        let write = self.ws.send(m);
        let late = tokio::time::sleep(self.limits.send);
        tokio::pin!(write, late);
        loop {
            tokio::select! {
                r = &mut write => return Ok(r?),
                () = &mut late => bail!("the phone has stopped reading"),
                changed = async { self.revoked.as_mut().expect("guarded").changed().await }, if self.revoked.is_some() => {
                    if changed.is_err() || !channel.still_paired() {
                        bail!("revoked");
                    }
                }
            }
        }
    }

    /// Closes the socket, with a code the phone acts on if there is one, and lets it arrive.
    async fn close(&mut self, code: Option<u16>) {
        let _ = tokio::time::timeout(CLOSE_WAIT, async {
            let frame = code.map(|c| CloseFrame { code: CloseCode::from(c), reason: "".into() });
            if self.ws.close(frame).await.is_ok() {
                while let Some(Ok(_)) = self.ws.next().await {}
            }
        })
        .await;
    }
}

/// Runs one phone until it or the supervisor goes, the PC suspends, or its device is revoked.
pub async fn run<S>(ws: WebSocketStream<S>, mut channel: Box<dyn Channel>, cfg: Arc<Config>, power: broadcast::Receiver<Power>, slot: Slot, limits: Limits) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut line = Line { ws, revoked: cfg.channel.pc().map(|pc| pc.revoked()), limits };
    let mut sup: Option<crate::supervisor::Stream> = None;
    let end = talk(&mut line, &mut *channel, &mut sup, &cfg, power, slot).await;
    if let Some(mut s) = sup {
        let _ = tokio::time::timeout(CLOSE_WAIT, s.close(None)).await;
    }
    let code = match &end {
        Err(_) if channel.unknown() => Some(NOT_PAIRED),
        Ok(Some(Kick::Replaced)) => Some(REPLACED),
        _ => None,
    };
    line.close(code).await;
    end.map(|_| ())
}

/// [`run`]'s loop; the slot is given back as it ends.
async fn talk<S>(line: &mut Line<S>, channel: &mut dyn Channel, sup: &mut Option<crate::supervisor::Stream>, cfg: &Config, mut power: broadcast::Receiver<Power>, mut slot: Slot) -> Result<Option<Kick>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut relay = Relay::default();
    // It has proved who it is, spoken, and has its place.
    let mut placed = false;
    let mut heard = Instant::now();
    let mut ping = tokio::time::interval_at(heard + line.limits.ping, line.limits.ping);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let handshake = tokio::time::sleep(HANDSHAKE_WAIT);
    tokio::pin!(handshake);
    loop {
        tokio::select! {
            frame = line.ws.next() => {
                heard = Instant::now();
                let bytes = match frame {
                    Some(Ok(Message::Binary(b))) => b.to_vec(),
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    // Text frames are no channel frames; ping and pong are the socket's own.
                    Some(Ok(_)) => continue,
                };
                let text = match channel.open(&bytes)? {
                    Opened::Handshake { reply } => {
                        if let Some(r) = reply {
                            line.put(channel, Message::Binary(r.into())).await?;
                        }
                        continue;
                    }
                    Opened::Message(t) => t,
                    Opened::PairPending { offer_id, until } => {
                        if slot.pairing() {
                            pair_wait(line, channel, cfg, &offer_id, until).await;
                        }
                        break;
                    }
                };
                match relay.from_phone(&text, channel.ready()) {
                    FromPhone::Hello => {
                        // The paired device, as the channel proved it (a start from the phone names it).
                        relay.device = channel.device();
                        // Only now: a connection's first message can be a recording, and must not end the
                        // phone's real one.
                        if !placed && !slot.live(relay.device.as_ref().map(|d| d.id.as_str())) {
                            break;
                        }
                        placed = true;
                        let features = match crate::supervisor::connect(&cfg.state_dir).await {
                            Ok((mut s, f)) => {
                                // Kaava Remote: who this is comes first, so a PIN is asked before anything.
                                if let Some(device) = relay.device.clone().filter(|_| f.iter().any(|x| x == kaava_ipc::FEATURE_PHONE_REMOTE)) {
                                    s.send(Message::Text(serde_json::to_string(&kaava_ipc::ClientMsg::RemoteDevice { device })?.into())).await?;
                                }
                                *sup = Some(s);
                                relay.connected = true;
                                Some(f)
                            }
                            Err(_) => None,
                        };
                        line.send(channel, &relay.welcome(&cfg.pc_name, cfg.transport, features.as_deref())).await?;
                    }
                    FromPhone::Supervisor(msgs) => {
                        let Some(s) = sup.as_mut() else { continue };
                        for m in msgs {
                            s.send(Message::Text(serde_json::to_string(&m)?.into())).await?;
                        }
                    }
                    FromPhone::Phone(t) => line.send(channel, &t).await?,
                    FromPhone::Close(t) => {
                        line.send(channel, &t).await?;
                        break;
                    }
                }
            }
            // One that doesn't get so far in time (a phone that sent one message and stopped).
            () = &mut handshake, if !placed => break,
            // Its device connected again, or too many wait.
            k = &mut slot.kicked => return Ok(k.ok()),
            _ = ping.tick(), if placed => {
                if heard.elapsed() >= line.limits.silent {
                    break;
                }
                line.put(channel, Message::Ping(Default::default())).await?;
            }
            frame = async { sup.as_mut().expect("guarded").next().await }, if sup.is_some() => {
                match frame {
                    Some(Ok(Message::Text(t))) => {
                        let Ok(m) = serde_json::from_str::<ServerMsg>(t.as_str()) else { continue };
                        for out in relay.from_supervisor(m) {
                            line.send(channel, &out).await?;
                        }
                    }
                    // Output frames are never forwarded (the bridge never attaches, and drops any).
                    Some(Ok(Message::Binary(_) | Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => {}
                    // The supervisor went: the phone reconnects to fresh state; nothing is queued.
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                }
            }
            // Revoke: the device list changed; a device no longer in it is closed now, with no word.
            changed = async { line.revoked.as_mut().expect("guarded").changed().await }, if line.revoked.is_some() => {
                if changed.is_err() || !channel.still_paired() {
                    break;
                }
            }
            p = power.recv() => {
                if let Ok(Power::Suspend(at)) = p {
                    // The PC's last word before sleep (§2.4), then the channel closes.
                    let _ = line.send(channel, &serde_json::to_string(&PhoneServerMsg::Pc { state: PcState::Asleep, at })?).await;
                    break;
                }
            }
        }
    }
    Ok(None)
}

/// A pairing phone waits for Pair or Cancel on the PC, until `until` (Unix ms) and a second: it is
/// told `pair_wait`, then `paired` or `pair_refused`, and the channel closes. If it goes first the
/// offer ends `left` (the channel's drop).
async fn pair_wait<S>(line: &mut Line<S>, channel: &mut dyn Channel, cfg: &Config, offer_id: &str, until: u64)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let Some(mut outcomes) = channel.outcomes() else { return };
    if line.send(channel, &json(&PhoneServerMsg::PairWait)).await.is_err() {
        return;
    }
    let wait = Duration::from_millis(until.saturating_sub(crate::devices::now_ms()) + 1_000);
    let outcome = tokio::time::timeout(wait, async {
        loop {
            tokio::select! {
                o = outcomes.recv() => match o {
                    Ok((id, o)) if id == offer_id => return Some(o),
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return None,
                },
                // The phone sends nothing while it waits: anything, or its going, ends it.
                _ = line.ws.next() => return None,
            }
        }
    })
    .await;
    let reply = match outcome {
        Ok(Some(Outcome::Paired { device_id })) => PhoneServerMsg::Paired { device_id, pc_name: cfg.pc_name.clone() },
        Ok(Some(Outcome::Ended(reason))) => PhoneServerMsg::PairRefused { reason },
        Ok(None) => return,
        Err(_) => PhoneServerMsg::PairRefused { reason: PairEnd::Expired },
    };
    let _ = line.send(channel, &json(&reply)).await;
}

fn json(m: &PhoneServerMsg) -> String {
    serde_json::to_string(m).expect("serializable")
}
