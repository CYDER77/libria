use libria_domain::{ContextUse, ReplyPart};

use crate::ApplicationError;

/// The port through which a reply reaches whoever asked for it: it hears
/// each piece of the reply as soon as the model writes it, then how the
/// request ended. The desktop app forwards both to the window that sent
/// the message.
///
/// A listener is given with one message and only ever hears about the
/// reply to that message. It hears the end exactly once: `on_end` takes the
/// listener by value, so nothing can reach it afterwards.
pub trait ReplyListener {
    /// The next piece of the reply, and the part it belongs to: the model's
    /// reasoning, if it thinks, then its answer.
    fn on_chunk(&mut self, part: ReplyPart, chunk: &str);

    /// How much of the context window the conversation takes: told before the
    /// reply is written, then once it is, as the next message will find it.
    /// Not told when the engine cannot count.
    fn on_context(&mut self, context: ContextUse);

    /// How the request ended. `Ok` when the reply was recorded, finished,
    /// cut by a limit or stopped (the message says which), and when the
    /// request was cancelled before the model started; otherwise the reason
    /// it failed.
    fn on_end(self, outcome: Result<(), ApplicationError>);
}
