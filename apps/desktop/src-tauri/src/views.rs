//! What the commands and events send to the frontend: plain data, copied
//! from the domain and the application so that their types never need to
//! know about serialization. Multi-word fields cross in camelCase, as
//! JavaScript writes them.

use libria_application::ApplicationError;
use libria_application::downloads::{Download, DownloadKey, DownloadState};
use libria_application::ports::{
    CatalogError, ConversationSummary, DownloadError, InferenceError, LibraryError, Page,
    ThinkingControls,
};
use libria_application::queue::{GenerationState, StateChange};
use libria_application::use_cases::{FileChoice, FoundModels, RepositoryFiles, Suggestion};
use libria_domain::{
    Checksum, ContextUse, Conversation, ConversationId, GitBlobSha1, Interruption, Judgement,
    LocalModel, MemoryFit, MemoryShortage, Message, ModelFile, ModelFormat, ModelOrigin,
    ModelPackage, ModelSettings, Quality, Reason, ReasoningEffort, ReasoningLimit, RemoteModel,
    RemotePackage, ReplyChoices, ReplyPart, RepositoryId, Role, SamplingSetting, SamplingValue,
    SettingSource, Sha256, ThinkingChoice, Verdict, Warning,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::ErrorCode;
use crate::error_code::code_of;

/// The name of the event that tells the frontend a conversation changed
/// [`GenerationState`]; its payload is a [`StateChangeView`]. Mirrored in
/// src/lib/api.ts.
pub const GENERATION_STATE_EVENT: &str = "generation-state";

/// The name of the event that tells the frontend how much of the model's
/// context window a conversation takes, before and after each reply; its
/// payload is a [`ContextUseView`]. Mirrored in src/lib/api.ts.
pub const CONTEXT_USE_EVENT: &str = "context-use";

/// The name of the event that gives the frontend the list of downloads
/// each time one changes; its payload is a list of [`DownloadView`].
/// Mirrored in src/lib/api.ts.
pub const DOWNLOADS_EVENT: &str = "downloads";

/// The name of the event that tells the frontend a download added a model
/// to the library, to read it again; it has no payload. Mirrored in
/// src/lib/api.ts.
pub const LIBRARY_EVENT: &str = "library";

/// A conversation as the frontend receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConversationView {
    /// Its id, a UUID in text form, to name it in later commands.
    pub id: String,
    /// Its title, or `None` until it has one.
    pub title: Option<String>,
    /// Whether a reply is queued or being written for it.
    pub state: GenerationStateView,
    /// Whether the model may think before its next replies here.
    pub thinking: ThinkingChoiceView,
    /// The user and assistant messages, oldest first.
    pub messages: Vec<MessageView>,
}

/// One line of the list of conversations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSummaryView {
    /// Its id, a UUID in text form.
    pub id: String,
    /// Its title, or `None` until it has one.
    pub title: Option<String>,
    /// When it last changed, in milliseconds since the Unix epoch.
    pub updated_at: i64,
    /// Whether a reply is queued or being written for it.
    pub state: GenerationStateView,
}

/// A model's format, sent as `"gguf"` or `"safetensors"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FormatView {
    /// One GGUF file, run by llama.cpp.
    Gguf,
    /// A folder of safetensors weights and their configuration, run by
    /// candle.
    Safetensors,
}

/// A model of the library as the frontend receives it: the path that names
/// it in later commands, the name it is shown by, and what the list of
/// models shows about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModelView {
    /// Where its file or folder is; it names the model in `load_model`.
    pub path: String,
    /// The name of its file or folder.
    pub name: String,
    /// Its format.
    pub format: FormatView,
    /// Its size, in bytes: that of all its files for a folder.
    pub size_bytes: u64,
    /// When it entered the library, in milliseconds since the Unix epoch.
    pub added_at: i64,
    /// Whether its file or folder was gone when the library last looked.
    pub missing: bool,
    /// Where it came from.
    pub origin: ModelOriginView,
}

/// Where a model of the library came from, sent as
/// `{"kind": "downloaded", "repository", "file", "licence"}` or
/// `{"kind": "imported"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ModelOriginView {
    /// Downloaded from the catalogue.
    Downloaded {
        /// The repository, "owner/name".
        repository: String,
        /// The path of its main file in the repository, which names the
        /// choice it was downloaded from.
        file: String,
        /// The licence the repository declared, if any.
        licence: Option<String>,
    },
    /// Imported from a file or folder the user already had.
    Imported,
}

/// A repository found by a search, as the frontend receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteModelView {
    /// Its id, "owner/name", which names it in later commands.
    pub repository: String,
    /// Who publishes it: the owner.
    pub author: String,
    /// The repository's own name.
    pub name: String,
    /// The licence it declared, as the catalogue names it, if any.
    pub licence: Option<String>,
    /// How many times its files were downloaded.
    pub downloads: u64,
    /// Whether its publisher asks users to accept terms first.
    pub gated: bool,
    /// What it offers in each format it has models in, never empty.
    pub offers: Vec<OfferView>,
    /// Its page on the catalogue's site, where its licence can be read.
    pub page_url: String,
}

/// What a repository offers in one format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OfferView {
    /// The format.
    pub format: FormatView,
    /// The architecture of its models in this format, when the catalogue
    /// names it ("qwen2").
    pub architecture: Option<String>,
    /// Whether LibrIA can run the best of them, as far as the search tells.
    pub verdict: VerdictView,
}

/// Whether LibrIA can run a model, sent as `{"kind": "usable" |
/// "unusable" | "not_judged", …}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VerdictView {
    /// It should load and chat.
    Usable {
        /// What the user should know first, if anything.
        warnings: Vec<WarningView>,
    },
    /// It cannot be run.
    Unusable {
        /// Why.
        reason: ReasonView,
    },
    /// The catalogue does not say enough to tell.
    NotJudged,
}

/// What the user should know before running a usable model, sent in
/// snake_case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WarningView {
    /// Its weights are so compressed that it may answer nothing sensible.
    VeryCoarseQuantization,
    /// Its weights are compressed enough for it to answer poorly.
    CoarseQuantization,
    /// It reasons before it answers.
    ReasoningModel,
    /// The memory free now is short for it.
    TightMemory,
}

/// Why LibrIA cannot run a model of the catalogue: its code, and what the
/// message needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasonView {
    /// The reason's code, which the page translates: the one a load or an
    /// import refused for this reason gives.
    pub code: ErrorCode,
    /// What the reason names, if anything (see [`ModelFailureView::name`]).
    pub name: Option<String>,
    /// For too little memory: the least the model needs, in bytes.
    pub needed_bytes: Option<u64>,
    /// For too little memory: the bytes the computer has in all.
    pub available_bytes: Option<u64>,
}

/// One page of a search, and the cursor that asks for the next one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchPageView {
    /// The repositories found, in the catalogue's order.
    pub models: Vec<RemoteModelView>,
    /// What to send to get the next page, or `None` on the last one.
    pub next: Option<String>,
}

/// The models of a repository, as the frontend receives them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryFilesView {
    /// The memory the computer had to spare, in bytes, which the hints are
    /// for; `None` when the system did not say.
    pub available_memory: Option<u64>,
    /// The models, smallest first.
    pub files: Vec<FileChoiceView>,
    /// Which of them to choose.
    pub suggestion: SuggestionView,
    /// What looks like a model and cannot be downloaded as one, smallest
    /// first.
    pub set_aside: Vec<SetAsideView>,
}

/// Which model of a repository to choose, sent as `{"kind": "model", …}`,
/// `{"kind": "none_fits", …}` or `{"kind": "not_known"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum SuggestionView {
    /// The one named here, as [`FileChoiceView::name`] names it.
    Model {
        /// Its name.
        name: String,
    },
    /// None fits and leaves the other programs their share of the memory.
    NoneFits {
        /// The free memory the smallest would want for that, in bytes.
        wanted_memory: u64,
    },
    /// Nothing can be said.
    NotKnown,
}

/// A file of a repository that looks like a model and that LibrIA cannot
/// download as one: a companion file, a split model, an incomplete one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetAsideView {
    /// The path of the file, or of the first of them, in the repository.
    pub name: String,
    /// Its format.
    pub format: FormatView,
    /// The size of its weights, in bytes.
    pub size_bytes: u64,
    /// Why it is set aside.
    pub reason: ReasonView,
}

/// One model of a repository, with what helps the user choose it: a GGUF
/// file, or a safetensors model and the files it is made of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChoiceView {
    /// The path of its main file in the repository; it names the choice in
    /// later commands.
    pub name: String,
    /// Its format.
    pub format: FormatView,
    /// Its size, in bytes: that of all its files.
    pub size_bytes: u64,
    /// Its quantization, as a GGUF file's name says ("Q4_K_M"), if it
    /// says one.
    pub quantization: Option<String>,
    /// How much of the model's precision its weights keep, as its name
    /// says, or `None` when it says nothing.
    pub quality: Option<QualityView>,
    /// Whether LibrIA can run it.
    pub verdict: VerdictView,
    /// Whether its header may tell more of it than what is said here: read
    /// before a download.
    pub worth_checking: bool,
    /// Whether it is likely to fit in memory, or `None` when the system did
    /// not say how much there is.
    pub memory_fit: Option<MemoryFitView>,
    /// The memory it likely needs once loaded, in bytes.
    pub memory_needed: u64,
    /// The bytes of its files earlier downloads left on disk.
    pub partial_bytes: u64,
    /// The files it is made of, the main one first, which the page sends
    /// back to download it.
    pub files: Vec<PackageFileView>,
}

/// How much of a model's precision its weights keep, the coarsest first,
/// sent in snake_case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityView {
    /// Less than 2 bits per weight.
    VeryCoarse,
    /// Little more than 2 bits per weight.
    Coarse,
    /// About 3 or 4 bits per weight.
    Balanced,
    /// 5 bits per weight or more.
    Fine,
    /// 16 or 32 bits per weight, as a safetensors model's are: the largest
    /// a model can be.
    Unquantized,
}

