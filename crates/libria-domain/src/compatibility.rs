use crate::{
    Access, Candidate, CandidateForm, ConversationMemory, HeaderFacts, MemoryFit, MissingFact,
    ModelFormat, Quality, Reason, Verdict, Warning, estimate_memory_fit,
};

/// What the engine of one format can run, as plain data its adapter
/// gives: what [`judge`] compares a model's facts with. Another build of
/// an engine, or another engine for the same format, gives its own.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineAbilities {
    /// The format of the models it runs.
    pub format: ModelFormat,
    /// Its name and version, for reports: "llama.cpp b13368
    /// (llama-server)".
    pub engine: String,
    /// The architectures of the chat models it runs, as the models name
    /// them (`general.architecture` in GGUF, `model_type` in safetensors).
    pub chat_architectures: Vec<String>,
    /// The architectures it knows that are no chat models.
    pub not_chat_architectures: Vec<String>,
    /// The classes of network it runs its architectures as, as a safetensors
    /// model names its own (`architectures`: "Qwen2ForCausalLM"). One
    /// architecture has several: another may score texts instead of writing
    /// them. Empty for an engine of a format that names none.
    pub network_classes: Vec<String>,
    /// The types of numbers it reads in weights, as the format names them
    /// ("Q4_K", "BF16", "F8_E4M3"...).
    pub tensor_types: Vec<String>,
    /// The numbers that stand for these types in GGUF files, which do not
    /// name them. Empty for an engine of another format.
    pub tensor_type_numbers: Vec<u32>,
    /// The methods of compressed safetensors weights it reads, as a
    /// model's `quantization_config` names them (`quant_method`).
    pub quantization_methods: Vec<String>,
    /// The bytes each number of the weights takes once loaded, for an engine
    /// that converts them all to one type; `None` for one that keeps them as
    /// they are stored.
    pub loaded_number_bytes: Option<u64>,
    /// The same for the architectures it converts to another type than the
    /// rest, because their numbers outgrow it.
    pub loaded_number_bytes_of: Vec<(String, u64)>,
}

impl EngineAbilities {
    /// Why the engine cannot chat with a model of `architecture`, in its
    /// format, or `None` when it can.
    pub fn refusal_of(&self, architecture: &str) -> Option<Reason> {
        let named = |list: &[String]| list.iter().any(|name| name == architecture);
        if named(&self.chat_architectures) {
            None
        } else if named(&self.not_chat_architectures) {
            Some(Reason::NotChatModel(architecture.to_owned()))
        } else {
            Some(Reason::UnknownArchitecture(architecture.to_owned()))
        }
    }

    /// The memory the weights of a model take once this engine has loaded
    /// them, in bytes, when they take `stored_bytes` on disk and hold
    /// `weight_count` numbers: candle turns the 4 bytes of an F32 number into
    /// the 2 of an F16 one, save for the architectures that outgrow it. When either the count or what the engine makes of
    /// a number is not known, what they take on disk.
    pub fn loaded_weights_bytes(
        &self,
        stored_bytes: u64,
        weight_count: Option<u64>,
        architecture: Option<&str>,
    ) -> u64 {
        let of_its_own = self
            .loaded_number_bytes_of
            .iter()
            .find(|(name, _)| architecture == Some(name.as_str()))
            .map(|(_, number_bytes)| *number_bytes);
        match (weight_count, of_its_own.or(self.loaded_number_bytes)) {
            (Some(count), Some(number_bytes)) => count.saturating_mul(number_bytes),
            _ => stored_bytes,
        }
    }

    /// Whether it runs networks of `class`, as far as it tells.
    fn runs_class(&self, class: &str) -> bool {
        self.network_classes.is_empty() || self.network_classes.iter().any(|name| name == class)
    }
}

impl ModelFacts {
    /// The memory its weights take once `engine` has loaded them.
    fn loaded_weights_bytes(&self, engine: &EngineAbilities) -> u64 {
        engine.loaded_weights_bytes(
            self.candidate.weights_bytes(),
            self.weight_count,
            self.architecture.as_deref(),
        )
    }
}

/// What is known of a model's chat template, once the engine that would
/// run it has tried it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateFact {
    /// Nothing is known of it.
    Unknown,
    /// The model has none.
    Absent,
    /// The engine cannot apply it.
    Refused,
    /// The engine can apply it; `reasoning` says whether it lays out a
    /// reasoning before the answer (see
    /// [`ChatTemplate::writes_reasoning`](crate::ChatTemplate::writes_reasoning)).
    Accepted {
        /// Whether the model reasons before it answers.
        reasoning: bool,
    },
}

