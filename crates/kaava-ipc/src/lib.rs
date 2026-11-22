//! Everything a client needs to reach the Kaava supervisor: wire messages, the
//! output frame codec, the endpoint file, and the supervisor launcher.
pub mod frame;
pub mod messages;

pub use frame::{decode_output, encode_output};
pub use messages::{ClientMsg, Program, ServerMsg, SessionId, SessionInfo};