/// What the header of a model of the catalogue tells of it, read before it
/// is downloaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckedFileView {
    /// Whether LibrIA can run it.
    pub verdict: VerdictView,
    /// How much of the model's precision its weights keep, by the bits they
    /// really take.
    pub quality: Option<QualityView>,
}

/// One file of a model, as the catalogue gave it: sent to the page, and
/// back to download it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageFileView {
    /// Its path in the repository.
    pub name: String,
    /// Its size, in bytes.
    pub size_bytes: u64,
    /// The checksum its content must have.
    pub checksum: ChecksumView,
}

/// A file's checksum, sent as `{"kind": "sha256" | "git_blob_sha1",
/// "hex": "…"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChecksumView {
    /// The SHA-256 of a file the catalogue keeps with Git LFS.
    Sha256 {
        /// In lowercase hexadecimal.
        hex: String,
    },
    /// The Git blob id of a small file the catalogue keeps in Git.
    GitBlobSha1 {
        /// In lowercase hexadecimal.
        hex: String,
    },
}

/// Whether a file is likely to fit in memory, sent as `"fits"`, `"tight"`
/// or `"too_large"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryFitView {
    /// The weights and the working memory fit.
    Fits,
    /// The weights fit, with little room left.
    Tight,
    /// The weights alone are larger than the memory.
    TooLarge,
}

/// A download as the frontend receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadView {
    /// The model's repository, "owner/name".
    pub repository: String,
    /// The path of the model's main file in the repository, which names
    /// the download in later commands.
    pub file: String,
    /// The model's format.
    pub format: FormatView,
    /// How many files the model is made of.
    pub file_count: usize,
    /// The size of all its files, in bytes.
    pub size_bytes: u64,
    /// The bytes on disk so far.
    pub downloaded_bytes: u64,
    /// The licence the user accepted, if the repository declared one.
    pub licence: Option<String>,
    /// Where it stands.
    pub state: DownloadStateView,
    /// Why it stopped, when it failed.
    pub failure: Option<FailureView>,
    /// Why its model cannot be run, when it was refused.
    pub refusal: Option<ReasonView>,
}

/// Where a download stands, sent as `"queued"`, `"downloading"`,
/// `"paused"`, `"failed"` or `"refused"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadStateView {
    /// It waits its turn.
    Queued,
    /// Its bytes are arriving.
    Downloading,
    /// The user paused it.
    Paused,
    /// It stopped on an error, and may be tried again.
    Failed,
    /// Its first bytes showed a model LibrIA cannot run: it stopped for
    /// good, and nothing of it is kept.
    Refused,
}

/// Why a download failed: its code, and the numbers some messages need.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureView {
    /// The failure's code, which the page translates.
    pub code: ErrorCode,
    /// For too little disk space: the bytes still to download.
    pub needed_bytes: Option<u64>,
    /// For too little disk space: the bytes free on the disk.
    pub available_bytes: Option<u64>,
    /// For too many requests: how long the catalogue asked to wait, in
    /// whole seconds, when it said.
    pub retry_after_seconds: Option<u64>,
}

/// What `reason` names, if anything.
fn name_in(reason: &Reason) -> Option<&str> {
    match reason {
        Reason::MissingFiles(name) => name.as_deref(),
        Reason::NotChatModel(name)
        | Reason::UnknownArchitecture(name)
        | Reason::UnsupportedQuantization(name)
        | Reason::UnknownTensorType(name) => Some(name),
        Reason::CompanionFile
        | Reason::DamagedFile
        | Reason::NoChatTemplate
        | Reason::UnsupportedChatTemplate
        | Reason::AccessRefused(_)
        | Reason::TooLarge(_) => None,
    }
}

/// The memory missing by `reason`, when it is for too little memory and
/// says how much.
fn shortage_in(reason: &Reason) -> Option<MemoryShortage> {
    match reason {
        Reason::TooLarge(shortage) => *shortage,
        _ => None,
    }
}

/// The start of `name`, without what would break its line.
fn short_line(name: &str) -> String {
    let printable = name.chars().filter(|character| !character.is_control());
    printable.take(LONGEST_NAME).collect()
}

/// The most characters shown of a name read in a model's files.
const LONGEST_NAME: usize = 80;

/// Why a model was not imported or did not load: its code, what its message
/// needs, and what a bug report does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFailureView {
    /// The failure's code, which the page translates.
    pub code: ErrorCode,
    /// What the reason names, if anything: the file missing from a model's
    /// folder, its architecture, or the form of its weights (for a GGUF
    /// type without a name, its number). Read in the model's files.
    pub name: Option<String>,
    /// For too little memory: the least the model needs, in bytes, when
    /// known.
    pub needed_bytes: Option<u64>,
    /// For too little memory: the bytes free, when known.
    pub available_bytes: Option<u64>,
    /// What the engine said when it failed to load the model: technical, in
    /// English, never the message itself. The page keeps it folded.
    pub details: Option<String>,
}

/// Why a model did not load, and what became of the one before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadFailureView {
    /// Why; its fields cross beside `modelKept`.
    #[serde(flatten)]
    pub failure: ModelFailureView,
    /// Whether the model loaded before still is, ready to reply: when the
    /// new one was refused before the engine tried to load it.
    pub model_kept: bool,
}

/// A model the page asks to download: what the catalogue said of it, sent
/// back, and the licence the user accepted.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRequestView {
    /// The repository, "owner/name".
    pub repository: String,
    /// The model's format.
    pub format: FormatView,
    /// Its files, the main one first.
    pub files: Vec<PackageFileView>,
    /// The licence the repository declared, as the user accepted it.
    pub licence: Option<String>,
}

/// One message as the frontend receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MessageView {
    /// Who wrote it.
    pub role: RoleView,
    /// What it says; empty for a reply cut while the model still thought.
    pub text: String,
    /// What the model thought before it answered, if it did.
    pub reasoning: Option<String>,
    /// Why the model did not finish it, if it did not.
    pub interruption: Option<InterruptionView>,
}

/// Why a reply ended before the model had finished it, sent as
/// `{"kind": "stopped"}`, or for a limit with its size:
/// `{"kind": "max_tokens" | "full_context", "tokens"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InterruptionView {
    /// The user stopped it, or something failed.
    Stopped,
    /// It had as many tokens as a reply may have; the model can go on.
    MaxTokens {
        /// How many that is.
        tokens: u32,
    },
    /// The conversation filled the model's context window.
    FullContext {
        /// The size of the window.
        tokens: u32,
    },
}

/// A piece of the reply being written, sent as
/// `{"part": "reasoning" | "answer", "text"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChunkView {
    /// The part of the reply it belongs to.
    pub part: ReplyPartView,
    /// What the model wrote.
    pub text: String,
}

/// A part of a reply, sent as `"reasoning"` or `"answer"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReplyPartView {
    /// What the model thinks before it answers.
    Reasoning,
    /// What it answers.
    Answer,
}

/// What the page can offer to do with the thinking of the model loaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThinkingControlsView {
    /// Whether the model can be told not to think.
    pub can_be_turned_off: bool,
    /// Whether it can be asked to stop thinking and answer.
    pub can_be_ended: bool,
    /// The levels of effort it knows, the easiest first.
    pub efforts: Vec<ReasoningEffortView>,
    /// How long it can be let to think, the shortest first; none for a model
    /// that does not think, or that cannot be ended.
    pub limits: Vec<ReasoningLimitChoiceView>,
}

/// How the model thinks in a conversation: the user's choice, sent both ways.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThinkingChoiceView {
    /// Whether it thinks before it answers.
    pub enabled: bool,
    /// How hard.
    pub effort: ReasoningEffortView,
    /// How long at most.
    pub limit: ReasoningLimitView,
}

/// How hard a model thinks, sent as `"low"`, `"medium"` or `"high"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffortView {
    /// As little as it can.
    Low,
    /// Between the two.
    Medium,
    /// For a hard question.
    High,
}

/// How long a model may think, sent as `"short"`, `"medium"` or `"long"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningLimitView {
    /// For a quick answer.
    Short,
    /// Room for an ordinary reasoning.
    Medium,
    /// For a hard question.
    Long,
}

/// One length of reasoning the user can choose for the model loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasoningLimitChoiceView {
    /// The length.
    pub limit: ReasoningLimitView,
    /// The most tokens it is with this model.
    pub tokens: u32,
}

/// Who wrote a message, sent as `"system"`, `"user"` or `"assistant"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RoleView {
    /// Instructions that frame the conversation.
    System,
    /// The person chatting.
    User,
    /// The language model.
    Assistant,
}

/// Where a conversation stands with the model, sent as `"idle"`,
/// `"queued"` or `"generating"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GenerationStateView {
    /// No reply is asked for.
    Idle,
    /// A reply waits behind other conversations.
    Queued,
    /// The model is writing the reply.
    Generating,
}

/// A model just loaded: what can be asked of it, and what it runs with.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedModelView {
    /// What can be asked of its thinking.
    pub thinking: ThinkingControlsView,
    /// What it runs with; `None` when the engine does not say.
    pub settings: Option<ModelSettingsView>,
}

/// What a loaded model runs with, for its details.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSettingsView {
    /// The context window opened for it, in tokens.
    pub context_tokens: u32,
    /// The longest conversation it was trained to read, when it says.
    pub trained_tokens: Option<u32>,
    /// The longest reply it may write, its reasoning included.
    pub reply_tokens: u32,
    /// How it picks its words, in the order to show it.
    pub sampling: Vec<SamplingValueView>,
}

/// The value of one sampling setting, and where it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SamplingValueView {
    /// The setting.
    pub setting: SamplingSettingView,
    /// Its value.
    pub value: f32,
    /// Who chose it.
    pub source: SettingSourceView,
}

/// A sampling setting ([`SamplingSetting`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SamplingSettingView {
    /// How random the pick of each word is.
    Temperature,
    /// How many of the likeliest words it picks from.
    TopK,
    /// The share of probability it picks from.
    TopP,
    /// The least probable word it may pick.
    MinP,
}

