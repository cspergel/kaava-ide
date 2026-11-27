//! One phone's connection: its channel's frames in and out, [`crate::relay::Relay`] in between,
//! and its own supervisor connection. Event-driven only: no timer, no keepalive of its own (the
//! phone pings in the foreground, §2.3), so an idle phone costs the bridge no wakeups.

use std::sync::Arc;

use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use kaava_ipc::{PcState, PhoneServerMsg, ServerMsg};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::broadcast,
};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};

use crate::{
    Config, Power,
    channel::{Channel, Opened},
    relay::{FromPhone, Relay},
};

/// Runs one phone until it or the supervisor goes, or the PC suspends.
pub async fn run<S>(mut ws: WebSocketStream<S>, mut channel: Box<dyn Channel>, cfg: Arc<Config>, mut power: broadcast::Receiver<Power>) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut relay = Relay::default();
    let mut sup: Option<crate::supervisor::Stream> = None;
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
                };
                match relay.from_phone(&text, channel.ready()) {
                    FromPhone::Hello => {
                        // The paired device, as the channel proved it (a start from the phone names it).
                        relay.device = channel.device();
                        let features = match crate::supervisor::connect(&cfg.state_dir).await {
                            Ok((s, f)) => {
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

async fn send<S>(ws: &mut WebSocketStream<S>, channel: &mut dyn Channel, text: &str) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let frame = channel.seal(text)?;
    ws.send(Message::Binary(frame.into())).await?;
    Ok(())
}
