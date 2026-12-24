use std::cell::RefCell;
use std::rc::Rc;

use libria_domain::{ContextUse, ReplyPart};

use crate::ApplicationError;
use crate::ports::ReplyListener;

/// A reply listener that remembers what it heard. Clones share what they
/// heard: a test keeps one clone and hands the other over with a message.
#[derive(Debug, Clone, Default)]
pub struct FakeReplyListener {
    // `Rc` lets the clones share one record and `RefCell` lets each of them
    // write to it: the listener handed over must write while the test's
    // clone exists. Tests run on one thread, so no lock is needed.
    heard: Rc<RefCell<Heard>>,
}

#[derive(Debug, Default)]
struct Heard {
    reasoning: Vec<String>,
    chunks: Vec<String>,
    contexts: Vec<ContextUse>,
    end: Option<Result<(), ApplicationError>>,
}

impl FakeReplyListener {
    /// Every piece of the reasoning heard, oldest first.
    pub fn reasoning(&self) -> Vec<String> {
        self.heard.borrow().reasoning.clone()
    }

    /// Every piece of the answer heard, oldest first.
    pub fn chunks(&self) -> Vec<String> {
        self.heard.borrow().chunks.clone()
    }

    /// Every use of the context window heard, oldest first.
    pub fn contexts(&self) -> Vec<ContextUse> {
        self.heard.borrow().contexts.clone()
    }

    /// How the request ended, or `None` while it has not.
    pub fn end(&self) -> Option<Result<(), ApplicationError>> {
        self.heard.borrow().end.clone()
    }
}

impl ReplyListener for FakeReplyListener {
    fn on_chunk(&mut self, part: ReplyPart, chunk: &str) {
        let mut heard = self.heard.borrow_mut();
        let chunks = match part {
            ReplyPart::Reasoning => &mut heard.reasoning,
            ReplyPart::Answer => &mut heard.chunks,
        };
        chunks.push(chunk.to_owned());
    }

    fn on_context(&mut self, context: ContextUse) {
        self.heard.borrow_mut().contexts.push(context);
    }

    fn on_end(self, outcome: Result<(), ApplicationError>) {
        self.heard.borrow_mut().end = Some(outcome);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_listener_has_heard_nothing() {
        let listener = FakeReplyListener::default();

        assert!(listener.chunks().is_empty());
        assert_eq!(listener.end(), None);
    }

    #[test]
    fn what_the_listener_handed_over_hears_its_clone_can_read() {
        let kept = FakeReplyListener::default();
        let mut handed_over = kept.clone();

        handed_over.on_chunk(ReplyPart::Reasoning, "Hmm");
        handed_over.on_chunk(ReplyPart::Answer, "Hel");
        handed_over.on_chunk(ReplyPart::Answer, "lo");
        handed_over.on_end(Err(ApplicationError::EmptyReply));

        assert_eq!(kept.reasoning(), ["Hmm"]);
        assert_eq!(kept.chunks(), ["Hel", "lo"]);
        assert_eq!(kept.end(), Some(Err(ApplicationError::EmptyReply)));
    }
}
