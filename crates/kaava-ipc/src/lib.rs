//! Everything a client needs to reach the Kaava supervisor: wire messages, the
//! output frame codec, the endpoint file, and the supervisor launcher.
pub mod messages;

pub use messages::{ClientMsg, Program, ServerMsg, SessionId, SessionInfo};
