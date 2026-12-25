//! Text model: piece table ([`buffer`], with its piece list in [`tree`] and its add buffer in
//! [`addbuf`]), undo history across a save ([`rebase`]) and visual row segmentation ([`rows`]), right-to-left text in reading order ([`bidi`]).

mod addbuf;
pub mod bidi;
pub mod buffer;
pub mod rebase;
pub mod rows;
mod tree;

pub use buffer::{Batch, Buf, Piece, Swap, TextBuf};
pub use rebase::{History, Rebased};
