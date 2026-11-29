//! Communication channels for `get-hired` (Telegram primary + Mock for tests).

pub mod approval_card;
pub mod digest;
pub mod mock;
pub mod telegram;

pub use approval_card::{
    format_application_approval_card, format_captcha_alert, format_draft_approval_card,
    format_question_prompt, format_reply_alert,
};
pub use digest::{
    format_digest_messages, format_digest_with_status, DigestItem, OutreachStatusSummary,
};
pub use mock::MockChannel;
pub use telegram::TelegramChannel;