/// Who chose the value of a setting ([`SettingSource`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingSourceView {
    /// The user.
    User,
    /// The model's publisher, in its files.
    Model,
    /// No one: the engine's usual value.
    Default,
}

/// The payload of the [`CONTEXT_USE_EVENT`]: how much of the model's
/// context window a conversation takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextUseView {
    /// The conversation's id, a UUID in text form.
    pub conversation_id: String,
    /// What the model reads of it for its next reply, in tokens.
    pub tokens: u32,
    /// The size of the window, in tokens.
    pub window: u32,
    /// Whether to warn the user: the next reply may be cut.
    pub nearly_full: bool,
}

/// The payload of the [`GENERATION_STATE_EVENT`]: a conversation that
/// changed state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateChangeView {
    /// The conversation's id, a UUID in text form.
    pub conversation_id: String,
    /// Where it stands now.
    pub state: GenerationStateView,
}

/// Why the app opened without its conversations, for the page to say so:
/// sent as `{"problem": "data_folder" | "database", "path": "…"}`, the
/// folder or the file the user may have to look at. Mirrored in
/// src/lib/api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "problem", rename_all = "snake_case")]
pub enum StartupProblemView {
    /// The folder that holds the conversations could not be made.
    DataFolder {
        /// The folder.
        path: String,
    },
    /// The conversation database could not be opened.
    Database {
        /// The database file.
        path: String,
    },
}

impl ConversationView {
    /// The view of `conversation`, which stands in `state`.
    pub fn new(conversation: &Conversation, state: GenerationState) -> Self {
        Self {
            id: id_text(conversation.id()),
            title: conversation.title().map(|title| title.as_str().to_owned()),
            state: state.into(),
            thinking: conversation.thinking().into(),
            messages: conversation
                .messages()
                .iter()
                .map(MessageView::from)
                .collect(),
        }
    }
}

impl From<ModelFormat> for FormatView {
    fn from(format: ModelFormat) -> Self {
        match format {
            ModelFormat::Gguf => Self::Gguf,
            ModelFormat::Safetensors => Self::Safetensors,
        }
    }
}

impl From<FormatView> for ModelFormat {
    fn from(format: FormatView) -> Self {
        match format {
            FormatView::Gguf => Self::Gguf,
            FormatView::Safetensors => Self::Safetensors,
        }
    }
}

impl From<&LocalModel> for LocalModelView {
    fn from(model: &LocalModel) -> Self {
        Self {
            // The paths the app meets come from the window, in UTF-8, so
            // nothing is lost here.
            path: model.path().to_string_lossy().into_owned(),
            name: model.name(),
            format: model.format().into(),
            size_bytes: model.size_bytes(),
            added_at: model.added_at().as_unix_millis(),
            missing: model.is_missing(),
            origin: model.origin().into(),
        }
    }
}

impl From<&ModelOrigin> for ModelOriginView {
    fn from(origin: &ModelOrigin) -> Self {
        match origin {
            ModelOrigin::Downloaded { package, licence } => Self::Downloaded {
                repository: package.repository.as_str().to_owned(),
                file: package.package.name().to_owned(),
                licence: licence.clone(),
            },
            ModelOrigin::Imported => Self::Imported,
        }
    }
}

impl RemoteModelView {
    /// The view of `model`, whose page is at `page_url`, with what is
    /// `found` of its models in each format.
    pub fn new(
        model: &RemoteModel,
        page_url: String,
        found: impl Fn(&RemoteModel, ModelFormat) -> FoundModels,
    ) -> Self {
        Self {
            repository: model.repository.as_str().to_owned(),
            author: model.author().to_owned(),
            name: model.repository.name().to_owned(),
            licence: model.licence.clone(),
            downloads: model.downloads,
            gated: model.facts.gated,
            offers: model
                .formats
                .iter()
                .map(|&format| {
                    let found = found(model, format);
                    OfferView {
                        format: format.into(),
                        architecture: found.architecture.as_deref().map(short_line),
                        verdict: VerdictView::from(&found.verdict),
                    }
                })
                .collect(),
            page_url,
        }
    }
}

impl SearchPageView {
    /// The view of `page`, each repository's page address given by
    /// `page_url`, and what is known of its models in a format, whether
    /// LibrIA can run them included, by `found`.
    pub fn new(
        page: Page<RemoteModel>,
        page_url: impl Fn(&RepositoryId) -> String,
        found: impl Fn(&RemoteModel, ModelFormat) -> FoundModels,
    ) -> Self {
        Self {
            models: page
                .items
                .iter()
                .map(|model| RemoteModelView::new(model, page_url(&model.repository), &found))
                .collect(),
            next: page.next.map(|cursor| cursor.as_str().to_owned()),
        }
    }
}

impl From<&Verdict> for VerdictView {
    fn from(verdict: &Verdict) -> Self {
        match verdict {
            Verdict::Usable => Self::Usable {
                warnings: Vec::new(),
            },
            Verdict::UsableWithWarnings(warnings) => Self::Usable {
                warnings: warnings.iter().copied().map(WarningView::from).collect(),
            },
            Verdict::Unusable(reason) => Self::Unusable {
                reason: reason.into(),
            },
            Verdict::NotJudged(_) => Self::NotJudged,
        }
    }
}

impl From<Warning> for WarningView {
    fn from(warning: Warning) -> Self {
        match warning {
            Warning::VeryCoarseQuantization => Self::VeryCoarseQuantization,
            Warning::CoarseQuantization => Self::CoarseQuantization,
            Warning::ReasoningModel => Self::ReasoningModel,
            Warning::TightMemory => Self::TightMemory,
        }
    }
}

impl From<&Reason> for ReasonView {
    fn from(reason: &Reason) -> Self {
        let shortage = shortage_in(reason);
        Self {
            code: reason.clone().into(),
            name: name_in(reason).map(short_line),
            needed_bytes: shortage.map(|shortage| shortage.needed_bytes),
            available_bytes: shortage.map(|shortage| shortage.available_bytes),
        }
    }
}

impl From<&RepositoryFiles> for RepositoryFilesView {
    fn from(files: &RepositoryFiles) -> Self {
        Self {
            available_memory: files.available_memory,
            files: files.files.iter().map(FileChoiceView::from).collect(),
            suggestion: (&files.suggestion).into(),
            set_aside: files
                .set_aside
                .iter()
                .filter_map(SetAsideView::of)
                .collect(),
        }
    }
}

impl From<&Suggestion> for SuggestionView {
    fn from(suggestion: &Suggestion) -> Self {
        match suggestion {
            Suggestion::Model(name) => Self::Model { name: name.clone() },
            Suggestion::NoneFits { wanted_bytes } => Self::NoneFits {
                wanted_memory: *wanted_bytes,
            },
            Suggestion::NotKnown => Self::NotKnown,
        }
    }
}

impl From<Quality> for QualityView {
    fn from(quality: Quality) -> Self {
        match quality {
            Quality::VeryCoarse => Self::VeryCoarse,
            Quality::Coarse => Self::Coarse,
            Quality::Balanced => Self::Balanced,
            Quality::Fine => Self::Fine,
            Quality::Unquantized => Self::Unquantized,
        }
    }
}

impl SetAsideView {
    /// The view of `judgement`; `None` unless it is unusable, as everything
    /// set aside is.
    fn of(judgement: &Judgement) -> Option<Self> {
        let Verdict::Unusable(reason) = &judgement.verdict else {
            return None;
        };
        let candidate = &judgement.candidate;
        Some(Self {
            name: candidate.name().to_owned(),
            format: candidate.format().into(),
            size_bytes: candidate.weights_bytes(),
            reason: reason.into(),
        })
    }
}

impl From<&FileChoice> for FileChoiceView {
    fn from(choice: &FileChoice) -> Self {
        let package = &choice.package;
        Self {
            name: package.name().to_owned(),
            format: package.format().into(),
            size_bytes: package.size_bytes(),
            quantization: package
                .quantization()
                .map(|quantization| quantization.label().to_owned()),
            quality: package.quality().map(QualityView::from),
            verdict: (&choice.verdict).into(),
            worth_checking: choice.is_worth_checking(),
            memory_fit: choice.memory_fit.map(MemoryFitView::from),
            memory_needed: choice.memory_needed,
            partial_bytes: choice.partial_bytes,
            files: package.files().iter().map(PackageFileView::from).collect(),
        }
    }
}

impl From<&ModelFile> for PackageFileView {
    fn from(file: &ModelFile) -> Self {
        Self {
            name: file.name().to_owned(),
            size_bytes: file.size_bytes(),
            checksum: file.checksum().into(),
        }
    }
}

impl PackageFileView {
    /// The file the page names, refused with the code of the first part
    /// that names nothing: [`ErrorCode::RemoteFileNotFound`] for a blank
    /// name, [`ErrorCode::Internal`] for a checksum the catalogue never
    /// gave.
    fn file(&self) -> Result<ModelFile, ErrorCode> {
        let checksum = Checksum::try_from(&self.checksum)?;
        ModelFile::new(&self.name, self.size_bytes, checksum).map_err(ErrorCode::from)
    }
}

impl From<&Checksum> for ChecksumView {
    fn from(checksum: &Checksum) -> Self {
        let hex = checksum.as_hex().to_owned();
        match checksum {
            Checksum::Sha256(_) => Self::Sha256 { hex },
            Checksum::GitBlobSha1(_) => Self::GitBlobSha1 { hex },
        }
    }
}

impl TryFrom<&ChecksumView> for Checksum {
    type Error = ErrorCode;

    fn try_from(view: &ChecksumView) -> Result<Self, ErrorCode> {
        let checksum = match view {
            ChecksumView::Sha256 { hex } => Sha256::from_hex(hex).map(Self::from),
            ChecksumView::GitBlobSha1 { hex } => GitBlobSha1::from_hex(hex).map(Self::from),
        };
        checksum.map_err(ErrorCode::from)
    }
}

