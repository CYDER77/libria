use libria_application::ports::InferenceError;
use libria_domain::{Message, Reason, Role};
use minijinja::syntax::SyntaxConfig;
use minijinja::{Environment, Error, ErrorKind, Value, context};
use serde::Deserialize;

use crate::errors::failure;
use crate::folder::TOKENIZER_CONFIG;

/// The name the template is known by in its environment.
const NAME: &str = "chat";

/// The model's chat template: the Jinja code, shipped with the model, that
/// lays out a conversation the way the model was trained to read it.
///
/// Templates are written for Python's Jinja, as Hugging Face's
/// transformers runs them; minijinja runs them here, set up the same way:
/// a line that only holds a block tag leaves no blank line, Python's string
/// and dict methods work, and `raise_exception` refuses a conversation.
pub(crate) struct ChatTemplate {
    environment: Environment<'static>,
    bos_token: Option<String>,
    eos_token: Option<String>,
    obeys_thinking: bool,
    writes_reasoning: bool,
}

/// How a conversation is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rendering {
    /// Whether the model may think before it answers, for the templates
    /// that can tell it not to.
    pub(crate) thinking: bool,
    /// Whether the template is given the reasoning of earlier replies: some
    /// have the model read it again, most leave it out.
    pub(crate) with_reasoning: bool,
}

impl ChatTemplate {
    /// The template of a model, from the text of its `tokenizer_config.json`
    /// and of its `chat_template.jinja` when it has one, which takes
    /// precedence, as in transformers.
    ///
    /// Returns [`Reason::NoChatTemplate`] when the model has
    /// none, and [`Reason::UnsupportedChatTemplate`] when it does
    /// not compile or fails on a one-message conversation: a model the
    /// engine cannot chat with is refused when it loads rather than at the
    /// first message.
    pub(crate) fn from_files(
        tokenizer_config: &str,
        template_file: Option<String>,
    ) -> Result<Self, InferenceError> {
        let config: TokenizerConfig = serde_json::from_str(tokenizer_config)
            .map_err(|error| failure(&format!("{TOKENIZER_CONFIG} cannot be read"), error))?;
        let source = template_file
            .or_else(|| config.chat_template.and_then(TemplateField::into_default))
            .ok_or(Reason::NoChatTemplate)?;
        Self::from_source(
            source,
            config.bos_token.map(SpecialToken::into_text),
            config.eos_token.map(SpecialToken::into_text),
        )
    }

    /// The template whose Jinja code is `source`, writing `bos_token` and
    /// `eos_token` where it asks for them. Returns
    /// [`Reason::UnsupportedChatTemplate`] when it does not compile
    /// or fails on a one-message conversation.
    pub(crate) fn from_source(
        source: String,
        bos_token: Option<String>,
        eos_token: Option<String>,
    ) -> Result<Self, InferenceError> {
        let writes_reasoning = libria_domain::ChatTemplate::new(source.as_str()).writes_reasoning();
        let mut template = Self {
            environment: environment(source)?,
            bos_token,
            eos_token,
            obeys_thinking: false,
            writes_reasoning,
        };
        let sample = Message::new(Role::User, "Hello")
            .map_err(|error| failure("the sample conversation cannot be written", error))?;
        // Nothing says whether a template reads `enable_thinking`: what it
        // writes tells.
        let write = |thinking| template.render_with(std::slice::from_ref(&sample), false, thinking);
        let as_usual = write(None)?;
        let thinking = write(Some(true)).unwrap_or(as_usual);
        let not_thinking = write(Some(false));
        template.obeys_thinking = not_thinking.is_ok_and(|text| text != thinking);
        Ok(template)
    }

    /// Whether the template can tell the model not to think.
    pub(crate) fn obeys_thinking(&self) -> bool {
        self.obeys_thinking
    }

    /// Whether the template is one of a model that thinks.
    pub(crate) fn writes_reasoning(&self) -> bool {
        self.writes_reasoning
    }

    /// The text of the tokenizer's end token, such as `<|im_end|>`, when
    /// its settings name one.
    pub(crate) fn eos_token(&self) -> Option<&str> {
        self.eos_token.as_deref()
    }

    /// The prompt the model reads for `messages`: laid out by the template
    /// and ending where the assistant's reply begins. A conversation the
    /// template refuses is [`Reason::UnsupportedChatTemplate`].
    pub(crate) fn render(
        &self,
        messages: &[Message],
        rendering: Rendering,
    ) -> Result<String, InferenceError> {
        let thinking = self.obeys_thinking.then_some(rendering.thinking);
        self.render_with(messages, rendering.with_reasoning, thinking)
    }

