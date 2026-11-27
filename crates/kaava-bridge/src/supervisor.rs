//! The bridge's supervisor connection: `hello { token, role: "bridge" }` to the supervisor named
//! by its endpoint file, as any client, then the supervisor's allow-list for the role (§2.9). One
//! per connected phone, opened at its `hello_phone` and closed with it: while no phone is
//! connected the bridge holds no supervisor connection and no subscription.

use std::{path::Path, time::Duration};

use anyhow::{Context, Result, anyhow, bail};
use futures_util::{SinkExt, StreamExt};
use kaava_ipc::{ClientMsg, Role, ServerMsg};
use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, tungstenite::Message};

pub type Stream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// How long the supervisor has to answer the hello.
pub const HELLO_WAIT: Duration = Duration::from_secs(5);

/// Connects to the supervisor of `state_dir` as the bridge; its `welcome`'s features.
pub async fn connect(state_dir: &Path) -> Result<(Stream, Vec<String>)> {
    let ep = kaava_ipc::endpoint::read(state_dir).ok_or_else(|| anyhow!("no supervisor endpoint"))?;
    let work = async {
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}", ep.port)).await.context("connect to the supervisor")?;
        let hello = ClientMsg::Hello { token: ep.token.clone(), role: Some(Role::Bridge) };
        ws.send(Message::Text(serde_json::to_string(&hello)?.into())).await?;
        match ws.next().await {
            Some(Ok(Message::Text(t))) => match serde_json::from_str::<ServerMsg>(t.as_str())? {
                ServerMsg::Welcome { features, .. } => Ok((ws, features)),
                other => bail!("the supervisor said {other:?}"),
            },
            other => bail!("no welcome from the supervisor: {other:?}"),
        }
    };
    tokio::time::timeout(HELLO_WAIT, work).await.map_err(|_| anyhow!("the supervisor didn't answer"))?
}