/// What is known of one candidate before it is run: its files, what the
/// catalogue or its own header says of it, and the machine's memory. A
/// fact set to `None` (or [`TemplateFact::Unknown`]) is not known.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFacts {
    /// The model, as its files tell it.
    pub candidate: Candidate,
    /// Its architecture, as the model names it.
    pub architecture: Option<String>,
    /// The class of its network, as a safetensors model names it. Not checked
    /// when it is not known: few models leave it out.
    pub network_class: Option<String>,
    /// Its chat template, as the engine judged it.
    pub chat_template: TemplateFact,
    /// The types of numbers its weights hold. Not known for a GGUF model
    /// until its header is read: its name's quantization then stands for
    /// them (see [`Quantization::is_known_to`]).
    pub tensor_types: Option<Vec<String>>,
    /// How much of the model's precision its weights keep, as its header
    /// measures it. Not known until then: what its name says stands for it
    /// ([`Candidate::quality`]).
    pub quality: Option<Quality>,
    /// The method its safetensors weights are compressed by, if they are.
    pub quantization_method: Option<String>,
    /// How many numbers its weights hold. When not known, they are taken to
    /// need in memory what they take on disk.
    pub weight_count: Option<u64>,
    /// Whether the user may download it, its repository being gated or not.
    pub access: Access,
    /// What a conversation takes in memory beside its weights.
    pub conversation: ConversationMemory,
    /// The whole memory of the machine that would run it, in bytes: a model
    /// larger than that never runs there. When not known, its size is not
    /// checked.
    pub total_memory: Option<u64>,
    /// The memory the machine has to spare now, in bytes. It changes with
    /// the programs that run, so a lack of it is only a warning.
    pub available_memory: Option<u64>,
}

/// Whether LibrIA can run the model `facts` describe with `engine`, the
/// engine of its format.
///
/// The checks run in the order of [`Reason`](crate::Reason)'s variants,
/// and the first a known fact fails gives the verdict. A check whose fact
/// is not known is passed over: when no other fails, the model is not
/// judged. A model of another format than the engine's is one whose
/// architecture the engine does not know.
pub fn judge(facts: &ModelFacts, engine: &EngineAbilities) -> Verdict {
    const CHECKS: [Check; 7] = [
        files,
        architecture,
        quantization_method,
        tensor_types,
        chat_template,
        access,
        memory,
    ];
    let mut missing = Vec::new();
    for check in CHECKS {
        match check(facts, engine) {
            Outcome::Passes => {}
            Outcome::Fails(reason) => return Verdict::Unusable(reason),
            Outcome::NotKnown(fact) => missing.push(fact),
        }
    }
    if !missing.is_empty() {
        return Verdict::NotJudged(missing);
    }
    let warnings = warnings(facts, engine);
    if warnings.is_empty() {
        Verdict::Usable
    } else {
        Verdict::UsableWithWarnings(warnings)
    }
}

/// The verdict of [`judge`] once the header of the model's file is read:
/// `header`, of a file of `file_bytes` bytes. What the header says replaces
/// what the catalogue said, which reads one file of each repository, perhaps
/// another. The rest of `facts` stands, the chat template included: it is
/// the header's, as the engine judged it.
///
/// A model whose files alone tell it cannot be run (a companion, a model
/// without all its files) is refused for that, without looking at the
/// header. Of a split model, `header` is the first part's, of `file_bytes`
/// bytes: the others' only tell of their weights
/// ([`HeaderFacts::part_refusal`]).
pub fn judge_header(
    facts: &ModelFacts,
    header: &HeaderFacts,
    file_bytes: u64,
    engine: &EngineAbilities,
) -> Verdict {
    if let Outcome::Fails(reason) = files(facts, engine) {
        return Verdict::Unusable(reason);
    }
    if let Some(reason) = header.refusal(engine, file_bytes) {
        return Verdict::Unusable(reason);
    }
    let read = ModelFacts {
        architecture: header.architecture.clone(),
        // The header gives their numbers, which `refusal` checked.
        tensor_types: Some(Vec::new()),
        quality: header.layer_weights.quality(),
        conversation: header.conversation,
        ..facts.clone()
    };
    judge(&read, engine)
}

/// One check of [`judge`], on one or two facts.
type Check = fn(&ModelFacts, &EngineAbilities) -> Outcome;

/// What a check found.
enum Outcome {
    Passes,
    Fails(Reason),
    NotKnown(MissingFact),
}

/// Whether the candidate's files make a whole model.
fn files(facts: &ModelFacts, _: &EngineAbilities) -> Outcome {
    match facts.candidate.form() {
        CandidateForm::Model => Outcome::Passes,
        CandidateForm::Companion => Outcome::Fails(Reason::CompanionFile),
        CandidateForm::Incomplete => Outcome::Fails(Reason::MissingFiles(
            facts.candidate.missing_file().map(str::to_owned),
        )),
    }
}