    /// The same, `thinking` being `None` to say nothing of it to the
    /// template.
    fn render_with(
        &self,
        messages: &[Message],
        with_reasoning: bool,
        thinking: Option<bool>,
    ) -> Result<String, InferenceError> {
        let messages: Vec<Value> = messages
            .iter()
            .map(|message| template_message(message, with_reasoning))
            .collect();
        // Defined only when there is something to say: templates ask
        // whether it is.
        let options = thinking.map(|enable_thinking| context! { enable_thinking });
        self.environment
            .get_template(NAME)
            .and_then(|template| {
                template.render(context! {
                    messages,
                    add_generation_prompt => true,
                    bos_token => self.bos_token.as_deref(),
                    eos_token => self.eos_token.as_deref(),
                    ..options.unwrap_or_else(|| context! {}),
                })
            })
            .map_err(refused)
    }
}

/// A message as templates read it. The reasoning is a field of its own,
/// there only when there is one to read.
fn template_message(message: &Message, with_reasoning: bool) -> Value {
    let role = role_name(message.role());
    let content = message.text();
    match message.reasoning().filter(|_| with_reasoning) {
        Some(reasoning_content) => context! { role, content, reasoning_content },
        None => context! { role, content },
    }
}

/// An environment that runs `source` as Python's Jinja does in
/// transformers.
fn environment(source: String) -> Result<Environment<'static>, InferenceError> {
    let mut environment = Environment::new();
    let syntax = SyntaxConfig::builder()
        .trim_blocks(true)
        .lstrip_blocks(true)
        .build()
        .map_err(refused)?;
    environment.set_syntax(syntax);
    environment.set_unknown_method_callback(minijinja_contrib::pycompat::unknown_method_callback);
    environment.add_function("raise_exception", raise_exception);
    environment
        .add_template_owned(NAME, source)
        .map_err(refused)?;
    Ok(environment)
}

/// The function templates call to refuse a conversation they cannot lay
/// out, such as two user messages in a row.
fn raise_exception(message: String) -> Result<Value, Error> {
    Err(Error::new(ErrorKind::InvalidOperation, message))
}

/// The template cannot be applied. The port's error carries no text, so
/// minijinja's explanation, with the line it failed on, goes to the log.
fn refused(error: Error) -> InferenceError {
    tracing::warn!("the model's chat template cannot be applied: {error:#}");
    Reason::UnsupportedChatTemplate.into()
}

/// The role names that chat templates expect. Every template uses these
/// same names (it is the layout around them that differs), so naming them
/// here does not tie the code to any model.
fn role_name(role: Role) -> &'static str {
    match role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
    }
}

/// The part of `tokenizer_config.json` that the template uses.
#[derive(Deserialize)]
struct TokenizerConfig {
    #[serde(default)]
    chat_template: Option<TemplateField>,
    #[serde(default)]
    bos_token: Option<SpecialToken>,
    #[serde(default)]
    eos_token: Option<SpecialToken>,
}

/// One template, or several named ones (tool use, retrieval...), of which
/// a chat uses the one named `default`.
#[derive(Deserialize)]
#[serde(untagged)]
enum TemplateField {
    One(String),
    Named(Vec<NamedTemplate>),
}

#[derive(Deserialize)]
struct NamedTemplate {
    name: String,
    template: String,
}

impl TemplateField {
    fn into_default(self) -> Option<String> {
        match self {
            Self::One(template) => Some(template),
            Self::Named(templates) => templates
                .into_iter()
                .find(|named| named.name == "default")
                .map(|named| named.template),
        }
    }
}

/// A special token, written as its text or as the tokenizer's description
/// of it, which holds its text as `content`.
#[derive(Deserialize)]
#[serde(untagged)]
enum SpecialToken {
    Text(String),
    Described { content: String },
}