impl From<MemoryFit> for MemoryFitView {
    fn from(fit: MemoryFit) -> Self {
        match fit {
            MemoryFit::Fits => Self::Fits,
            MemoryFit::Tight => Self::Tight,
            MemoryFit::TooLarge => Self::TooLarge,
        }
    }
}

impl From<&Download> for DownloadView {
    fn from(download: &Download) -> Self {
        let (state, failure, refusal) = match download.state() {
            DownloadState::Queued => (DownloadStateView::Queued, None, None),
            DownloadState::Downloading => (DownloadStateView::Downloading, None, None),
            DownloadState::Paused => (DownloadStateView::Paused, None, None),
            DownloadState::Failed(ApplicationError::Unusable(reason)) => {
                (DownloadStateView::Refused, None, Some(reason.into()))
            }
            DownloadState::Failed(error) => (DownloadStateView::Failed, Some(error.into()), None),
        };
        let progress = download.progress();
        let package = download.package();
        Self {
            repository: package.repository.as_str().to_owned(),
            file: package.package.name().to_owned(),
            format: package.package.format().into(),
            file_count: package.package.files().len(),
            size_bytes: progress.total_bytes(),
            downloaded_bytes: progress.downloaded_bytes(),
            licence: download.licence().map(str::to_owned),
            state,
            failure,
            refusal,
        }
    }
}

impl From<&ApplicationError> for FailureView {
    fn from(error: &ApplicationError) -> Self {
        let (needed_bytes, available_bytes) = match error {
            ApplicationError::NotEnoughDiskSpace {
                needed_bytes,
                available_bytes,
            } => (Some(*needed_bytes), Some(*available_bytes)),
            _ => (None, None),
        };
        let retry_after = match error {
            ApplicationError::Download(DownloadError::RateLimited { retry_after })
            | ApplicationError::Catalog(CatalogError::RateLimited { retry_after }) => *retry_after,
            _ => None,
        };
        Self {
            code: error.clone().into(),
            needed_bytes,
            available_bytes,
            // Rounded up: waiting a little longer is better than too little.
            retry_after_seconds: retry_after
                .map(|wait| wait.as_secs() + u64::from(wait.subsec_nanos() > 0)),
        }
    }
}

impl From<ErrorCode> for ModelFailureView {
    fn from(code: ErrorCode) -> Self {
        Self {
            code,
            name: None,
            needed_bytes: None,
            available_bytes: None,
            details: None,
        }
    }
}

impl From<ErrorCode> for LoadFailureView {
    /// The failure of a request that never got to the engine, or of an
    /// engine that stopped: no model can be counted on.
    fn from(code: ErrorCode) -> Self {
        Self {
            failure: code.into(),
            model_kept: false,
        }
    }
}

impl ModelFailureView {
    /// The view of `error`, whose technical part is also written to the
    /// app's log.
    pub(crate) fn logged(error: ApplicationError) -> Self {
        let view = Self::from(&error);
        Self {
            code: code_of(error),
            ..view
        }
    }
}

impl From<&ApplicationError> for ModelFailureView {
    fn from(error: &ApplicationError) -> Self {
        let reason = match error {
            ApplicationError::Inference(InferenceError::Unusable { reason, .. })
            | ApplicationError::Library(LibraryError::Unusable(reason)) => Some(reason),
            _ => None,
        };
        let shortage = reason.and_then(shortage_in);
        let details = match error {
            ApplicationError::Inference(error) => error.details(),
            _ => None,
        };
        Self {
            code: error.clone().into(),
            name: reason.and_then(name_in).map(short_line),
            needed_bytes: shortage.map(|shortage| shortage.needed_bytes),
            available_bytes: shortage.map(|shortage| shortage.available_bytes),
            details: details.map(str::to_owned),
        }
    }
}

impl DownloadRequestView {
    /// The catalogue's model the page names. Refused with the code of the
    /// first part that names nothing: [`ErrorCode::RepositoryNotFound`],
    /// [`ErrorCode::RemoteFileNotFound`], or [`ErrorCode::Internal`] for a
    /// checksum or a set of files the catalogue never gave.
    pub fn package(&self) -> Result<RemotePackage, ErrorCode> {
        let repository = RepositoryId::new(&self.repository).map_err(ErrorCode::from)?;
        let files = self
            .files
            .iter()
            .map(PackageFileView::file)
            .collect::<Result<Vec<_>, _>>()?;
        let package = ModelPackage::new(self.format.into(), files).map_err(ErrorCode::from)?;
        Ok(RemotePackage {
            repository,
            package,
        })
    }
}

/// The download the page names by its repository and file name. Text that
/// is no repository id names no repository.
pub fn parse_key(repository: &str, file_name: &str) -> Result<DownloadKey, ErrorCode> {
    Ok(DownloadKey {
        repository: RepositoryId::new(repository).map_err(ErrorCode::from)?,
        file_name: file_name.to_owned(),
    })
}

impl ConversationSummaryView {
    /// The view of `summary`, whose conversation stands in `state`.
    pub fn new(summary: &ConversationSummary, state: GenerationState) -> Self {
        Self {
            id: id_text(summary.id),
            title: summary
                .title
                .as_ref()
                .map(|title| title.as_str().to_owned()),
            updated_at: summary.updated_at.as_unix_millis(),
            state: state.into(),
        }
    }
}

impl From<&Message> for MessageView {
    fn from(message: &Message) -> Self {
        Self {
            role: message.role().into(),
            text: message.text().to_owned(),
            reasoning: message.reasoning().map(str::to_owned),
            interruption: message.interruption().map(InterruptionView::from),
        }
    }
}

impl From<Interruption> for InterruptionView {
    fn from(interruption: Interruption) -> Self {
        match interruption {
            Interruption::Stopped => Self::Stopped,
            Interruption::MaxTokens(tokens) => Self::MaxTokens { tokens },
            Interruption::FullContext(tokens) => Self::FullContext { tokens },
        }
    }
}

impl ChunkView {
    /// The view of `text`, a piece of `part`.
    pub fn new(part: ReplyPart, text: &str) -> Self {
        Self {
            part: match part {
                ReplyPart::Reasoning => ReplyPartView::Reasoning,
                ReplyPart::Answer => ReplyPartView::Answer,
            },
            text: text.to_owned(),
        }
    }
}

impl ThinkingControlsView {
    /// The view of `controls`, for a model that runs with `settings` and the
    /// user's `choices`.
    pub fn new(
        controls: ThinkingControls,
        settings: Option<&ModelSettings>,
        choices: &ReplyChoices,
    ) -> Self {
        let longest_reply = settings
            .filter(|settings| controls.can_be_ended && settings.reasons)
            .map(|settings| settings.reply_tokens(choices));
        let limits = longest_reply.map(|reply| {
            [
                ReasoningLimit::Short,
                ReasoningLimit::Medium,
                ReasoningLimit::Long,
            ]
            .map(|limit| ReasoningLimitChoiceView {
                limit: limit.into(),
                tokens: limit.tokens(reply),
            })
        });
        Self {
            can_be_turned_off: controls.can_be_turned_off,
            can_be_ended: controls.can_be_ended,
            efforts: controls.efforts.into_iter().map(Into::into).collect(),
            limits: limits.into_iter().flatten().collect(),
        }
    }
}

impl From<ThinkingChoice> for ThinkingChoiceView {
    fn from(choice: ThinkingChoice) -> Self {
        Self {
            enabled: choice.enabled,
            effort: choice.effort.into(),
            limit: choice.limit.into(),
        }
    }
}

impl From<ThinkingChoiceView> for ThinkingChoice {
    fn from(choice: ThinkingChoiceView) -> Self {
        Self {
            enabled: choice.enabled,
            effort: match choice.effort {
                ReasoningEffortView::Low => ReasoningEffort::Low,
                ReasoningEffortView::Medium => ReasoningEffort::Medium,
                ReasoningEffortView::High => ReasoningEffort::High,
            },
            limit: match choice.limit {
                ReasoningLimitView::Short => ReasoningLimit::Short,
                ReasoningLimitView::Medium => ReasoningLimit::Medium,
                ReasoningLimitView::Long => ReasoningLimit::Long,
            },
        }
    }
}

impl From<ReasoningEffort> for ReasoningEffortView {
    fn from(effort: ReasoningEffort) -> Self {
        match effort {
            ReasoningEffort::Low => Self::Low,
            ReasoningEffort::Medium => Self::Medium,
            ReasoningEffort::High => Self::High,
        }
    }
}

impl From<ReasoningLimit> for ReasoningLimitView {
    fn from(limit: ReasoningLimit) -> Self {
        match limit {
            ReasoningLimit::Short => Self::Short,
            ReasoningLimit::Medium => Self::Medium,
            ReasoningLimit::Long => Self::Long,
        }
    }
}

impl From<Role> for RoleView {
    fn from(role: Role) -> Self {
        match role {
            Role::System => Self::System,
            Role::User => Self::User,
            Role::Assistant => Self::Assistant,
        }
    }
}

impl From<GenerationState> for GenerationStateView {
    fn from(state: GenerationState) -> Self {
        match state {
            GenerationState::Idle => Self::Idle,
            GenerationState::Queued => Self::Queued,
            GenerationState::Generating => Self::Generating,
        }
    }
}

impl ModelSettingsView {
    /// The view of `settings`, where what the user chose, in `choices`,
    /// replaces what the model recommends.
    pub fn new(settings: &ModelSettings, choices: &ReplyChoices) -> Self {
        let settings = settings.clone().chosen_with(choices);
        Self {
            context_tokens: settings.context_tokens,
            trained_tokens: settings.trained_tokens,
            reply_tokens: settings.reply_tokens(choices).value(),
            sampling: settings
                .sampling
                .into_iter()
                .map(SamplingValueView::from)
                .collect(),
        }
    }
}

impl From<SamplingValue> for SamplingValueView {
    fn from(shown: SamplingValue) -> Self {
        Self {
            setting: match shown.setting {
                SamplingSetting::Temperature => SamplingSettingView::Temperature,
                SamplingSetting::TopK => SamplingSettingView::TopK,
                SamplingSetting::TopP => SamplingSettingView::TopP,
                SamplingSetting::MinP => SamplingSettingView::MinP,
            },
            value: shown.value,
            source: match shown.source {
                SettingSource::User => SettingSourceView::User,
                SettingSource::Model => SettingSourceView::Model,
                SettingSource::Default => SettingSourceView::Default,
            },
        }
    }
}

