//! What the model reads to write a reply: the conversation, laid out by its
//! chat template, then what it already wrote of the reply it goes on with.

use libria_application::ports::InferenceError;
use libria_domain::{Message, Role};

use crate::chat_template::{ChatTemplate, Rendering};
use crate::reasoning::{OPEN, ReplyStart};

/// A prompt, and where the model is at its end.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Prompt {
    pub(crate) text: String,
    pub(crate) start: ReplyStart,
}

impl Prompt {
    /// The prompt for the reply that follows `messages`, or for the rest of
    /// the last one when it is a reply.
    pub(crate) fn new(
        template: &ChatTemplate,
        messages: &[Message],
        rendering: Rendering,
    ) -> Result<Self, InferenceError> {
        match messages.split_last() {
            Some((cut, earlier)) if cut.role() == Role::Assistant => {
                Self::going_on(template, earlier, cut, rendering)
            }
            _ => {
                let text = template.render(messages, rendering)?;
                let start = if opens_reasoning(&text) {
                    ReplyStart::Reasoning
                } else {
                    ReplyStart::Unknown
                };
                Ok(Self { text, start })
            }
        }
    }

    /// The prompt for the rest of `cut`: a template closes every message
    /// it lays out, so this one is written after it, as the model wrote it.
    fn going_on(
        template: &ChatTemplate,
        earlier: &[Message],
        cut: &Message,
        rendering: Rendering,
    ) -> Result<Self, InferenceError> {
        let reasoning = cut.reasoning().unwrap_or_default();
        // Told not to think, some templates write that the reasoning is
        // over: this one is not.
        let rendering = Rendering {
            thinking: rendering.thinking || !reasoning.is_empty(),
            ..rendering
        };
        let mut text = template.render(earlier, rendering)?;
        let format = template.reasoning_format();
        let opened = opens_reasoning(&text);
        if !opened && !reasoning.is_empty() {
            text.push_str(&format.opened());
        }
        text.push_str(reasoning);
        if cut.text().is_empty() {
            return Ok(Self {
                text,
                start: ReplyStart::CutReasoning,
            });
        }
        if opened || !reasoning.is_empty() {
            text.push_str(&format.closed());
        } else {
            text.push_str(format.answers_at_once());
        }
        text.push_str(cut.text());
        Ok(Self {
            text,
            start: ReplyStart::Answer,
        })
    }
}

/// Whether the prompt ends where a reasoning starts.
fn opens_reasoning(prompt: &str) -> bool {
    prompt.trim_end().ends_with(OPEN)
}

#[cfg(test)]
mod tests {
    use libria_domain::{Interruption, ReasoningEffort, Reply, Timestamp};

    use super::*;

    const R1: &str = include_str!("testdata/deepseek-r1-distill-chat-template.jinja");
    const QWEN3: &str = include_str!("testdata/qwen3-chat-template.jinja");
    const QWEN2_5: &str = include_str!("testdata/qwen2.5-chat-template.jinja");

    const MUSE_GLIMMER: &str = include_str!("testdata/muse-glimmer-chat-template.jinja");

    /// Thinking, with the reasoning of the earlier replies.
    const ALL: Rendering = Rendering {
        thinking: true,
        effort: ReasoningEffort::Low,
        with_reasoning: true,
        now: Timestamp::from_unix_millis(0),
    };

    fn template(source: &str) -> ChatTemplate {
        ChatTemplate::from_source(source.to_owned(), None, None).unwrap()
    }

    fn user(text: &str) -> Message {
        Message::new(Role::User, text).unwrap()
    }

    fn reply(reasoning: &str, answer: &str) -> Message {
        let reply = Reply {
            reasoning: reasoning.to_owned(),
            answer: answer.to_owned(),
        };
        Message::reply(reply, Some(Interruption::MaxTokens(8))).unwrap()
    }

    /// The end of the prompt for `messages`, after the last question, and
    /// where the model is.
    fn end_of_prompt(
        source: &str,
        messages: &[Message],
        rendering: Rendering,
    ) -> (String, ReplyStart) {
        let prompt = Prompt::new(&template(source), messages, rendering).unwrap();
        let (_, end) = prompt.text.rsplit_once("Spain?").unwrap();
        (end.to_owned(), prompt.start)
    }

