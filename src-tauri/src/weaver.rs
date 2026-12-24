//! Plan 11: Weaver writes a whole text from a spoken request, with the
//! conversation on screen when there is one. `prompt` builds the request,
//! `reply` reads the answer as it streams.

pub mod engine;
pub mod journal;
pub mod place;
pub mod prompt;
pub mod reply;
pub mod shell;
