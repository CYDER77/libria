//! The contract of [`EngineDescription`]: what any description of an
//! engine must say, whatever the engine. Each function is one rule; it
//! takes a fresh description and the format its engine runs, and fails
//! loudly when the rule is broken. Run them all with
//! [`engine_description_contract!`].
//!
//! [`engine_description_contract!`]: crate::engine_description_contract

// This module is test code that ships in the library, behind the
// `test-support` feature, so that other crates can run it. Clippy only
// treats `#[test]` functions as tests; here too, failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use libria_domain::{ChatTemplate, ModelFormat};

use crate::ports::EngineDescription;

/// Writes one `#[test]` per rule of the [`EngineDescription`] contract,
/// each run on a fresh description made by `$new_description`, a function
/// or closure that takes no argument, of an engine that runs models in
/// `$format`. Invoke it in a test module of the crate that implements the
/// port:
///
/// ```ignore
/// mod contract {
///     libria_application::engine_description_contract!(
///         MyDescription::new,
///         libria_domain::ModelFormat::Gguf
///     );
/// }
/// ```
// The rules are listed by name and each one calls the function of the same
// name in this module: every new rule must be added to this list.
#[macro_export]
macro_rules! engine_description_contract {
    ($new_description:expr, $format:expr) => {
        $crate::engine_description_contract!(@rules $new_description, $format;
            the_abilities_are_those_of_the_engine_s_format,
            the_abilities_name_the_engine,
            no_architecture_is_both_a_chat_model_s_and_not,
            the_engine_reads_some_tensor_type,
            a_chatml_template_is_accepted,
            a_template_that_refuses_every_conversation_is_refused,
        );
    };
    (@rules $new_description:expr, $format:expr; $($rule:ident),+ $(,)?) => {
        $(
            #[test]
            fn $rule() {
                $crate::contract::engine_description::$rule(&($new_description)(), $format);
            }
        )+
    };
}

/// Qwen2.5's chat template, ChatML, which both llama.cpp's built-in
/// formats and any Jinja engine apply, without its tool calls.
const CHATML: &str = "{%- if messages[0]['role'] == 'system' %}\
{{- '<|im_start|>system\\n' + messages[0]['content'] + '<|im_end|>\\n' }}\
{%- else %}{{- '<|im_start|>system\\nYou are a helpful assistant.<|im_end|>\\n' }}{%- endif %}\
{%- for message in messages %}\
{%- if not (message.role == 'system' and loop.first) %}\
{{- '<|im_start|>' + message.role + '\\n' + message.content + '<|im_end|>' + '\\n' }}\
{%- endif %}{%- endfor %}\
{%- if add_generation_prompt %}{{- '<|im_start|>assistant\\n' }}{%- endif %}";

/// The engine's abilities say the format it runs.
pub fn the_abilities_are_those_of_the_engine_s_format(
    description: &dyn EngineDescription,
    format: ModelFormat,
) {
    assert_eq!(description.abilities().format, format);
}

/// The abilities name the engine, for the reports that list them.
pub fn the_abilities_name_the_engine(description: &dyn EngineDescription, _: ModelFormat) {
    assert!(!description.abilities().engine.trim().is_empty());
}

/// An architecture is either one of a chat model or one of a model that
/// does not chat, never both.
pub fn no_architecture_is_both_a_chat_model_s_and_not(
    description: &dyn EngineDescription,
    _: ModelFormat,
) {
    let abilities = description.abilities();
    assert!(!abilities.chat_architectures.is_empty());
    for architecture in &abilities.not_chat_architectures {
        assert!(
            !abilities.chat_architectures.contains(architecture),
            "{architecture} is listed both as a chat model's and not"
        );
    }
}

/// An engine reads weights of some type: an empty list would refuse every
/// model whose types are known.
pub fn the_engine_reads_some_tensor_type(description: &dyn EngineDescription, _: ModelFormat) {
    assert!(!description.abilities().tensor_types.is_empty());
}

/// ChatML, the layout of the Qwen models, is one every engine applies.
pub fn a_chatml_template_is_accepted(description: &dyn EngineDescription, _: ModelFormat) {
    let template = ChatTemplate::new(CHATML).with_special_tokens(None, Some("<|im_end|>"));

    assert_eq!(description.accepts_chat_template(&template), Some(true));
}

/// A template that lays out no conversation and refuses every one cannot
/// be applied.
pub fn a_template_that_refuses_every_conversation_is_refused(
    description: &dyn EngineDescription,
    _: ModelFormat,
) {
    let template =
        ChatTemplate::new("{{ raise_exception('This template refuses every conversation.') }}");

    assert_eq!(description.accepts_chat_template(&template), Some(false));
}
