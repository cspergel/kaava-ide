//! One phone's connection: its channel's frames in and out, [`crate::relay::Relay`] in between,
//! and its own supervisor connection. Event-driven only: no timer, no keepalive of its own (the
//! phone pings in the foreground, §2.3), so an idle phone costs the bridge no wakeups. The two
//! bounded waits are a handshake's ([`HANDSHAKE_WAIT`]) and a pairing's wait for Pair.
//!
//! - **A pairing channel** (Task 6) ends in `pair_wait`, then `paired` or `pair_refused`, then
//!   closes: no supervisor connection, nothing of the workspace.
//! - **Revoke** closes a connection at once: the device list's change wakes it, and the channel
//!   refuses every frame of a device no longer listed either way.

use std::{sync::Arc, time::Duration};

use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use kaava_ipc::{PairEnd, PcState, PhoneServerMsg, ServerMsg};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::broadcast,
};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};

use crate::{
    Config, Power,
    channel::{Channel, Opened},
    devices::Outcome,
    relay::{FromPhone, Relay},
};

/// How long a handshake may take, from the connection's first frame to its last handshake frame.
pub const HANDSHAKE_WAIT: Duration = Duration::from_secs(15);

/// Runs one phone until it or the supervisor goes, the PC suspends, or its device is revoked.
pub async fn run<S>(mut ws: WebSocketStream<S>, mut channel: Box<dyn Channel>, cfg: Arc<Config>, mut power: broadcast::Receiver<Power>) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut relay = Relay::default();
    let mut sup: Option<crate::supervisor::Stream> = None;
    let mut revoked = cfg.channel.pc().map(|pc| pc.revoked());
    let handshake = tokio::time::sleep(HANDSHAKE_WAIT);
    tokio::pin!(handshake);
    loop {
        tokio::select! {
            frame = ws.next() => {
                let bytes = match frame {
                    Some(Ok(Message::Binary(b))) => b.to_vec(),
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    // Text frames are no channel frames; ping and pong are the socket's own.
                    Some(Ok(_)) => continue,
                };
                let text = match channel.open(&bytes)? {
                    Opened::Handshake { reply } => {
                        if let Some(r) = reply {
                            ws.send(Message::Binary(r.into())).await?;
                        }
                        continue;
                    }
                    Opened::Message(t) => t,
                    Opened::PairPending { offer_id, until } => {
                        pair_wait(&mut ws, &mut *channel, &cfg, &offer_id, until).await;
                        break;
                    }
                };
                match relay.from_phone(&text, channel.ready()) {
                    FromPhone::Hello => {
                        // The paired device, as the channel proved it (a start from the phone names it).
                        relay.device = channel.device();
                        let features = match crate::supervisor::connect(&cfg.state_dir).await {
                            Ok((mut s, f)) => {
                                // Kaava Remote: who this is comes first, so a PIN is asked before anything.
                                if let Some(device) = relay.device.clone().filter(|_| f.iter().any(|x| x == kaava_ipc::FEATURE_PHONE_REMOTE)) {
                                    s.send(Message::Text(serde_json::to_string(&kaava_ipc::ClientMsg::RemoteDevice { device })?.into())).await?;
                                }
                                sup = Some(s);
                                relay.connected = true;
                                Some(f)
                            }
                            Err(_) => None,
                        };
                        send(&mut ws, &mut *channel, &relay.welcome(&cfg.pc_name, cfg.transport, features.as_deref())).await?;
                    }
                    FromPhone::Supervisor(msgs) => {
                        let Some(s) = sup.as_mut() else { continue };
                        for m in msgs {
                            s.send(Message::Text(serde_json::to_string(&m)?.into())).await?;
                        }
                    }
                    FromPhone::Phone(t) => send(&mut ws, &mut *channel, &t).await?,
                    FromPhone::Close(t) => {
                        send(&mut ws, &mut *channel, &t).await?;
                        break;
                    }
                }
            }
            // A handshake that doesn't finish in time (a phone that sent one message and stopped).
            () = &mut handshake, if !channel.ready() => break,
            frame = async { sup.as_mut().expect("guarded").next().await }, if sup.is_some() => {
                match frame {
                    Some(Ok(Message::Text(t))) => {
                        let Ok(m) = serde_json::from_str::<ServerMsg>(t.as_str()) else { continue };
                        for out in relay.from_supervisor(m) {
                            send(&mut ws, &mut *channel, &out).await?;
                        }
                    }
                    // Output frames are never forwarded (the bridge never attaches, and drops any).
                    Some(Ok(Message::Binary(_) | Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => {}
                    // The supervisor went: the phone reconnects to fresh state; nothing is queued.
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                }
            }
            // Revoke: the device list changed; a device no longer in it is closed now, with no word.
            changed = async { revoked.as_mut().expect("guarded").changed().await }, if revoked.is_some() => {
                if changed.is_err() || !channel.still_paired() {
                    break;
                }
            }
            p = power.recv() => {
                if let Ok(Power::Suspend(at)) = p {
                    // The PC's last word before sleep (§2.4), then the channel closes.
                    let _ = send(&mut ws, &mut *channel, &serde_json::to_string(&PhoneServerMsg::Pc { state: PcState::Asleep, at })?).await;
                    break;
                }
            }
        }
    }
    if let Some(mut s) = sup {
        let _ = s.close(None).await;
    }
    let _ = ws.close(None).await;
    Ok(())
}

/// A pairing phone waits for Pair or Cancel on the PC, until `until` (Unix ms) and a second: it is
/// told `pair_wait`, then `paired` or `pair_refused`, and the channel closes. If it goes first the
/// offer ends `left` (the channel's drop).
async fn pair_wait<S>(ws: &mut WebSocketStream<S>, channel: &mut dyn Channel, cfg: &Config, offer_id: &str, until: u64)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let Some(mut outcomes) = channel.outcomes() else { return };
    if send(ws, channel, &json(&PhoneServerMsg::PairWait)).await.is_err() {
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
                _ = ws.next() => return None,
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
    let _ = send(ws, channel, &json(&reply)).await;
}

fn json(m: &PhoneServerMsg) -> String {
    serde_json::to_string(m).expect("serializable")
}

async fn send<S>(ws: &mut WebSocketStream<S>, channel: &mut dyn Channel, text: &str) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    for frame in channel.seal(text)? {
        ws.send(Message::Binary(frame.into())).await?;
    }
    Ok(())
}