    #[test]
    fn a_template_may_open_the_reasoning_itself() {
        assert_eq!(
            end_of_prompt(R1, &[user("Spain?")], ALL),
            ("<｜Assistant｜><think>\n".to_owned(), ReplyStart::Reasoning)
        );
        assert_eq!(
            end_of_prompt(QWEN3, &[user("Spain?")], ALL),
            (
                "<|im_end|>\n<|im_start|>assistant\n".to_owned(),
                ReplyStart::Unknown
            )
        );
    }

    #[test]
    fn told_not_to_think_qwen3_reads_a_reasoning_already_over() {
        let at_once = Rendering {
            thinking: false,
            ..ALL
        };

        assert_eq!(
            end_of_prompt(QWEN3, &[user("Spain?")], at_once),
            (
                "<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n".to_owned(),
                ReplyStart::Unknown
            )
        );
        assert!(template(QWEN3).obeys_thinking());
        assert!(!template(R1).obeys_thinking());
        assert!(!template(QWEN2_5).obeys_thinking());
    }

    #[test]
    fn a_reply_cut_in_its_reasoning_goes_on_there() {
        let messages = [user("Spain?"), reply("The capital", "")];

        assert_eq!(
            end_of_prompt(R1, &messages, ALL),
            (
                "<｜Assistant｜><think>\nThe capital".to_owned(),
                ReplyStart::CutReasoning
            )
        );
        // This model opens its reasoning itself; and thinking turned off
        // since must not close the one it goes on with.
        for thinking in [true, false] {
            let rendering = Rendering { thinking, ..ALL };
            assert_eq!(
                end_of_prompt(QWEN3, &messages, rendering),
                (
                    "<|im_end|>\n<|im_start|>assistant\n<think>\nThe capital".to_owned(),
                    ReplyStart::CutReasoning
                )
            );
        }
    }

    #[test]
    fn a_reply_cut_in_its_answer_goes_on_there() {
        let messages = [user("Spain?"), reply("Easy.", "Mad")];

        assert_eq!(
            end_of_prompt(R1, &messages, ALL),
            (
                "<｜Assistant｜><think>\nEasy.\n</think>\n\nMad".to_owned(),
                ReplyStart::Answer
            )
        );
        assert_eq!(
            end_of_prompt(QWEN2_5, &[user("Spain?"), reply("", "Mad")], ALL),
            (
                "<|im_end|>\n<|im_start|>assistant\nMad".to_owned(),
                ReplyStart::Answer
            )
        );
        // A model that had not thought, though its prompt opens the marks.
        assert_eq!(
            end_of_prompt(R1, &[user("Spain?"), reply("", "Mad")], ALL).0,
            "<｜Assistant｜><think>\n\n</think>\n\nMad"
        );
    }

    #[test]
    fn a_reply_of_muse_goes_on_in_the_message_it_was_cut_in() {
        let end = |messages: &[Message]| end_of_prompt(MUSE_GLIMMER, messages, ALL);

        assert_eq!(
            end(&[user("Spain?"), reply("The capital", "")]),
            (
                "<|eot|><|start|>assistant to=self<|message|>The capital".to_owned(),
                ReplyStart::CutReasoning
            )
        );
        assert_eq!(
            end(&[user("Spain?"), reply("Easy.", "Mad")]),
            (
                "<|eot|><|start|>assistant to=self<|message|>Easy.<|eom|>\
                 <|start|>assistant to=user<|message|>Mad"
                    .to_owned(),
                ReplyStart::Answer
            )
        );
        assert_eq!(
            end(&[user("Spain?"), reply("", "Mad")]).0,
            "<|eot|><|start|>assistant to=user<|message|>Mad"
        );
    }

    #[test]
    fn an_earlier_reasoning_is_read_again_only_by_a_template_that_wants_it() {
        let messages = [user("France?"), reply("Easy.", "Paris"), user("Spain?")];
        let reads = |source: &str, rendering: Rendering| {
            let prompt = Prompt::new(&template(source), &messages, rendering).unwrap();
            assert!(prompt.text.contains("Paris"));
            prompt.text.contains("Easy.")
        };
        let wants_it = "{% for m in messages %}{% if m.reasoning_content %}\
                        ({{ m.reasoning_content }}){% endif %}{{ m.content }}{% endfor %}";
        let answers_alone = Rendering {
            with_reasoning: false,
            ..ALL
        };

        assert!(!reads(R1, ALL));
        assert!(!reads(QWEN3, ALL));
        assert!(!reads(QWEN2_5, ALL));
        assert!(reads(wants_it, ALL));
        assert!(!reads(wants_it, answers_alone));
    }
}
