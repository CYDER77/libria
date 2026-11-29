//! What the user can do with the app, one function per use case. Each takes
//! the ports it needs as `&mut dyn` arguments, so the caller decides which
//! adapter (or fake) runs behind them.

mod load_model;
mod send_message;

pub use load_model::load_model;
pub use send_message::send_message;
