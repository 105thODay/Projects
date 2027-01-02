//! The networking library for the Networked AR Renderer.
//!
//! An application (a game, an ATAK plugin) links this crate and nothing below it. The crate
//! holds no socket and reads no clock: the caller feeds it what was heard and the time, and
//! sends what it hands back. `ar_device` is one such caller; a runtime that owns the socket
//! and the send thread for any application is still to come.
//!
//!   api        the HICD's calls, indications and refusal codes, as Rust types. An interface
//!              for review: `Session` and `Transport` answer most of it by inherent methods,
//!              and nothing implements the `Calls` trait yet.
//!   transport  L4: one device's whole protocol (Network Layer ICD 3, 7, 8.1 to 8.5). Urgent
//!              frames in three copies, the event store and resend, gap detection, frame
//!              filing, the schedules, and the ledger, with the session on top.
//!   session    L5: leader, admission, the retained set, catch-up and split readiness (ICD
//!              8.6, 8.7, 9); the lobby, `start_match`, admission by policy, and the cell
//!              session's vote and self-close (ICD 15, HICD 4.11 to 4.13).
//!   ledger     the NET-002 rolling ledger and its admission rules (ICD 7).
//!
//! What an application reads each frame, all by draining into its own hands:
//!
//!   `Transport::take_deliveries`  each input once and each member's newest pose
//!   `Transport::take_indications` what changed: the roster, readiness, markers, what this
//!                                 device may do (`api::Capabilities`), the outcome of a
//!                                 request, why a join waits
//!   `Transport::take_diagnostics` why something was refused, deferred or timed out
//!
//! And what it may ask at any time: `Session::capabilities` (what this device may do),
//! `Session::authority` (who holds the writer's office, and how fresh the evidence is),
//! `Session::seats` (who can still join), `Session::lobby_status` (who hears whom),
//! `Transport::pacing` (what the next admission costs) and `Transport::usage` (what is
//! held and what was discarded). Every queue has a limit in `api`.
//!
//! A call that is refused changes nothing. A request that is accepted has not succeeded:
//! success is a committed revision, reported by `on_request_outcome` or
//! `on_roster_changed`, never a device's own belief that it is the writer.
//!
//! When something is refused, deferred or times out, the library says why: drain
//! `Transport::take_diagnostics` and log it. Each `api::Diagnostic` gives the numbers and
//! names the setting to change. `TransportConfig::review` checks a configuration before
//! anything is sent, and `Session::succession_fault` explains a voting session that will
//! not start.

pub mod api;
mod delivery;
pub mod ledger;
pub mod session;
pub mod transport;
