//! Finding dialogue in book text and asking a language model who speaks it. Pure functions:
//! the model only ever returns labels, so it cannot change a word of the book.

mod attribution;
mod delivery;
mod pieces;
mod quotes;
mod roster;

pub use attribution::{
    Attribution, CharacterNote, KnownCharacter, Reply, Window, parse_reply, reply_schema, resolve,
    speaker_name, system_prompt, user_prompt, windows,
};
pub use delivery::Delivery;
pub use pieces::{Piece, voiced_pieces};
pub use quotes::{Quote, find_quotes, tagged_speaker};
pub use roster::{Member, Roster, Speaker};
