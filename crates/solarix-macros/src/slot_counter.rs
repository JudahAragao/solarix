//! Deterministic depth-first slot identifier counter.
//!
//! Slot identifiers are assigned by the shared codegen traversal in
//! `codegen.rs`; this module documents the contract and stays available for
//! future split emitters. Both client and SSR passes reset per `rsx!`
//! invocation and produce the same marker sequence.

#![allow(dead_code)]

#[derive(Debug, Default)]
pub(crate) struct SlotCounter {
    next: usize,
}

impl SlotCounter {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn next(&mut self) -> usize {
        let value = self.next;
        self.next += 1;
        value
    }
}
