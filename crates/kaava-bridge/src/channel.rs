//! The phone's channel, behind a trait (the plan's §2.3; Task 6 builds the encrypted one).
//!
//! The bridge carries WebSocket binary frames between the phone and itself. A [`Channel`] turns
//! them into the phone's JSON and back: Task 6's is Noise (`Noise_IK_25519_AESGCM_SHA256`), whose
//! handshake comes first and whose every frame after it must decrypt, in order, or the connection
//! closes. Until it exists, the bridge's only channel outside its tests is [`NotBuilt`], which
//! refuses every connection: the PWA's files are served, nothing else is.
//!
//! **The test-only plaintext channel** ([`Plaintext`]) exists only with the `test-plaintext`
//! feature *and* debug assertions, so no release build has it, and a release build started with
//! `--channel plaintext-test` refuses to run ([`by_name`]; `tests/release_refuses_plaintext.rs`).

use anyhow::{Result, bail};

/// What a frame from the phone turned out to be.
#[derive(Debug, PartialEq, Eq)]
pub enum Opened {
    /// A handshake message: nothing to act on. `reply`, if any, goes back to the phone as it is.
    Handshake { reply: Option<Vec<u8>> },
    /// One of the phone's JSON messages.
    Message(String),
}

/// One phone connection's channel. Any `Err` closes the connection.
pub trait Channel: Send {
    /// A frame from the phone.
    fn open(&mut self, frame: &[u8]) -> Result<Opened>;
    /// A message to the phone, as a frame.
    fn seal(&mut self, text: &str) -> Result<Vec<u8>>;
    /// The handshake is complete: only then may anything be acted on (the plan's §2.3: IK's first
    /// message can be replayed, so it carries no action).
    fn ready(&self) -> bool;
    /// The paired device on the other end, from the bridge's own device list once the handshake
    /// proved it (Task 6), never from the phone's words. A start from the phone needs one
    /// (phone_start.rs): `None` refuses it.
    fn device(&self) -> Option<kaava_ipc::PhoneDevice> {
        None
    }
}

/// Makes each connection's channel.
pub trait ChannelKind: Send + Sync {
    /// A new connection's channel, or why none can be made (the connection is refused).
    fn start(&self) -> Result<Box<dyn Channel>>;
    fn name(&self) -> &'static str;
}

/// The channel until Task 6: every connection refused.
pub struct NotBuilt;

impl ChannelKind for NotBuilt {
    fn start(&self) -> Result<Box<dyn Channel>> {
        bail!("pairing isn't available yet: the encrypted channel is not built")
    }

    fn name(&self) -> &'static str {
        "noise"
    }
}

/// Whether this build has the plaintext test channel.
pub const PLAINTEXT_BUILT: bool = cfg!(all(feature = "test-plaintext", debug_assertions));

/// The channel named on the command line (`--channel`): `noise` (the default), or
/// `plaintext-test` in a test build only. A release build refuses plaintext whatever its features.
pub fn by_name(name: &str) -> Result<Box<dyn ChannelKind>> {
    match name {
        "noise" => Ok(Box::new(NotBuilt)),
        "plaintext-test" => plaintext(),
        other => bail!("unknown channel {other:?}"),
    }
}

#[cfg(all(feature = "test-plaintext", debug_assertions))]
fn plaintext() -> Result<Box<dyn ChannelKind>> {
    Ok(Box::new(Plaintext))
}

#[cfg(not(all(feature = "test-plaintext", debug_assertions)))]
fn plaintext() -> Result<Box<dyn ChannelKind>> {
    bail!("the plaintext channel is for tests only: this build refuses it")
}

/// TEST ONLY: frames are the JSON as UTF-8, no handshake, no encryption. Never in a release
/// build (see the module docs).
#[cfg(all(feature = "test-plaintext", debug_assertions))]
pub struct Plaintext;

#[cfg(all(feature = "test-plaintext", debug_assertions))]
impl ChannelKind for Plaintext {
    fn start(&self) -> Result<Box<dyn Channel>> {
        Ok(Box::new(PlaintextChannel))
    }

    fn name(&self) -> &'static str {
        "plaintext-test"
    }
}

#[cfg(all(feature = "test-plaintext", debug_assertions))]
struct PlaintextChannel;

#[cfg(all(feature = "test-plaintext", debug_assertions))]
impl Channel for PlaintextChannel {
    fn open(&mut self, frame: &[u8]) -> Result<Opened> {
        Ok(Opened::Message(String::from_utf8(frame.to_vec())?))
    }

    fn seal(&mut self, text: &str) -> Result<Vec<u8>> {
        Ok(text.as_bytes().to_vec())
    }

    fn ready(&self) -> bool {
        true
    }

    /// The test channel's one device (no pairing exists without Task 6).
    fn device(&self) -> Option<kaava_ipc::PhoneDevice> {
        Some(kaava_ipc::PhoneDevice { id: TEST_DEVICE_ID.into(), name: TEST_DEVICE_NAME.into() })
    }
}

/// TEST ONLY: the plaintext channel's device.
#[cfg(all(feature = "test-plaintext", debug_assertions))]
pub const TEST_DEVICE_ID: &str = "plaintext-test";
#[cfg(all(feature = "test-plaintext", debug_assertions))]
pub const TEST_DEVICE_NAME: &str = "Test phone";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_channel_refuses_every_connection_until_task_6() {
        assert!(by_name("noise").unwrap().start().is_err());
        assert!(by_name("plain").is_err());
    }

    #[test]
    fn plaintext_exists_only_in_a_test_build() {
        // This crate's own tests build with `test-plaintext` and debug assertions.
        assert_eq!(PLAINTEXT_BUILT, cfg!(debug_assertions));
        assert_eq!(by_name("plaintext-test").is_ok(), PLAINTEXT_BUILT);
    }
}
