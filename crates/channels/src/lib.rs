//! Communication channels for `get-hired` (Telegram primary + Mock for tests).

pub mod digest;
pub mod mock;
pub mod telegram;

pub use digest::{format_digest_messages, DigestItem};
pub use mock::MockChannel;
pub use telegram::TelegramChannel;
