//! Offline local assistant for AISO.
//!
//! A deterministic command parser with intent classification and
//! evidence-backed answers. There is no LLM in the loop, and the assistant
//! never executes anything: it reads recorded state and explains it. Commands
//! that would change the system return instructions instead of acting.
//!
//! An optional LLM adapter can be added later as a separate plugin, but the
//! core must keep working without it.

pub mod parser;
pub mod responder;

pub use parser::{Intent, parse};
pub use responder::{ActionHistoryEntry, Assistant, AssistantContext, AssistantResponse, explain};