impl SpecialToken {
    fn into_text(self) -> String {
        match self {
            Self::Text(text) | Self::Described { content: text } => text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Qwen2.5's own template, from its `tokenizer_config.json`.
    const QWEN2_5: &str = include_str!("testdata/qwen2.5-chat-template.jinja");

    /// A template that writes each message as `role: content`.
    const PLAIN: &str = "{% for m in messages %}{{ m.role }}: {{ m.content }}\n{% endfor %}";

    const AS_USUAL: Rendering = Rendering {
        thinking: true,
        with_reasoning: true,
    };

    fn message(role: Role, text: &str) -> Message {
        Message::new(role, text).unwrap()
    }

    /// A `tokenizer_config.json` holding `template` and no special token.
    fn config_with(template: &str) -> String {
        serde_json::json!({ "chat_template": template }).to_string()
    }

    fn template(source: &str) -> Result<ChatTemplate, InferenceError> {
        ChatTemplate::from_files(&config_with(source), None)
    }

    #[test]
    fn qwen2_5_s_template_lays_out_a_conversation_as_the_model_was_trained() {
        let messages = [
            message(Role::System, "Tu réponds en français."),
            message(Role::User, "Bonjour"),
            message(Role::Assistant, "Bonjour !"),
            message(Role::User, "Ça va ?"),
        ];

        assert_eq!(
            template(QWEN2_5)
                .unwrap()
                .render(&messages, AS_USUAL)
                .unwrap(),
            "<|im_start|>system\nTu réponds en français.<|im_end|>\n\
             <|im_start|>user\nBonjour<|im_end|>\n\
             <|im_start|>assistant\nBonjour !<|im_end|>\n\
             <|im_start|>user\nÇa va ?<|im_end|>\n\
             <|im_start|>assistant\n"
        );
    }

    #[test]
    fn qwen2_5_s_template_adds_its_own_system_prompt_when_there_is_none() {
        let rendered = template(QWEN2_5)
            .unwrap()
            .render(&[message(Role::User, "Hi")], AS_USUAL)
            .unwrap();

        assert!(
            rendered.starts_with("<|im_start|>system\nYou are Qwen"),
            "{rendered:?}"
        );
    }

    #[test]
    fn a_line_holding_only_a_block_tag_leaves_no_blank_line_as_in_transformers() {
        // Hugging Face's transformers renders templates with `trim_blocks`
        // and `lstrip_blocks` on: models were trained on that layout.
        let source = "{% for m in messages %}\n    {% if true %}\n[{{ m.content }}]\n    {% endif %}\n{% endfor %}";

        assert_eq!(
            template(source)
                .unwrap()
                .render(&[message(Role::User, "a")], AS_USUAL)
                .unwrap(),
            "[a]\n"
        );
    }

    #[test]
    fn the_python_methods_and_filters_templates_use_are_available() {
        let source = "{{ messages[0].content.strip() | tojson }}{{ {'a': 1}.get('a') }}";

        assert_eq!(
            template(source)
                .unwrap()
                .render(&[message(Role::User, "  hi  ")], AS_USUAL)
                .unwrap(),
            "\"hi\"1"
        );
    }

    #[test]
    fn the_special_tokens_are_given_to_the_template_as_text() {
        let config = serde_json::json!({
            "chat_template": "{{ bos_token }}{{ messages[0].content }}{{ eos_token }}",
            "bos_token": { "__type": "AddedToken", "content": "<s>" },
            "eos_token": "</s>",
        })
        .to_string();
        let template = ChatTemplate::from_files(&config, None).unwrap();

        assert_eq!(
            template
                .render(&[message(Role::User, "hi")], AS_USUAL)
                .unwrap(),
            "<s>hi</s>"
        );
        assert_eq!(template.eos_token(), Some("</s>"));
    }

    #[test]
    fn a_template_of_its_own_file_takes_precedence() {
        let template =
            ChatTemplate::from_files(&config_with("ignored"), Some(PLAIN.to_owned())).unwrap();

        assert_eq!(
            template
                .render(&[message(Role::User, "hi")], AS_USUAL)
                .unwrap(),
            "user: hi\n"
        );
    }

    #[test]
    fn of_several_named_templates_the_default_one_is_used() {
        let config = serde_json::json!({
            "chat_template": [
                { "name": "tool_use", "template": "tools" },
                { "name": "default", "template": PLAIN },
            ],
        })
        .to_string();

        assert_eq!(
            ChatTemplate::from_files(&config, None)
                .unwrap()
                .render(&[message(Role::User, "hi")], AS_USUAL)
                .unwrap(),
            "user: hi\n"
        );
    }

    #[test]
    fn a_model_without_a_template_is_reported_as_such() {
        assert!(matches!(
            ChatTemplate::from_files("{}", None),
            Err(InferenceError::Unusable {
                reason: Reason::NoChatTemplate,
                ..
            })
        ));
    }

    #[test]
    fn a_template_that_does_not_compile_is_unsupported() {
        assert!(matches!(
            template("{% for m in messages %}"),
            Err(InferenceError::Unusable {
                reason: Reason::UnsupportedChatTemplate,
                ..
            })
        ));
    }

    #[test]
    fn a_template_that_fails_on_a_simple_conversation_is_refused_when_loaded() {
        let source = "{{ raise_exception('Only tools conversations are supported') }}";

        assert!(matches!(
            template(source),
            Err(InferenceError::Unusable {
                reason: Reason::UnsupportedChatTemplate,
                ..
            })
        ));
    }

    #[test]
    fn a_conversation_the_template_refuses_is_unsupported() {
        let source =
            "{% if messages | length > 1 %}{{ raise_exception('one message only') }}{% endif %}ok";
        let template = template(source).unwrap();

        assert_eq!(
            template.render(
                &[message(Role::User, "a"), message(Role::User, "b")],
                AS_USUAL
            ),
            Err(Reason::UnsupportedChatTemplate.into())
        );
    }

    #[test]
    fn a_tokenizer_config_that_is_not_json_is_an_engine_failure() {
        assert!(matches!(
            ChatTemplate::from_files("<html>", None),
            Err(InferenceError::EngineFailure(text)) if text.contains("tokenizer_config.json")
        ));
    }
}