impl ContextUseView {
    /// The view of what `conversation` takes.
    pub fn new(conversation: ConversationId, used: ContextUse) -> Self {
        Self {
            conversation_id: id_text(conversation),
            tokens: used.tokens,
            window: used.window,
            nearly_full: used.is_nearly_full(),
        }
    }
}

impl From<StateChange> for StateChangeView {
    fn from(change: StateChange) -> Self {
        Self {
            conversation_id: id_text(change.conversation),
            state: change.state.into(),
        }
    }
}

/// A conversation id as the frontend holds it.
pub fn id_text(id: ConversationId) -> String {
    id.as_uuid().to_string()
}

/// The conversation id the frontend sent. Text that is not a UUID names no
/// conversation, so it is refused as [`ErrorCode::ConversationNotFound`].
pub fn parse_id(text: &str) -> Result<ConversationId, ErrorCode> {
    Uuid::parse_str(text)
        .map(ConversationId::from_uuid)
        .map_err(|_| ErrorCode::ConversationNotFound)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use libria_application::downloads::{DownloadKey, DownloadQueue};
    use libria_application::fakes::{
        FakeClock, FakeEngineDescription, FakeModelDownloader, FakeModelLibrary, FakeSystemMemory,
        gguf_abilities, gguf_chat_header,
    };
    use libria_application::ports::{
        DownloadError, InferenceError, LibraryError, Page, PageCursor,
    };
    use libria_application::use_cases::{
        self, FileChoice, FileJudge, FoundModels, RepositoryFiles,
    };
    use libria_domain::{
        AccessRefusal, Candidate, FileHeader, GitBlobSha1, HeaderFacts, Judgement, LocalModel,
        MaxTokens, MemoryFit, MemoryShortage, MissingFact, ModelFile, ModelFormat, ModelPackage,
        Reason, RemoteFile, RemoteModel, RemotePackage, Reply, RepositoryFacts, RepositoryId,
        Sha256, Timestamp, Title, Warning,
    };

    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn some_sha256() -> Sha256 {
        Sha256::from_hex(&"ab".repeat(32)).unwrap()
    }

    fn some_blob() -> GitBlobSha1 {
        GitBlobSha1::from_hex(&"cd".repeat(20)).unwrap()
    }

    fn gguf_file() -> ModelFile {
        ModelFile::new("qwen2.5-0.5b-instruct-q4_k_m.gguf", 4_000, some_sha256()).unwrap()
    }

    /// A GGUF file of 4,000 bytes.
    fn remote_file() -> RemotePackage {
        RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
            package: ModelPackage::new(ModelFormat::Gguf, vec![gguf_file()]).unwrap(),
        }
    }

    /// The four files of a small safetensors model.
    fn safetensors_files() -> Vec<ModelFile> {
        vec![
            ModelFile::new("model.safetensors", 3 * GIB, some_sha256()).unwrap(),
            ModelFile::new("config.json", 600, some_blob()).unwrap(),
            ModelFile::new("tokenizer.json", 7_000_000, some_blob()).unwrap(),
            ModelFile::new("tokenizer_config.json", 7_000, some_blob()).unwrap(),
        ]
    }

    fn safetensors() -> RemotePackage {
        RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-1.5B-Instruct").unwrap(),
            package: ModelPackage::new(ModelFormat::Safetensors, safetensors_files()).unwrap(),
        }
    }

    #[test]
    fn an_imported_model_crosses_with_its_path_name_format_size_time_and_origin() {
        let model = LocalModel::imported(
            "/home/me/models/qwen2.5-0.5b-instruct-q4_k_m.gguf",
            64,
            ModelFormat::Gguf,
            Timestamp::from_unix_millis(7_000),
        )
        .unwrap();

        let json = serde_json::to_value(LocalModelView::from(&model)).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "path": "/home/me/models/qwen2.5-0.5b-instruct-q4_k_m.gguf",
                "name": "qwen2.5-0.5b-instruct-q4_k_m.gguf",
                "format": "gguf",
                "sizeBytes": 64,
                "addedAt": 7_000,
                "missing": false,
                "origin": { "kind": "imported" },
            })
        );
    }

    #[test]
    fn a_safetensors_folder_crosses_named_after_its_folder_with_the_size_of_its_files() {
        let model = LocalModel::downloaded(
            "/data/models/Qwen/Qwen2.5-1.5B-Instruct",
            safetensors(),
            None,
            Timestamp::from_unix_millis(9_000),
        )
        .unwrap();

        let json = serde_json::to_value(LocalModelView::from(&model)).unwrap();

        assert_eq!(json["name"], "Qwen2.5-1.5B-Instruct");
        assert_eq!(json["format"], "safetensors");
        assert_eq!(json["sizeBytes"], 3 * GIB + 600 + 7_000_000 + 7_000);
        assert_eq!(json["origin"]["file"], "model.safetensors");
    }

    #[test]
    fn a_downloaded_model_crosses_with_its_repository_file_and_licence() {
        let mut model = LocalModel::downloaded(
            "/data/models/Qwen/Qwen2.5-0.5B-Instruct-GGUF/qwen2.5-0.5b-instruct-q4_k_m.gguf",
            remote_file(),
            Some("apache-2.0".to_owned()),
            Timestamp::from_unix_millis(9_000),
        )
        .unwrap();
        model.set_missing(true);

        let json = serde_json::to_value(LocalModelView::from(&model)).unwrap();

        assert_eq!(json["sizeBytes"], 4_000);
        assert_eq!(json["missing"], true);
        assert_eq!(
            json["origin"],
            serde_json::json!({
                "kind": "downloaded",
                "repository": "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
                "file": "qwen2.5-0.5b-instruct-q4_k_m.gguf",
                "licence": "apache-2.0",
            })
        );
    }

    /// What a search found of `repository`, a GGUF file and a safetensors
    /// model.
    fn found(repository: &str) -> RemoteModel {
        RemoteModel {
            repository: RepositoryId::new(repository).unwrap(),
            licence: Some("llama3.2".to_owned()),
            downloads: 120_000,
            formats: vec![ModelFormat::Gguf, ModelFormat::Safetensors],
            file_names: Vec::new(),
            facts: RepositoryFacts::default(),
        }
    }

    #[test]
    fn a_search_result_crosses_with_what_it_offers_in_each_format_and_its_verdict() {
        let mut model = found("bartowski/Llama-3.2-3B-Instruct-GGUF");
        model.facts.gguf.architecture = Some("llama".to_owned());
        model.facts.gated = true;
        let page = Page {
            items: vec![model],
            next: Some(PageCursor::new("20")),
        };

        let view = SearchPageView::new(
            page,
            |repository| format!("https://hub.example/{}", repository.as_str()),
            |model, format| FoundModels {
                architecture: model.architecture(format).map(str::to_owned),
                verdict: match format {
                    ModelFormat::Gguf => Verdict::Usable,
                    ModelFormat::Safetensors => {
                        Verdict::Unusable(Reason::AccessRefused(AccessRefusal::NoToken))
                    }
                },
            },
        );

        assert_eq!(
            serde_json::to_value(view).unwrap(),
            serde_json::json!({
                "models": [{
                    "repository": "bartowski/Llama-3.2-3B-Instruct-GGUF",
                    "author": "bartowski",
                    "name": "Llama-3.2-3B-Instruct-GGUF",
                    "licence": "llama3.2",
                    "downloads": 120_000,
                    "gated": true,
                    "offers": [
                        {
                            "format": "gguf",
                            "architecture": "llama",
                            "verdict": { "kind": "usable", "warnings": [] },
                        },
                        {
                            "format": "safetensors",
                            "architecture": null,
                            "verdict": {
                                "kind": "unusable",
                                "reason": {
                                    "code": "token_missing",
                                    "name": null,
                                    "neededBytes": null,
                                    "availableBytes": null,
                                },
                            },
                        },
                    ],
                    "pageUrl": "https://hub.example/bartowski/Llama-3.2-3B-Instruct-GGUF",
                }],
                "next": "20",
            })
        );
    }

    #[test]
    fn the_last_page_of_results_has_no_next_cursor() {
        let page = Page {
            items: Vec::new(),
            next: None,
        };

        let view = SearchPageView::new(
            page,
            |_| String::new(),
            |_, _| FoundModels {
                architecture: None,
                verdict: Verdict::Usable,
            },
        );

        assert_eq!(
            serde_json::to_value(view).unwrap(),
            serde_json::json!({ "models": [], "next": null })
        );
    }

    #[test]
    fn each_verdict_crosses_as_its_kind_with_what_the_page_says_of_it() {
        let shortage = MemoryShortage {
            needed_bytes: 48_000,
            available_bytes: 16_000,
        };
        let cases = [
            (
                Verdict::Usable,
                serde_json::json!({ "kind": "usable", "warnings": [] }),
            ),
            (
                Verdict::UsableWithWarnings(vec![Warning::VeryCoarseQuantization]),
                serde_json::json!({
                    "kind": "usable",
                    "warnings": ["very_coarse_quantization"],
                }),
            ),
            (
                Verdict::UsableWithWarnings(vec![
                    Warning::CoarseQuantization,
                    Warning::ReasoningModel,
                    Warning::TightMemory,
                ]),
                serde_json::json!({
                    "kind": "usable",
                    "warnings": ["coarse_quantization", "reasoning_model", "tight_memory"],
                }),
            ),
            (
                Verdict::Unusable(Reason::TooLarge(Some(shortage))),
                serde_json::json!({
                    "kind": "unusable",
                    "reason": {
                        "code": "not_enough_memory",
                        "name": null,
                        "neededBytes": 48_000,
                        "availableBytes": 16_000,
                    },
                }),
            ),
            (
                Verdict::Unusable(Reason::UnknownArchitecture("lfm3".to_owned())),
                serde_json::json!({
                    "kind": "unusable",
                    "reason": {
                        "code": "unsupported_architecture",
                        "name": "lfm3",
                        "neededBytes": null,
                        "availableBytes": null,
                    },
                }),
            ),
            (
                Verdict::NotJudged(vec![MissingFact::TensorTypes]),
                serde_json::json!({ "kind": "not_judged" }),
            ),
        ];

        for (verdict, json) in cases {
            let view = VerdictView::from(&verdict);
            assert_eq!(serde_json::to_value(view).unwrap(), json, "{verdict:?}");
        }
    }

    /// The choice of the GGUF file `name`, of `size_bytes`.
    fn gguf_choice(name: &str, size_bytes: u64, fit: Option<MemoryFit>) -> FileChoice {
        let file = ModelFile::new(name, size_bytes, some_sha256()).unwrap();
        FileChoice {
            package: ModelPackage::new(ModelFormat::Gguf, vec![file]).unwrap(),
            verdict: Verdict::Usable,
            memory_fit: fit,
            memory_needed: size_bytes + size_bytes / 5,
            partial_bytes: 0,
        }
    }

    #[test]
    fn a_repository_s_gguf_files_cross_with_their_size_quantization_checksum_fit_and_partial_bytes()
    {
        let mut first = gguf_choice("model-Q4_K_M.gguf", 4 * GIB, Some(MemoryFit::Fits));
        first.partial_bytes = 1_000;
        let files = RepositoryFiles {
            available_memory: Some(16 * GIB),
            files: vec![
                first,
                gguf_choice("model-F16.gguf", 14 * GIB, Some(MemoryFit::Tight)),
            ],
            suggestion: Suggestion::Model("model-Q4_K_M.gguf".to_owned()),
            set_aside: vec![Judgement {
                candidate: Candidate::in_repository(&[ModelFile::new(
                    "mmproj-F16.gguf",
                    GIB,
                    some_sha256(),
                )
                .unwrap()])
                .remove(0),
                verdict: Verdict::Unusable(Reason::CompanionFile),
            }],
        };

        let json = serde_json::to_value(RepositoryFilesView::from(&files)).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "availableMemory": 16 * GIB,
                "files": [
                    {
                        "name": "model-Q4_K_M.gguf",
                        "format": "gguf",
                        "sizeBytes": 4 * GIB,
                        "quantization": "Q4_K_M",
                        "quality": "balanced",
                        "verdict": { "kind": "usable", "warnings": [] },
                        "worthChecking": false,
                        "memoryFit": "fits",
                        "memoryNeeded": 4 * GIB + 4 * GIB / 5,
                        "partialBytes": 1_000,
                        "files": [{
                            "name": "model-Q4_K_M.gguf",
                            "sizeBytes": 4 * GIB,
                            "checksum": { "kind": "sha256", "hex": "ab".repeat(32) },
                        }],
                    },
                    {
                        "name": "model-F16.gguf",
                        "format": "gguf",
                        "sizeBytes": 14 * GIB,
                        "quantization": "F16",
                        "quality": "unquantized",
                        "verdict": { "kind": "usable", "warnings": [] },
                        "worthChecking": false,
                        "memoryFit": "tight",
                        "memoryNeeded": 14 * GIB + 14 * GIB / 5,
                        "partialBytes": 0,
                        "files": [{
                            "name": "model-F16.gguf",
                            "sizeBytes": 14 * GIB,
                            "checksum": { "kind": "sha256", "hex": "ab".repeat(32) },
                        }],
                    },
                ],
                "suggestion": { "kind": "model", "name": "model-Q4_K_M.gguf" },
                "setAside": [{
                    "name": "mmproj-F16.gguf",
                    "format": "gguf",
                    "sizeBytes": GIB,
                    "reason": {
                        "code": "companion_file",
                        "name": null,
                        "neededBytes": null,
                        "availableBytes": null,
                    },
                }],
            })
        );
    }

    #[test]
    fn a_safetensors_model_crosses_as_one_unquantized_choice_with_each_of_its_files() {
        let choice = FileChoice {
            package: safetensors().package,
            verdict: Verdict::Usable,
            memory_fit: Some(MemoryFit::TooLarge),
            memory_needed: 3 * GIB + 3 * GIB / 5,
            partial_bytes: 0,
        };

        let json = serde_json::to_value(FileChoiceView::from(&choice)).unwrap();

        assert_eq!(json["name"], "model.safetensors");
        assert_eq!(json["format"], "safetensors");
        assert_eq!(json["quantization"], serde_json::Value::Null);
        assert_eq!(json["quality"], "unquantized");
        assert_eq!(json["memoryFit"], "too_large");
        assert_eq!(json["files"].as_array().unwrap().len(), 4);
        assert_eq!(
            json["files"][1],
            serde_json::json!({
                "name": "config.json",
                "sizeBytes": 600,
                "checksum": { "kind": "git_blob_sha1", "hex": "cd".repeat(20) },
            })
        );
    }

    #[test]
    fn each_suggestion_crosses_as_its_kind() {
        let cases = [
            (
                Suggestion::Model("model-Q4_K_M.gguf".to_owned()),
                serde_json::json!({ "kind": "model", "name": "model-Q4_K_M.gguf" }),
            ),
            (
                Suggestion::NoneFits {
                    wanted_bytes: 14 * GIB,
                },
                serde_json::json!({ "kind": "none_fits", "wantedMemory": 14 * GIB }),
            ),
            (
                Suggestion::NotKnown,
                serde_json::json!({ "kind": "not_known" }),
            ),
        ];

        for (suggestion, json) in cases {
            let view = SuggestionView::from(&suggestion);
            assert_eq!(serde_json::to_value(view).unwrap(), json);
        }
    }

    #[test]
    fn a_file_said_to_be_coarse_crosses_as_worth_checking() {
        let coarse = |name| {
            let view = FileChoiceView::from(&gguf_choice(name, GIB, None));
            (view.quality, view.worth_checking)
        };

        assert_eq!(
            coarse("model-IQ1_S.gguf"),
            (Some(QualityView::VeryCoarse), true)
        );
        assert_eq!(
            coarse("model-UD-Q2_K_XL.gguf"),
            (Some(QualityView::Coarse), true)
        );
        assert_eq!(coarse("model-Q8_0.gguf"), (Some(QualityView::Fine), false));
        assert_eq!(coarse("model.gguf"), (None, false));
    }

    #[test]
    fn each_memory_fit_crosses_as_its_snake_case_name_and_an_unknown_one_as_null() {
        let cases = [
            (Some(MemoryFit::Fits), serde_json::json!("fits")),
            (Some(MemoryFit::Tight), serde_json::json!("tight")),
            (Some(MemoryFit::TooLarge), serde_json::json!("too_large")),
            (None, serde_json::Value::Null),
        ];

        for (fit, json) in cases {
            let view = FileChoiceView::from(&gguf_choice("model.gguf", 1, fit));
            assert_eq!(serde_json::to_value(view).unwrap()["memoryFit"], json);
        }
    }

    /// The downloads of a queue where [`remote_file`] was asked for with
    /// 1,500 bytes on disk, after `change` was made to it.
    fn download_views(change: impl FnOnce(&mut DownloadQueue)) -> Vec<serde_json::Value> {
        let on_disk = RemoteFile {
            repository: remote_file().repository,
            file: gguf_file(),
        };
        let downloader = FakeModelDownloader::default().with_partial_file(&on_disk, 1_500);
        let mut queue = DownloadQueue::new();
        use_cases::request_download(
            &mut queue,
            &downloader,
            remote_file(),
            Some("apache-2.0".to_owned()),
        );
        change(&mut queue);
        queue
            .downloads()
            .map(|download| serde_json::to_value(DownloadView::from(download)).unwrap())
            .collect()
    }

    #[test]
    fn a_download_crosses_with_its_file_progress_licence_and_state() {
        let views = download_views(|_| {});

        assert_eq!(
            views,
            [serde_json::json!({
                "repository": "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
                "file": "qwen2.5-0.5b-instruct-q4_k_m.gguf",
                "format": "gguf",
                "fileCount": 1,
                "sizeBytes": 4_000,
                "downloadedBytes": 1_500,
                "licence": "apache-2.0",
                "state": "queued",
                "failure": null,
                "refusal": null,
            })]
        );
    }

    #[test]
    fn each_download_state_crosses_as_its_lowercase_name() {
        let key = DownloadKey::of(&remote_file());
        let downloading = download_views(|queue| {
            queue.start_next();
        });
        let paused = download_views(|queue| queue.pause(&key));

        assert_eq!(downloading[0]["state"], "downloading");
        assert_eq!(paused[0]["state"], "paused");
    }

    #[test]
    fn a_download_stopped_because_its_model_cannot_be_run_crosses_as_refused_with_the_reason() {
        let file = remote_file().files().next().unwrap();
        let unreadable = FileHeader::Read(HeaderFacts {
            tensor_types: vec![142],
            ..gguf_chat_header()
        });
        let mut downloader = FakeModelDownloader::default().serving_header(&file, unreadable);
        let views = download_views(|queue| {
            let job = queue.start_next().unwrap();
            let judge = FileJudge {
                engine: &FakeEngineDescription::new(gguf_abilities()),
                memory: &FakeSystemMemory::unknown(),
            };
            let finished = use_cases::run_download(&mut downloader, &judge, job, &mut |_| {});
            use_cases::finish_download(
                queue,
                &mut downloader,
                &mut FakeModelLibrary::default(),
                &FakeClock::default(),
                finished,
            )
            .unwrap();
        });

        assert_eq!(views[0]["state"], "refused");
        assert_eq!(views[0]["failure"], serde_json::Value::Null);
        assert_eq!(views[0]["downloadedBytes"], 0);
        assert_eq!(
            views[0]["refusal"],
            serde_json::json!({
                "code": "unsupported_quantization",
                "name": "142",
                "neededBytes": null,
                "availableBytes": null,
            })
        );
    }

    #[test]
    fn a_model_s_failure_crosses_with_what_its_message_and_a_bug_report_need() {
        let shortage = MemoryShortage {
            needed_bytes: 9_000,
            available_bytes: 4_000,
        };
        let cases: [(ApplicationError, serde_json::Value); 4] = [
            (
                InferenceError::from(Reason::TooLarge(Some(shortage))).into(),
                serde_json::json!({
                    "code": "not_enough_memory",
                    "name": null,
                    "neededBytes": 9_000,
                    "availableBytes": 4_000,
                    "details": null,
                }),
            ),
            (
                InferenceError::Unusable {
                    reason: Reason::DamagedFile,
                    details: Some("corrupted or incomplete".to_owned()),
                }
                .into(),
                serde_json::json!({
                    "code": "damaged_file",
                    "name": null,
                    "neededBytes": null,
                    "availableBytes": null,
                    "details": "corrupted or incomplete",
                }),
            ),
            (
                LibraryError::Unusable(Reason::UnknownTensorType("145".to_owned())).into(),
                serde_json::json!({
                    "code": "unsupported_quantization",
                    "name": "145",
                    "neededBytes": null,
                    "availableBytes": null,
                    "details": null,
                }),
            ),
            (
                InferenceError::EngineCrashed("signal: 11".to_owned()).into(),
                serde_json::json!({
                    "code": "engine_failure",
                    "name": null,
                    "neededBytes": null,
                    "availableBytes": null,
                    "details": "signal: 11",
                }),
            ),
        ];

        for (error, expected) in cases {
            let view = ModelFailureView::from(&error);

            assert_eq!(serde_json::to_value(&view).unwrap(), expected, "{error:?}");
        }
    }

    #[test]
    fn a_model_s_failure_names_what_its_reason_does() {
        let name = || "some name".to_owned();
        for reason in [
            Reason::MissingFiles(Some(name())),
            Reason::UnknownArchitecture(name()),
            Reason::NotChatModel(name()),
            Reason::UnsupportedQuantization(name()),
            Reason::UnknownTensorType(name()),
        ] {
            let view = ModelFailureView::from(&InferenceError::from(reason.clone()).into());

            assert_eq!(view.name, Some(name()), "{reason:?}");
        }
    }

    #[test]
    fn a_name_read_in_a_file_is_shown_only_as_a_short_line() {
        // The file may be anyone's, its names as long as a header can be.
        let name = format!("mamba\n\u{1b}[31m{}", "x".repeat(1_000));
        let error = InferenceError::from(Reason::UnknownArchitecture(name));

        let view = ModelFailureView::from(&error.into());

        let shown = view.name.unwrap();
        assert!(shown.starts_with("mamba[31mxxx"), "{shown}");
        assert_eq!(shown.chars().count(), LONGEST_NAME);
    }

    #[test]
    fn a_load_s_failure_says_beside_it_whether_the_model_before_is_kept() {
        let view = LoadFailureView {
            failure: ErrorCode::ModelNotFound.into(),
            model_kept: true,
        };

        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            serde_json::json!({
                "code": "model_not_found",
                "name": null,
                "neededBytes": null,
                "availableBytes": null,
                "details": null,
                "modelKept": true,
            })
        );
    }

    #[test]
    fn a_failure_crosses_as_its_code_with_the_numbers_its_message_needs() {
        let cases = [
            (
                ApplicationError::NotEnoughDiskSpace {
                    needed_bytes: 4_000,
                    available_bytes: 1_000,
                },
                serde_json::json!({
                    "code": "not_enough_disk_space",
                    "neededBytes": 4_000,
                    "availableBytes": 1_000,
                    "retryAfterSeconds": null,
                }),
            ),
            (
                DownloadError::RateLimited {
                    retry_after: Some(Duration::from_millis(90_500)),
                }
                .into(),
                serde_json::json!({
                    "code": "rate_limited",
                    "neededBytes": null,
                    "availableBytes": null,
                    "retryAfterSeconds": 91,
                }),
            ),
            (
                DownloadError::AccessRefused(AccessRefusal::TermsNotAccepted).into(),
                serde_json::json!({
                    "code": "terms_not_accepted",
                    "neededBytes": null,
                    "availableBytes": null,
                    "retryAfterSeconds": null,
                }),
            ),
        ];

        for (error, json) in cases {
            assert_eq!(
                serde_json::to_value(FailureView::from(&error)).unwrap(),
                json,
                "{error:?}"
            );
        }
    }

    fn download_request(repository: &str, name: &str, sha256: &str) -> DownloadRequestView {
        DownloadRequestView {
            repository: repository.to_owned(),
            format: FormatView::Gguf,
            files: vec![PackageFileView {
                name: name.to_owned(),
                size_bytes: 4_000,
                checksum: ChecksumView::Sha256 {
                    hex: sha256.to_owned(),
                },
            }],
            licence: Some("apache-2.0".to_owned()),
        }
    }

    #[test]
    fn a_download_request_from_the_page_names_the_catalogue_s_file() {
        let json = serde_json::json!({
            "repository": "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
            "format": "gguf",
            "files": [{
                "name": "qwen2.5-0.5b-instruct-q4_k_m.gguf",
                "sizeBytes": 4_000,
                "checksum": { "kind": "sha256", "hex": "ab".repeat(32) },
            }],
            "licence": "apache-2.0",
        });

        let request: DownloadRequestView = serde_json::from_value(json).unwrap();

        assert_eq!(request.package(), Ok(remote_file()));
        assert_eq!(request.licence.as_deref(), Some("apache-2.0"));
    }

    #[test]
    fn a_download_request_for_a_safetensors_model_names_each_of_its_files() {
        let choice = FileChoiceView::from(&FileChoice {
            package: safetensors().package,
            verdict: Verdict::Usable,
            memory_fit: None,
            memory_needed: 0,
            partial_bytes: 0,
        });
        let request = DownloadRequestView {
            repository: "Qwen/Qwen2.5-1.5B-Instruct".to_owned(),
            format: choice.format,
            files: choice.files,
            licence: None,
        };

        assert_eq!(request.package(), Ok(safetensors()));
    }

    #[test]
    fn a_download_request_naming_nothing_valid_is_refused_with_its_code() {
        let sha256 = "ab".repeat(32);
        let mut no_file = download_request("Qwen/Qwen", "model.gguf", &sha256);
        no_file.files.clear();
        let cases = [
            (
                download_request("no-slash", "model.gguf", &sha256),
                ErrorCode::RepositoryNotFound,
            ),
            (
                download_request("Qwen/Qwen", "  ", &sha256),
                ErrorCode::RemoteFileNotFound,
            ),
            (
                download_request("Qwen/Qwen", "model.gguf", "not hex"),
                ErrorCode::Internal,
            ),
            (no_file, ErrorCode::Internal),
        ];

        for (request, code) in cases {
            assert_eq!(request.package(), Err(code));
        }
    }

    #[test]
    fn a_download_key_from_the_page_names_a_repository_s_file() {
        assert_eq!(
            parse_key(
                "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
                "qwen2.5-0.5b-instruct-q4_k_m.gguf"
            ),
            Ok(DownloadKey::of(&remote_file()))
        );
        assert_eq!(
            parse_key("no-slash", "model.gguf"),
            Err(ErrorCode::RepositoryNotFound)
        );
    }

    fn some_id() -> ConversationId {
        ConversationId::from_uuid(Uuid::from_u128(0x67e5_5044_10b1_426f_9247_bb68_0e5f_e0c8))
    }

    /// A conversation where the user asked twice and the second reply was
    /// stopped early.
    fn conversation_with_an_interrupted_reply() -> Conversation {
        let now = Timestamp::from_unix_millis(1_000);
        let mut conversation = Conversation::new(some_id(), now);
        conversation.add_user_message("Hi", now).unwrap();
        conversation.start_reply().unwrap();
        conversation.complete_reply("Hello!", now).unwrap();
        conversation
            .add_user_message("Tell me a story", now)
            .unwrap();
        conversation.start_reply().unwrap();
        conversation
            .interrupt_reply("Once upon", Interruption::Stopped, now)
            .unwrap();
        conversation
    }

    fn view(role: RoleView, text: &str, interruption: Option<InterruptionView>) -> MessageView {
        MessageView {
            role,
            text: text.to_owned(),
            reasoning: None,
            interruption,
        }
    }

    #[test]
    fn a_view_lists_each_message_with_its_role_text_and_interruption() {
        let conversation = conversation_with_an_interrupted_reply();

        assert_eq!(
            ConversationView::new(&conversation, GenerationState::Idle).messages,
            [
                view(RoleView::User, "Hi", None),
                view(RoleView::Assistant, "Hello!", None),
                view(RoleView::User, "Tell me a story", None),
                view(
                    RoleView::Assistant,
                    "Once upon",
                    Some(InterruptionView::Stopped)
                ),
            ]
        );
    }

    #[test]
    fn a_view_carries_the_conversation_s_id_title_and_state() {
        let conversation = conversation_with_an_interrupted_reply();

        let view = ConversationView::new(&conversation, GenerationState::Queued);

        assert_eq!(view.id, "67e55044-10b1-426f-9247-bb680e5fe0c8");
        assert_eq!(view.title.as_deref(), Some("Hi"));
        assert_eq!(view.state, GenerationStateView::Queued);
    }

    #[test]
    fn a_view_crosses_to_the_frontend_in_the_shape_it_expects() {
        let view = ConversationView {
            id: "67e55044-10b1-426f-9247-bb680e5fe0c8".to_owned(),
            title: None,
            state: GenerationStateView::Generating,
            thinking: ThinkingChoiceView {
                enabled: false,
                effort: ReasoningEffortView::High,
                limit: ReasoningLimitView::Long,
            },
            messages: vec![
                MessageView {
                    reasoning: Some("A story.".to_owned()),
                    ..view(RoleView::Assistant, "Once upon", None)
                },
                view(RoleView::Assistant, "Once", Some(InterruptionView::Stopped)),
                view(
                    RoleView::Assistant,
                    "Once",
                    Some(InterruptionView::MaxTokens { tokens: 2_048 }),
                ),
                view(
                    RoleView::Assistant,
                    "Once",
                    Some(InterruptionView::FullContext { tokens: 4_096 }),
                ),
            ],
        };
        let cut = |interruption: serde_json::Value| {
            serde_json::json!({
                "role": "assistant",
                "text": "Once",
                "reasoning": null,
                "interruption": interruption,
            })
        };

        assert_eq!(
            serde_json::to_value(view).unwrap(),
            serde_json::json!({
                "id": "67e55044-10b1-426f-9247-bb680e5fe0c8",
                "title": null,
                "state": "generating",
                "thinking": { "enabled": false, "effort": "high", "limit": "long" },
                "messages": [
                    {
                        "role": "assistant",
                        "text": "Once upon",
                        "reasoning": "A story.",
                        "interruption": null,
                    },
                    cut(serde_json::json!({ "kind": "stopped" })),
                    cut(serde_json::json!({ "kind": "max_tokens", "tokens": 2048 })),
                    cut(serde_json::json!({ "kind": "full_context", "tokens": 4096 })),
                ]
            })
        );
    }

    #[test]
    fn a_view_carries_the_reasoning_the_limit_met_and_the_choice_to_think() {
        let now = Timestamp::from_unix_millis(1_000);
        let mut conversation = Conversation::new(some_id(), now);
        let chosen = ThinkingChoice {
            enabled: false,
            effort: ReasoningEffort::Medium,
            limit: ReasoningLimit::Short,
        };
        conversation.set_thinking(chosen);
        conversation.add_user_message("Hi", now).unwrap();
        conversation.start_reply().unwrap();
        let cut = Reply {
            reasoning: "The user greets me.".to_owned(),
            answer: "Hel".to_owned(),
        };
        conversation
            .interrupt_reply(cut, Interruption::MaxTokens(16), now)
            .unwrap();

        let view = ConversationView::new(&conversation, GenerationState::Idle);

        assert_eq!(ThinkingChoice::from(view.thinking), chosen);
        assert_eq!(
            view.messages[1],
            MessageView {
                role: RoleView::Assistant,
                text: "Hel".to_owned(),
                reasoning: Some("The user greets me.".to_owned()),
                interruption: Some(InterruptionView::MaxTokens { tokens: 16 }),
            }
        );
    }

    #[test]
    fn a_piece_of_a_reply_and_the_thinking_controls_cross_in_the_shape_the_page_expects() {
        assert_eq!(
            serde_json::to_value(ChunkView::new(ReplyPart::Reasoning, "Hmm")).unwrap(),
            serde_json::json!({ "part": "reasoning", "text": "Hmm" })
        );
        assert_eq!(
            serde_json::to_value(ChunkView::new(ReplyPart::Answer, "Hi")).unwrap(),
            serde_json::json!({ "part": "answer", "text": "Hi" })
        );
        let controls = ThinkingControls {
            can_be_turned_off: true,
            can_be_ended: true,
            efforts: vec![ReasoningEffort::Low, ReasoningEffort::High],
        };
        let settings = ModelSettings {
            context_tokens: 65_536,
            trained_tokens: None,
            reasons: true,
            sampling: Vec::new(),
        };
        let view = |controls: &ThinkingControls, settings: &ModelSettings| {
            let choices = ReplyChoices::default();
            let view = ThinkingControlsView::new(controls.clone(), Some(settings), &choices);
            serde_json::to_value(view).unwrap()
        };
        assert_eq!(
            view(&controls, &settings),
            serde_json::json!({
                "canBeTurnedOff": true,
                "canBeEnded": true,
                "efforts": ["low", "high"],
                "limits": [
                    { "limit": "short", "tokens": 1024 },
                    { "limit": "medium", "tokens": 2048 },
                    { "limit": "long", "tokens": 4096 },
                ],
            })
        );

        // No length to choose for a model that does not think, or that cannot
        // be ended.
        let never_ended = ThinkingControls {
            can_be_ended: false,
            ..controls.clone()
        };
        let plain = ModelSettings {
            reasons: false,
            ..settings.clone()
        };
        assert_eq!(
            view(&never_ended, &settings)["limits"],
            serde_json::json!([])
        );
        assert_eq!(view(&controls, &plain)["limits"], serde_json::json!([]));
    }

    #[test]
    fn a_summary_view_carries_the_id_title_update_time_and_state() {
        let summary = ConversationSummary {
            id: some_id(),
            title: Some(Title::new("Greetings").unwrap()),
            updated_at: Timestamp::from_unix_millis(5_000),
        };

        assert_eq!(
            serde_json::to_value(ConversationSummaryView::new(
                &summary,
                GenerationState::Generating
            ))
            .unwrap(),
            serde_json::json!({
                "id": "67e55044-10b1-426f-9247-bb680e5fe0c8",
                "title": "Greetings",
                "updatedAt": 5_000,
                "state": "generating"
            })
        );
    }

    #[test]
    fn each_generation_state_crosses_as_its_lowercase_name() {
        let cases = [
            (GenerationState::Idle, "idle"),
            (GenerationState::Queued, "queued"),
            (GenerationState::Generating, "generating"),
        ];

        for (state, name) in cases {
            assert_eq!(
                serde_json::to_value(GenerationStateView::from(state)).unwrap(),
                name
            );
        }
    }

    #[test]
    fn a_startup_problem_crosses_as_its_kind_and_path() {
        let problems = [
            StartupProblemView::DataFolder {
                path: "/data/org.libria.desktop".to_owned(),
            },
            StartupProblemView::Database {
                path: "/data/org.libria.desktop/libria.db".to_owned(),
            },
        ];

        let json: Vec<_> = problems
            .into_iter()
            .map(|problem| serde_json::to_value(problem).unwrap())
            .collect();

        assert_eq!(
            json,
            [
                serde_json::json!({
                    "problem": "data_folder",
                    "path": "/data/org.libria.desktop",
                }),
                serde_json::json!({
                    "problem": "database",
                    "path": "/data/org.libria.desktop/libria.db",
                }),
            ]
        );
    }

    #[test]
    fn a_state_change_crosses_as_the_conversation_id_and_its_state() {
        let change = StateChange {
            conversation: some_id(),
            state: GenerationState::Queued,
        };

        assert_eq!(
            serde_json::to_value(StateChangeView::from(change)).unwrap(),
            serde_json::json!({
                "conversationId": "67e55044-10b1-426f-9247-bb680e5fe0c8",
                "state": "queued"
            })
        );
    }

    #[test]
    fn what_a_loaded_model_runs_with_crosses_with_where_each_value_comes_from() {
        let value = |setting, value, source| SamplingValue {
            setting,
            value,
            source,
        };
        let settings = ModelSettings {
            context_tokens: 32_768,
            trained_tokens: Some(262_144),
            reasons: false,
            sampling: vec![
                value(SamplingSetting::Temperature, 0.5, SettingSource::User),
                value(SamplingSetting::TopK, 20.0, SettingSource::Model),
                value(SamplingSetting::TopP, 0.75, SettingSource::Default),
                value(SamplingSetting::MinP, 0.0, SettingSource::Default),
            ],
        };

        let view = ModelSettingsView::new(&settings, &ReplyChoices::default());

        assert_eq!(
            serde_json::to_value(view).unwrap(),
            serde_json::json!({
                "contextTokens": 32_768,
                "trainedTokens": 262_144,
                "replyTokens": 8_192,
                "sampling": [
                    { "setting": "temperature", "value": 0.5, "source": "user" },
                    { "setting": "top_k", "value": 20.0, "source": "model" },
                    { "setting": "top_p", "value": 0.75, "source": "default" },
                    { "setting": "min_p", "value": 0.0, "source": "default" },
                ],
            })
        );
    }

    #[test]
    fn the_room_a_conversation_takes_crosses_with_whether_to_warn() {
        let used = ContextUse {
            tokens: 13_000,
            window: 16_384,
            longest_reply: MaxTokens::new(4_096).unwrap(),
        };

        assert_eq!(
            serde_json::to_value(ContextUseView::new(some_id(), used)).unwrap(),
            serde_json::json!({
                "conversationId": "67e55044-10b1-426f-9247-bb680e5fe0c8",
                "tokens": 13_000,
                "window": 16_384,
                "nearlyFull": true
            })
        );
    }

    #[test]
    fn an_id_sent_to_the_frontend_comes_back_as_the_same_id() {
        assert_eq!(parse_id(&id_text(some_id())), Ok(some_id()));
    }

    #[test]
    fn text_that_is_not_an_id_names_no_conversation() {
        for text in ["", "42", "not-a-uuid"] {
            assert_eq!(parse_id(text), Err(ErrorCode::ConversationNotFound));
        }
    }

    #[test]
    fn the_frontend_limits_a_title_to_the_domain_s_length() {
        // Read at compile time, so this test is rebuilt when api.ts changes.
        let api = include_str!("../../src/lib/api.ts");
        let declaration = format!("TITLE_MAX_CHARS = {}", Title::MAX_CHARS);

        assert!(
            api.contains(&declaration),
            "src/lib/api.ts must declare `{declaration}`"
        );
    }

    #[test]
    fn the_frontend_listens_to_the_download_and_library_events_under_the_same_names() {
        // Read at compile time, so this test is rebuilt when api.ts changes.
        let api = include_str!("../../src/lib/api.ts");

        for event in [DOWNLOADS_EVENT, LIBRARY_EVENT] {
            assert!(
                api.contains(&format!("'{event}'")),
                "src/lib/api.ts must listen to '{event}'"
            );
        }
    }

    #[test]
    fn the_frontend_listens_to_the_events_of_a_conversation_under_the_same_names() {
        // Read at compile time, so this test is rebuilt when api.ts changes.
        let api = include_str!("../../src/lib/api.ts");

        for event in [GENERATION_STATE_EVENT, CONTEXT_USE_EVENT] {
            assert!(
                api.contains(&format!("'{event}'")),
                "src/lib/api.ts must listen to '{event}'"
            );
        }
    }
}
