//! Chats: thread windows, the composer input, queued sends, live turns, streams and attachments.

pub mod agents;
pub mod attach;
pub mod connection;
pub mod input;
pub mod items;
pub mod live;
pub mod mention;
pub mod mode;
pub mod note_buffer;
pub mod note_editor;
pub mod pane;
pub(crate) mod pictures;
pub mod queue;
pub mod reveal;
pub mod shells;
pub mod side;
pub mod slash;
pub mod splash;
pub mod stream;
pub(crate) mod text_pos;
pub(crate) mod thumbs;
pub mod window;
pub mod work;

mod composer;
pub(crate) use composer::SlashRowsKey;
pub use composer::{BYPASS_OFF_CUE, CACHE_RESET_CUE, NO_BYPASS_CUE, SentHistory};
