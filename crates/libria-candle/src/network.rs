use std::fmt;

use candle_core::{Device, Result, Tensor};

/// How many tokens of a conversation a model reads at a time. The memory
/// that takes grows with the size of the block times the length of the
/// conversation. Measured in F16 with Qwen2.5-0.5B on 2,048 tokens: 175
/// tokens a second by 512, 170 by 256, 148 by 128 and 141 all at once.
pub(crate) const READ_BLOCK: usize = 256;

/// A network that writes text, with what it keeps of the conversation it
/// has read: what the engine asks of every family of models.
pub(crate) trait Network: fmt::Debug + Send {
    /// The score of each token of the vocabulary to come after `tokens`, one
    /// row of them, the first at `position` in the conversation: after those
    /// it has read already, which it remembers.
    fn next_token_scores(&mut self, tokens: &Tensor, position: usize) -> Result<Tensor>;

    /// Forgets the conversation, which frees the memory it took.
    fn forget(&mut self);
}

/// A model in memory, ready to write.
#[derive(Debug)]
pub(crate) struct Model {
    network: Box<dyn Network>,
}

impl Model {
    /// The model that `network` runs.
    pub(crate) fn new(network: impl Network + 'static) -> Self {
        Self {
            network: Box::new(network),
        }
    }

    /// The model's score for each token of its vocabulary to come after
    /// `input`, whose first token sits at `position`, after the tokens it
    /// read before. It keeps what it read of `input` for the next call.
    ///
    /// A long `input` is read in blocks of [`READ_BLOCK`] tokens.
    pub(crate) fn next_token_scores(
        &mut self,
        input: &[u32],
        position: usize,
        device: &Device,
    ) -> Result<Tensor> {
        let mut scores = None;
        let places = (position..).step_by(READ_BLOCK);
        for (block, position) in input.chunks(READ_BLOCK).zip(places) {
            let block = Tensor::new(block, device)?.unsqueeze(0)?;
            scores = Some(self.network.next_token_scores(&block, position)?);
        }
        scores.ok_or_else(|| candle_core::Error::Msg("nothing to read".to_owned()))
    }

    /// Forgets the tokens read so far, which frees the memory it kept them
    /// in (its key-value cache).
    pub(crate) fn forget(&mut self) {
        self.network.forget();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// A network that only notes the blocks it is given: their length and
    /// where they start.
    #[derive(Debug, Default)]
    struct Notes(Arc<Mutex<Vec<(usize, usize)>>>);

    impl Network for Notes {
        fn next_token_scores(&mut self, tokens: &Tensor, position: usize) -> Result<Tensor> {
            self.0.lock().unwrap().push((tokens.dim(1)?, position));
            tokens.flatten_all()
        }

        fn forget(&mut self) {
            self.0.lock().unwrap().clear();
        }
    }

    #[test]
    fn a_long_conversation_is_read_in_blocks_each_after_the_one_before() {
        let notes = Notes::default();
        let read = Arc::clone(&notes.0);
        let mut model = Model::new(notes);
        let tokens: Vec<u32> = (0..600).collect();

        let scores = model.next_token_scores(&tokens, 10, &Device::Cpu).unwrap();

        assert_eq!(*read.lock().unwrap(), [(256, 10), (256, 266), (88, 522)]);
        // Those that follow the last block.
        assert_eq!(scores.dims(), [88]);
    }

    #[test]
    fn nothing_to_read_is_an_error() {
        let mut model = Model::new(Notes::default());

        assert!(model.next_token_scores(&[], 0, &Device::Cpu).is_err());
    }
}
