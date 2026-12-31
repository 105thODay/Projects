//! The networking library for the Networked AR Renderer.
//!
//! An application (a game, an ATAK plugin) links this crate and nothing below it. The crate
//! holds no socket and reads no clock: the caller feeds it what was heard and the time, and
//! sends what it hands back. A runtime that owns the socket and the send clock will sit on top.
//!
//!   api       the HICD's calls, indications and refusal codes, as Rust types. An interface
//!             for review: nothing implements `Calls` yet.
//!   session   L5: leader, admission, the retained set, catch-up and readiness (Network Layer
//!             ICD 8.6, 8.7, 9), with split readiness. It answers the join, admit, leave, close,
//!             place and delete calls with the HICD's refusal codes and raises indications;
//!             `ar_device` issues the calls.
//!   ledger    the NET-002 rolling ledger and its admission rules (Network Layer ICD 7).
//!             Moved unchanged from `ar_device`.

pub mod api;
pub mod ledger;
pub mod session;