/// Whether the engine runs the model's architecture as a chat model, and
/// its class of network when the model names one. A model wrapped in another,
/// as those that see images are, goes by the architecture of the whole: the
/// engine does not reach the text model inside.
fn architecture(facts: &ModelFacts, engine: &EngineAbilities) -> Outcome {
    let Some(architecture) = &facts.architecture else {
        return Outcome::NotKnown(MissingFact::Architecture);
    };
    // An engine of another format knows none of the model's architectures.
    let refusal = if facts.candidate.format() == engine.format {
        engine.refusal_of(architecture)
    } else {
        Some(Reason::UnknownArchitecture(architecture.clone()))
    };
    let other_class = || {
        let class = facts.network_class.as_ref()?;
        (!engine.runs_class(class)).then(|| Reason::UnknownArchitecture(class.clone()))
    };
    refusal
        .or_else(other_class)
        .map_or(Outcome::Passes, Outcome::Fails)
}

/// Whether the engine reads the safetensors weights' compression.
fn quantization_method(facts: &ModelFacts, engine: &EngineAbilities) -> Outcome {
    match &facts.quantization_method {
        Some(method) if !engine.quantization_methods.contains(method) => {
            Outcome::Fails(Reason::UnsupportedQuantization(method.clone()))
        }
        _ => Outcome::Passes,
    }
}

/// Whether the engine knows every type of number of the weights. When they
/// are not known, a GGUF file's quantization stands for them if the engine
/// knows it; safetensors weights pass, being of a few plain types.
fn tensor_types(facts: &ModelFacts, engine: &EngineAbilities) -> Outcome {
    let Some(tensor_types) = &facts.tensor_types else {
        let named_right = facts
            .candidate
            .quantization()
            .is_some_and(|quantization| quantization.is_known_to(&engine.tensor_types));
        return if named_right || facts.candidate.format() == ModelFormat::Safetensors {
            Outcome::Passes
        } else {
            Outcome::NotKnown(MissingFact::TensorTypes)
        };
    };
    let unknown = tensor_types
        .iter()
        .find(|tensor_type| !engine.tensor_types.contains(tensor_type));
    match unknown {
        Some(tensor_type) => Outcome::Fails(Reason::UnknownTensorType(tensor_type.clone())),
        None => Outcome::Passes,
    }
}

/// Whether the engine can lay out a conversation for the model.
fn chat_template(facts: &ModelFacts, _: &EngineAbilities) -> Outcome {
    match facts.chat_template {
        TemplateFact::Unknown => Outcome::NotKnown(MissingFact::ChatTemplate),
        TemplateFact::Absent => Outcome::Fails(Reason::NoChatTemplate),
        TemplateFact::Refused => Outcome::Fails(Reason::UnsupportedChatTemplate),
        TemplateFact::Accepted { .. } => Outcome::Passes,
    }
}

/// Whether the user may download the model.
fn access(facts: &ModelFacts, _: &EngineAbilities) -> Outcome {
    match facts.access {
        Access::Granted => Outcome::Passes,
        Access::NotChecked => Outcome::NotKnown(MissingFact::Access),
        Access::Refused(refusal) => Outcome::Fails(Reason::AccessRefused(refusal)),
    }
}

/// Whether the model fits in the machine's whole memory, when known, with
/// the shortest conversation worth loading it for.
fn memory(facts: &ModelFacts, engine: &EngineAbilities) -> Outcome {
    let weights = facts.loaded_weights_bytes(engine);
    let shortage = facts
        .total_memory
        .and_then(|total| facts.conversation.shortage(weights, total));
    match shortage {
        Some(shortage) => Outcome::Fails(Reason::TooLarge(Some(shortage))),
        None => Outcome::Passes,
    }
}

/// How the model fits in the memory to spare, when known.
fn memory_fit(facts: &ModelFacts, engine: &EngineAbilities) -> Option<MemoryFit> {
    let available = facts.available_memory?;
    Some(estimate_memory_fit(
        facts.loaded_weights_bytes(engine),
        &facts.conversation,
        available,
        facts.total_memory.unwrap_or(available),
    ))
}

