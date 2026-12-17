/// A model's chat template: the Jinja code, shipped with the model, that
/// lays out a conversation the way the model was trained to read it, with
/// the special tokens it may write around the turns.
///
/// It is only text here: whether an engine can apply it is the engine's to
/// say, since each one runs templates its own way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatTemplate {
    source: String,
    bos_token: Option<String>,
    eos_token: Option<String>,
}

impl ChatTemplate {
    /// The template whose Jinja code is `source`, with no special token
    /// known.
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            bos_token: None,
            eos_token: None,
        }
    }

    /// The same template, knowing the text of the tokens that begin and
    /// end a sequence (`<|begin_of_text|>`, `<|im_end|>`...), which
    /// templates may write.
    pub fn with_special_tokens(mut self, bos_token: Option<&str>, eos_token: Option<&str>) -> Self {
        self.bos_token = bos_token.map(str::to_owned);
        self.eos_token = eos_token.map(str::to_owned);
        self
    }

    /// The template's Jinja code.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The token that begins a sequence, when known.
    pub fn bos_token(&self) -> Option<&str> {
        self.bos_token.as_deref()
    }

    /// The token that ends a sequence, when known.
    pub fn eos_token(&self) -> Option<&str> {
        self.eos_token.as_deref()
    }

    /// Whether the model reasons before it answers, as its template shows:
    /// a template that lays out a reasoning writes its markers or reads
    /// the settings that turn it on and off.
    ///
    /// A guess from the text, since no field says it: it looks for
    /// `<think>` (Qwen, DeepSeek), the words `enable_thinking`,
    /// `reasoning_content` and `reasoning_effort` (gpt-oss), and
    /// `thinking` (Inkling 2's `<|content_thinking|>`), in any case.
    pub fn writes_reasoning(&self) -> bool {
        let source = self.source.to_ascii_lowercase();
        REASONING_MARKS.iter().any(|mark| source.contains(mark))
    }
}

/// What a template that lays out a reasoning writes or reads, lower-cased.
/// "thinking" covers "enable_thinking" too.
const REASONING_MARKS: [&str; 4] = [
    "<think>",
    "thinking",
    "reasoning_content",
    "reasoning_effort",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_keeps_its_source_and_its_special_tokens() {
        let template = ChatTemplate::new("{{ bos_token }}{{ messages[0].content }}")
            .with_special_tokens(Some("<s>"), Some("</s>"));

        assert_eq!(
            template.source(),
            "{{ bos_token }}{{ messages[0].content }}"
        );
        assert_eq!(template.bos_token(), Some("<s>"));
        assert_eq!(template.eos_token(), Some("</s>"));
        assert_eq!(ChatTemplate::new("x").bos_token(), None);
    }

    #[test]
    fn a_template_that_lays_out_a_reasoning_is_a_reasoning_model_s() {
        let reasoning = [
            "{{- '<|im_start|>assistant\\n<think>\\n' }}",
            "{%- if enable_thinking is defined and enable_thinking is false %}",
            "{%- set reasoning_content = message.reasoning_content %}",
            "Reasoning: {{ reasoning_effort }}",
            "{{- '<|content_thinking|>' }}",
            "<THINK>",
        ];

        for source in reasoning {
            assert!(ChatTemplate::new(source).writes_reasoning(), "{source}");
        }
    }

    #[test]
    fn a_plain_chat_template_is_no_reasoning_model_s() {
        let template = ChatTemplate::new(
            "{% for message in messages %}{{'<|im_start|>' + message['role'] + '\\n' \
             + message['content'] + '<|im_end|>' + '\\n'}}{% endfor %}\
             {% if add_generation_prompt %}{{ '<|im_start|>assistant\\n' }}{% endif %}",
        );

        assert!(!template.writes_reasoning());
    }
}