/// What the user should know before running the model, which passed
/// every check.
fn warnings(facts: &ModelFacts, engine: &EngineAbilities) -> Vec<Warning> {
    let quality = facts.quality.or_else(|| facts.candidate.quality());
    let reasoning = matches!(
        facts.chat_template,
        TemplateFact::Accepted { reasoning: true }
    );
    let tight = memory_fit(facts, engine).is_some_and(|fit| fit != MemoryFit::Fits);
    [
        (
            quality == Some(Quality::VeryCoarse),
            Warning::VeryCoarseQuantization,
        ),
        (
            quality == Some(Quality::Coarse),
            Warning::CoarseQuantization,
        ),
        (reasoning, Warning::ReasoningModel),
        (tight, Warning::TightMemory),
    ]
    .into_iter()
    .filter_map(|(applies, warning)| applies.then_some(warning))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AccessRefusal, ChatTemplate, MemoryShortage, ModelFile, Sha256, WeightsSize};

    const GIB: u64 = 1024 * 1024 * 1024;

    fn file(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap()
    }

    /// The candidate of a repository holding only `name`.
    fn candidate(name: &str, size_bytes: u64) -> Candidate {
        Candidate::in_repository(&[file(name, size_bytes)]).remove(0)
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    fn llama() -> EngineAbilities {
        EngineAbilities {
            format: ModelFormat::Gguf,
            engine: "llama.cpp".to_owned(),
            chat_architectures: strings(&["qwen2", "llama", "qwen35"]),
            not_chat_architectures: strings(&["bert", "clip"]),
            network_classes: Vec::new(),
            tensor_types: strings(&["F16", "Q4_K", "Q6_K", "IQ1_S"]),
            tensor_type_numbers: Vec::new(),
            quantization_methods: Vec::new(),
            loaded_number_bytes: None,
            loaded_number_bytes_of: Vec::new(),
        }
    }

    fn candle() -> EngineAbilities {
        EngineAbilities {
            format: ModelFormat::Safetensors,
            engine: "candle".to_owned(),
            chat_architectures: strings(&["qwen2"]),
            not_chat_architectures: Vec::new(),
            network_classes: strings(&["Qwen2ForCausalLM"]),
            tensor_types: strings(&["BF16", "F16", "F32"]),
            tensor_type_numbers: Vec::new(),
            quantization_methods: Vec::new(),
            loaded_number_bytes: Some(2),
            loaded_number_bytes_of: Vec::new(),
        }
    }

    /// A usable 4 GiB Qwen2.5 GGUF file, on a machine with 16 GiB.
    fn qwen() -> ModelFacts {
        ModelFacts {
            candidate: candidate("qwen2.5-7b-instruct-q4_k_m.gguf", 4 * GIB),
            architecture: Some("qwen2".to_owned()),
            network_class: None,
            chat_template: TemplateFact::Accepted { reasoning: false },
            tensor_types: None,
            quality: None,
            quantization_method: None,
            weight_count: None,
            access: Access::Granted,
            conversation: ConversationMemory::default(),
            total_memory: Some(16 * GIB),
            available_memory: Some(16 * GIB),
        }
    }

    /// A usable Qwen2.5 safetensors model.
    fn qwen_safetensors() -> ModelFacts {
        let files = [
            file("config.json", 600),
            file("model.safetensors", GIB),
            file("tokenizer.json", 7_000_000),
            file("tokenizer_config.json", 7_000),
        ];
        ModelFacts {
            candidate: Candidate::in_repository(&files).remove(0),
            network_class: Some("Qwen2ForCausalLM".to_owned()),
            tensor_types: Some(strings(&["BF16"])),
            ..qwen()
        }
    }

    #[test]
    fn a_model_whose_every_fact_passes_is_usable() {
        assert_eq!(judge(&qwen(), &llama()), Verdict::Usable);
        assert_eq!(judge(&qwen_safetensors(), &candle()), Verdict::Usable);
    }

    #[test]
    fn a_companion_file_or_a_split_model_without_all_its_parts_is_unusable() {
        let projector = ModelFacts {
            candidate: candidate("mmproj-F16.gguf", GIB),
            ..qwen()
        };
        let part = ModelFacts {
            candidate: candidate("qwen-Q4_K_M-00001-of-00002.gguf", GIB),
            ..qwen()
        };

        assert_eq!(
            judge(&projector, &llama()),
            Verdict::Unusable(Reason::CompanionFile)
        );
        assert_eq!(
            judge(&part, &llama()),
            Verdict::Unusable(Reason::MissingFiles(None))
        );
    }

    #[test]
    fn a_split_model_is_judged_by_the_size_of_all_its_parts() {
        let split = |second_part: u64| {
            let files = [
                file("qwen-Q4_K_M-00001-of-00002.gguf", GIB),
                file("qwen-Q4_K_M-00002-of-00002.gguf", second_part),
            ];
            ModelFacts {
                candidate: Candidate::in_repository(&files).remove(0),
                ..qwen()
            }
        };

        assert_eq!(judge(&split(4 * GIB), &llama()), Verdict::Usable);
        assert_eq!(
            judge(&split(16 * GIB), &llama()),
            Verdict::Unusable(Reason::TooLarge(Some(MemoryShortage {
                needed_bytes: 17 * GIB,
                available_bytes: 16 * GIB,
            })))
        );
    }

    #[test]
    fn safetensors_weights_lacking_a_file_the_engine_reads_are_unusable() {
        let files = [file("config.json", 600), file("model.safetensors", GIB)];
        let incomplete = ModelFacts {
            candidate: Candidate::in_repository(&files).remove(0),
            ..qwen_safetensors()
        };
        assert_eq!(incomplete.candidate.form(), CandidateForm::Incomplete);

        assert_eq!(
            judge(&incomplete, &candle()),
            Verdict::Unusable(Reason::MissingFiles(Some("tokenizer.json".to_owned())))
        );
    }

    #[test]
    fn an_architecture_the_engine_knows_as_no_chat_model_s_is_unusable() {
        let embedding = ModelFacts {
            architecture: Some("bert".to_owned()),
            ..qwen()
        };

        assert_eq!(
            judge(&embedding, &llama()),
            Verdict::Unusable(Reason::NotChatModel("bert".to_owned()))
        );
    }

    #[test]
    fn an_architecture_the_engine_does_not_know_is_unusable() {
        let lfm3 = ModelFacts {
            architecture: Some("lfm3".to_owned()),
            ..qwen()
        };

        assert_eq!(
            judge(&lfm3, &llama()),
            Verdict::Unusable(Reason::UnknownArchitecture("lfm3".to_owned()))
        );
    }

    #[test]
    fn a_model_of_another_format_than_the_engine_s_is_of_an_architecture_it_does_not_know() {
        assert_eq!(
            judge(&qwen(), &candle()),
            Verdict::Unusable(Reason::UnknownArchitecture("qwen2".to_owned()))
        );
    }

    #[test]
    fn safetensors_weights_compressed_by_a_method_the_engine_does_not_read_are_unusable() {
        let fp8 = ModelFacts {
            quantization_method: Some("fp8".to_owned()),
            ..qwen_safetensors()
        };
        let reads_fp8 = EngineAbilities {
            quantization_methods: strings(&["fp8"]),
            ..candle()
        };

        assert_eq!(
            judge(&fp8, &candle()),
            Verdict::Unusable(Reason::UnsupportedQuantization("fp8".to_owned()))
        );
        assert_eq!(judge(&fp8, &reads_fp8), Verdict::Usable);
    }

    #[test]
    fn a_network_of_another_class_than_the_engine_runs_is_unusable() {
        // Of an architecture it runs, but made to score answers.
        let reward_model = ModelFacts {
            network_class: Some("Qwen2ForRewardModel".to_owned()),
            ..qwen_safetensors()
        };
        let unnamed = ModelFacts {
            network_class: None,
            ..qwen_safetensors()
        };

        assert_eq!(
            judge(&reward_model, &candle()),
            Verdict::Unusable(Reason::UnknownArchitecture(
                "Qwen2ForRewardModel".to_owned()
            ))
        );
        assert_eq!(judge(&unnamed, &candle()), Verdict::Usable);
    }

    #[test]
    fn an_architecture_the_engine_does_not_know_is_told_before_its_class() {
        // A model that sees images, around a text model of a known one.
        let wrapper = ModelFacts {
            architecture: Some("llava".to_owned()),
            network_class: Some("LlavaForConditionalGeneration".to_owned()),
            ..qwen_safetensors()
        };

        assert_eq!(
            judge(&wrapper, &candle()),
            Verdict::Unusable(Reason::UnknownArchitecture("llava".to_owned()))
        );
    }

    /// The safetensors model of [`qwen_safetensors`], whose file of 1 GiB
    /// holds `count` numbers, on a machine with `memory` bytes.
    fn holding(count: u64, memory: u64) -> ModelFacts {
        ModelFacts {
            weight_count: Some(count),
            total_memory: Some(memory),
            available_memory: Some(memory),
            ..qwen_safetensors()
        }
    }

    #[test]
    fn weights_the_engine_converts_need_the_memory_they_take_once_loaded() {
        // Stored in F32, 1 GiB; loaded in F16, half of it.
        let f32_weights = holding(GIB / 4, GIB - 1);
        let kept_as_stored = EngineAbilities {
            loaded_number_bytes: None,
            ..candle()
        };
        let shortage = |needed_bytes: u64, available_bytes: u64| {
            Verdict::Unusable(Reason::TooLarge(Some(MemoryShortage {
                needed_bytes,
                available_bytes,
            })))
        };

        assert_eq!(
            judge(&f32_weights, &candle()),
            Verdict::UsableWithWarnings(vec![Warning::TightMemory])
        );
        assert_eq!(judge(&f32_weights, &kept_as_stored), shortage(GIB, GIB - 1));
        assert_eq!(
            judge(&holding(GIB / 4, GIB / 2 - 1), &candle()),
            shortage(GIB / 2, GIB / 2 - 1)
        );
        assert_eq!(
            judge(&holding(GIB / 4, 2 * GIB), &candle()),
            Verdict::Usable
        );
    }

    #[test]
    fn an_architecture_whose_numbers_outgrow_the_usual_type_needs_more_memory() {
        let wide = EngineAbilities {
            loaded_number_bytes_of: vec![("qwen2".to_owned(), 4)],
            ..candle()
        };
        let model = holding(GIB / 4, 4 * GIB);
        let too_small = holding(GIB / 4, GIB - 1);

        assert_eq!(judge(&model, &wide), Verdict::Usable);
        assert_eq!(
            judge(&too_small, &wide),
            Verdict::Unusable(Reason::TooLarge(Some(MemoryShortage {
                needed_bytes: GIB,
                available_bytes: GIB - 1,
            })))
        );
        // Any other takes what the engine usually needs.
        assert_eq!(wide.loaded_weights_bytes(GIB, Some(GIB / 4), None), GIB / 2);
    }

    #[test]
    fn weights_holding_a_type_the_engine_does_not_know_are_unusable() {
        let f8 = ModelFacts {
            tensor_types: Some(strings(&["BF16", "F8_E5M2", "I64"])),
            ..qwen_safetensors()
        };

        assert_eq!(
            judge(&f8, &candle()),
            Verdict::Unusable(Reason::UnknownTensorType("F8_E5M2".to_owned()))
        );
    }

    #[test]
    fn tensor_types_not_known_are_not_checked() {
        let unread = ModelFacts {
            tensor_types: None,
            ..qwen()
        };

        assert_eq!(judge(&unread, &llama()), Verdict::Usable);
    }

    #[test]
    fn a_model_without_a_chat_template_or_with_one_the_engine_refuses_is_unusable() {
        let base = ModelFacts {
            chat_template: TemplateFact::Absent,
            ..qwen()
        };
        let refused = ModelFacts {
            chat_template: TemplateFact::Refused,
            ..qwen()
        };

        assert_eq!(
            judge(&base, &llama()),
            Verdict::Unusable(Reason::NoChatTemplate)
        );
        assert_eq!(
            judge(&refused, &llama()),
            Verdict::Unusable(Reason::UnsupportedChatTemplate)
        );
    }

    #[test]
    fn a_model_the_user_may_not_download_is_unusable_for_the_catalogue_s_reason() {
        for refusal in [
            AccessRefusal::NoToken,
            AccessRefusal::TokenRefused,
            AccessRefusal::TermsNotAccepted,
        ] {
            let refused = ModelFacts {
                access: Access::Refused(refusal),
                ..qwen()
            };

            assert_eq!(
                judge(&refused, &llama()),
                Verdict::Unusable(Reason::AccessRefused(refusal))
            );
        }
    }

    #[test]
    fn a_model_whose_access_was_not_checked_is_not_judged() {
        let not_checked = ModelFacts {
            access: Access::NotChecked,
            ..qwen()
        };

        assert_eq!(
            judge(&not_checked, &llama()),
            Verdict::NotJudged(vec![MissingFact::Access])
        );
    }

    #[test]
    fn a_model_larger_than_the_machine_s_whole_memory_is_unusable() {
        let large = ModelFacts {
            total_memory: Some(3 * GIB),
            available_memory: Some(2 * GIB),
            ..qwen()
        };
        let unknown_memory = ModelFacts {
            total_memory: None,
            available_memory: None,
            ..qwen()
        };

        assert_eq!(
            judge(&large, &llama()),
            Verdict::Unusable(Reason::TooLarge(Some(MemoryShortage {
                needed_bytes: large.candidate.weights_bytes(),
                available_bytes: large.total_memory.unwrap(),
            })))
        );
        assert_eq!(judge(&unknown_memory, &llama()), Verdict::Usable);
    }

    #[test]
    fn a_model_larger_than_the_memory_free_now_only_comes_with_a_warning() {
        // Closing other programs may be all it takes.
        let busy_machine = ModelFacts {
            available_memory: Some(GIB),
            ..qwen()
        };

        assert_eq!(
            judge(&busy_machine, &llama()),
            Verdict::UsableWithWarnings(vec![Warning::TightMemory])
        );
    }

    #[test]
    fn a_gguf_file_whose_name_tells_no_type_the_engine_reads_is_not_judged() {
        for name in [
            "qwen2.5-7b-instruct.gguf",
            "Qwen3.8-Flash-Next-Gyro-TQ3_0.gguf",
        ] {
            let unnamed = ModelFacts {
                candidate: candidate(name, 4 * GIB),
                ..qwen()
            };
            let read = ModelFacts {
                tensor_types: Some(strings(&["Q4_K"])),
                ..unnamed.clone()
            };

            assert_eq!(
                judge(&unnamed, &llama()),
                Verdict::NotJudged(vec![MissingFact::TensorTypes]),
                "{name}"
            );
            assert_eq!(judge(&read, &llama()), Verdict::Usable, "{name}");
        }
    }

    /// What the header of [`qwen`]'s file says.
    fn qwen_header() -> HeaderFacts {
        HeaderFacts {
            form: CandidateForm::Model,
            architecture: Some("qwen2".to_owned()),
            holds_layers: true,
            tensor_types: vec![12],
            layer_weights: WeightsSize::default(),
            least_file_bytes: 1_000,
            conversation: ConversationMemory::default(),
            recommended_sampling: Vec::new(),
            chat_template: None,
        }
    }

    /// The verdict on `facts` once the header of their file says `header`.
    fn once_read(facts: &ModelFacts, header: HeaderFacts) -> Verdict {
        let engine = EngineAbilities {
            tensor_type_numbers: vec![12],
            ..llama()
        };
        let header = HeaderFacts {
            chat_template: Some(ChatTemplate::new("{{ messages }}")),
            ..header
        };
        judge_header(facts, &header, facts.candidate.weights_bytes(), &engine)
    }

    #[test]
    fn a_header_tells_what_was_not_known() {
        let unknown = ModelFacts {
            candidate: candidate("some-model.gguf", 4 * GIB),
            architecture: None,
            ..qwen()
        };

        assert_eq!(once_read(&unknown, qwen_header()), Verdict::Usable);
    }

    #[test]
    fn a_header_that_speaks_against_the_model_is_believed_over_the_catalogue() {
        let exotic = HeaderFacts {
            tensor_types: vec![12, 142],
            ..qwen_header()
        };
        let projector = HeaderFacts {
            form: CandidateForm::Companion,
            ..qwen_header()
        };

        assert_eq!(
            once_read(&qwen(), exotic),
            Verdict::Unusable(Reason::UnknownTensorType("142".to_owned()))
        );
        assert_eq!(
            once_read(&qwen(), projector),
            Verdict::Unusable(Reason::CompanionFile)
        );
    }

    #[test]
    fn a_header_is_believed_over_an_architecture_the_catalogue_mistook() {
        // The hub reads one file of the repository, which may be another.
        let mistaken = ModelFacts {
            architecture: Some("strata-ple".to_owned()),
            ..qwen()
        };

        assert_eq!(once_read(&mistaken, qwen_header()), Verdict::Usable);
    }

    #[test]
    fn what_a_header_does_not_tell_is_still_checked_once_it_is_read() {
        let refused = ModelFacts {
            chat_template: TemplateFact::Refused,
            ..qwen()
        };
        let gated = ModelFacts {
            access: Access::Refused(AccessRefusal::NoToken),
            ..qwen()
        };
        let not_tried = ModelFacts {
            chat_template: TemplateFact::Unknown,
            ..qwen()
        };

        assert_eq!(
            once_read(&refused, qwen_header()),
            Verdict::Unusable(Reason::UnsupportedChatTemplate)
        );
        assert_eq!(
            once_read(&gated, qwen_header()),
            Verdict::Unusable(Reason::AccessRefused(AccessRefusal::NoToken))
        );
        assert_eq!(
            once_read(&not_tried, qwen_header()),
            Verdict::NotJudged(vec![MissingFact::ChatTemplate])
        );
    }

    #[test]
    fn once_its_header_is_read_a_model_must_leave_room_for_a_conversation() {
        // 4 GiB of weights on 4 GiB of memory, and something per token.
        let barely = ModelFacts {
            total_memory: Some(4 * GIB),
            available_memory: Some(4 * GIB),
            ..qwen()
        };
        let header = HeaderFacts {
            conversation: ConversationMemory {
                bytes_per_token: Some(1_024),
                trained_context: None,
            },
            ..qwen_header()
        };

        assert_eq!(
            once_read(&barely, header),
            Verdict::Unusable(Reason::TooLarge(Some(MemoryShortage {
                needed_bytes: 4 * GIB + 16_384 * 1_024,
                available_bytes: 4 * GIB,
            })))
        );
    }

    #[test]
    fn a_long_conversation_the_catalogue_knows_of_counts_in_the_memory() {
        // 4 GiB of weights, 1 GiB for the shortest conversation.
        let hungry = |total: u64| ModelFacts {
            conversation: ConversationMemory {
                bytes_per_token: Some(64 * 1_024),
                trained_context: Some(131_072),
            },
            total_memory: Some(total),
            available_memory: Some(total),
            ..qwen()
        };

        assert_eq!(
            judge(&hungry(5 * GIB - 1), &llama()),
            Verdict::Unusable(Reason::TooLarge(Some(MemoryShortage {
                needed_bytes: 5 * GIB,
                available_bytes: 5 * GIB - 1,
            })))
        );
        assert_eq!(
            judge(&hungry(6 * GIB), &llama()),
            Verdict::UsableWithWarnings(vec![Warning::TightMemory])
        );
        assert_eq!(judge(&hungry(16 * GIB), &llama()), Verdict::Usable);
    }

    #[test]
    fn a_split_model_lacks_its_other_parts_whatever_its_first_one_s_header_says() {
        let split = ModelFacts {
            candidate: candidate("qwen-Q4_K_M-00001-of-00002.gguf", GIB),
            ..qwen()
        };

        assert_eq!(
            once_read(&split, qwen_header()),
            Verdict::Unusable(Reason::MissingFiles(None))
        );
    }

    #[test]
    fn the_first_reason_checked_wins() {
        let everything_wrong = ModelFacts {
            candidate: candidate("mmproj-F16.gguf", 100 * GIB),
            architecture: Some("lfm3".to_owned()),
            chat_template: TemplateFact::Refused,
            access: Access::Refused(AccessRefusal::NoToken),
            ..qwen()
        };
        let gated_and_large = ModelFacts {
            access: Access::Refused(AccessRefusal::NoToken),
            total_memory: Some(GIB),
            ..qwen()
        };

        assert_eq!(
            judge(&everything_wrong, &llama()),
            Verdict::Unusable(Reason::CompanionFile)
        );
        assert_eq!(
            judge(&gated_and_large, &llama()),
            Verdict::Unusable(Reason::AccessRefused(AccessRefusal::NoToken))
        );
    }

    #[test]
    fn a_model_whose_architecture_or_template_is_not_known_is_not_judged() {
        let unknown = ModelFacts {
            architecture: None,
            chat_template: TemplateFact::Unknown,
            ..qwen()
        };

        assert_eq!(
            judge(&unknown, &llama()),
            Verdict::NotJudged(vec![MissingFact::Architecture, MissingFact::ChatTemplate])
        );
    }

    #[test]
    fn a_fact_not_known_does_not_hide_a_reason_proven_after_it() {
        let gated = ModelFacts {
            architecture: None,
            access: Access::Refused(AccessRefusal::NoToken),
            ..qwen()
        };

        assert_eq!(
            judge(&gated, &llama()),
            Verdict::Unusable(Reason::AccessRefused(AccessRefusal::NoToken))
        );
    }

    #[test]
    fn a_coarse_reasoning_model_with_little_memory_to_spare_comes_with_three_warnings() {
        let warned = ModelFacts {
            candidate: candidate("Qwen3.8-27B-UD-IQ1_S.gguf", 10 * GIB),
            architecture: Some("qwen35".to_owned()),
            chat_template: TemplateFact::Accepted { reasoning: true },
            available_memory: Some(11 * GIB),
            ..qwen()
        };

        assert_eq!(
            judge(&warned, &llama()),
            Verdict::UsableWithWarnings(vec![
                Warning::VeryCoarseQuantization,
                Warning::ReasoningModel,
                Warning::TightMemory,
            ])
        );
    }

    #[test]
    fn the_name_of_a_file_warns_of_coarse_weights_until_its_header_is_read() {
        let named = |name: &str| ModelFacts {
            candidate: candidate(name, 4 * GIB),
            tensor_types: Some(strings(&["Q4_K"])),
            ..qwen()
        };
        // Eight hundred million weights of `hundredths` of a bit each.
        let of_bits = |hundredths: u64| HeaderFacts {
            layer_weights: WeightsSize {
                count: 800_000_000,
                bytes: hundredths * 1_000_000,
            },
            ..qwen_header()
        };
        let two_bits = named("Qwen3.8-27B-UD-Q2_K_XL.gguf");
        let one_bit = named("Inkling-2-Mini-UD-IQ1_S.gguf");
        let unnamed = named("qwen.gguf");
        let warned = |warning| Verdict::UsableWithWarnings(vec![warning]);

        assert_eq!(
            judge(&two_bits, &llama()),
            warned(Warning::CoarseQuantization)
        );
        assert_eq!(
            judge(&one_bit, &llama()),
            warned(Warning::VeryCoarseQuantization)
        );
        assert_eq!(once_read(&two_bits, of_bits(284)), Verdict::Usable);
        assert_eq!(
            once_read(&one_bit, of_bits(231)),
            warned(Warning::CoarseQuantization)
        );
        assert_eq!(
            once_read(&unnamed, of_bits(171)),
            warned(Warning::VeryCoarseQuantization)
        );
        // A header that tells no size leaves the name's word.
        assert_eq!(
            once_read(&two_bits, qwen_header()),
            warned(Warning::CoarseQuantization)
        );
    }
}
