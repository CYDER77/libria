//! The census written out: a report for people (Markdown) and a table
//! with one line per repository and format (CSV).

use std::collections::BTreeMap;

use libria_domain::{MissingFact, ModelFormat, Reason, Verdict, Warning};

use crate::census::{Census, HeaderRead, List, Row};

/// The reasons, in the order of the checks: their code in the table and
/// their name in the report.
const REASONS: [(&str, &str); 11] = [
    ("companion_file", "Companion file"),
    ("missing_files", "Missing files"),
    ("damaged_file", "Damaged file"),
    ("not_chat_model", "Not a chat model"),
    ("unknown_architecture", "Unknown architecture"),
    (
        "unsupported_quantization",
        "Safetensors quantization not supported",
    ),
    ("unknown_tensor_type", "Unknown tensor type"),
    ("no_chat_template", "No chat template"),
    ("unsupported_chat_template", "Chat template not supported"),
    ("gated", "Gated repository"),
    ("too_large", "Too large for this machine"),
];

/// The warnings, in the order they are given: code and name.
const WARNINGS: [(Warning, &str, &str); 4] = [
    (
        Warning::VeryCoarseQuantization,
        "very_coarse_quantization",
        "Very coarse quantization",
    ),
    (
        Warning::CoarseQuantization,
        "coarse_quantization",
        "Coarse quantization",
    ),
    (
        Warning::ReasoningModel,
        "reasoning_model",
        "Reasoning model",
    ),
    (Warning::TightMemory, "tight_memory", "Tight memory"),
];

/// The facts a verdict may lack: code and name.
const MISSING_FACTS: [(MissingFact, &str, &str); 5] = [
    (MissingFact::Files, "files", "Files"),
    (MissingFact::Architecture, "architecture", "Architecture"),
    (MissingFact::TensorTypes, "tensor_types", "Tensor types"),
    (MissingFact::ChatTemplate, "chat_template", "Chat template"),
    (MissingFact::Access, "access", "Access"),
];

/// How many of the architectures no engine runs the report names.
const ARCHITECTURES_NAMED: usize = 20;

/// A gibibyte, in bytes.
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// The census as a Markdown report: what was judged and against what, the
/// share of each verdict, reason and warning per format, the watch list,
/// and the method.
pub(crate) fn markdown(census: &Census) -> String {
    let mut lines = header(census);
    lines.extend(verdicts(census));
    lines.extend(headers(census));
    lines.extend(reasons(census));
    lines.extend(warnings(census));
    lines.extend(missing_facts(census));
    lines.extend(unknown_architectures(census));
    lines.extend(watchlist(census));
    lines.extend(unread(census));
    lines.extend(method(census.deep));
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// The title, and what was judged against what.
fn header(census: &Census) -> Vec<String> {
    let mut lines = vec![
        format!("# Compatibility census, {}", census.date),
        String::new(),
        "How many of the hub's most downloaded models LibrIA can run, judged by the".to_owned(),
        "verdict the app uses (`libria_domain::judge`) from the facts the hub gives,".to_owned(),
        if census.deep {
            "then, for GGUF, from the header of each repository's best file. Written by".to_owned()
        } else {
            "before anything is downloaded. Written by".to_owned()
        },
        format!(
            "`just census{}`; the table of every repository is [{name}.csv]({name}.csv).",
            if census.deep { " --deep" } else { "" },
            name = census.file_name()
        ),
        String::new(),
        format!("- Commit: {}", census.commit),
        "- Engines:".to_owned(),
    ];
    for engine in &census.engines {
        lines.push(format!(
            "  - {}: {}, {} chat architectures, {} known as no chat model's, {} tensor types",
            format_name(engine.format),
            engine.engine,
            engine.chat_architectures.len(),
            engine.not_chat_architectures.len(),
            engine.tensor_types.len()
        ));
    }
    let whose = if census.memory_is_the_machine_s {
        "the memory of the machine that ran the census"
    } else {
        "asked for with --memory-gib"
    };
    lines.push(format!(
        "- Memory: {:.1} GiB, {whose}",
        to_f64(census.memory_bytes) / GIB
    ));
    lines.push(format!(
        "- Lists: the {top} most downloaded GGUF repositories and the {top} most downloaded \
         safetensors repositories, as Discover lists them, then the watch list \
         (compat/watchlist.toml), apart.",
        top = census.top
    ));
    lines
}

/// Whether a verdict is of one kind.
type IsVerdict = fn(&Verdict) -> bool;

/// The share of each verdict, per list.
fn verdicts(census: &Census) -> Vec<String> {
    let kinds: [(&str, IsVerdict); 4] = [
        ("Usable", |verdict| matches!(verdict, Verdict::Usable)),
        ("Usable with warnings", |verdict| {
            matches!(verdict, Verdict::UsableWithWarnings(_))
        }),
        ("Unusable", |verdict| {
            matches!(verdict, Verdict::Unusable(_))
        }),
        ("Not judged", |verdict| {
            matches!(verdict, Verdict::NotJudged(_))
        }),
    ];
    let mut lines = section("Verdicts", "Verdict", "");
    for (name, is) in kinds {
        lines.push(counts_line(census, name, |row| is(&row.verdict())));
    }
    let [gguf, safetensors, both] = totals(census);
    lines.push(format!("| Total | {gguf} | {safetensors} | {both} |"));
    lines
}

/// What reading the header of each GGUF repository's best file changed, in
/// the list of the most downloaded; nothing for a census that read none.
fn headers(census: &Census) -> Vec<String> {
    if !census.deep {
        return Vec::new();
    }
    let rows = || census.rows.iter().filter(|row| row.list == List::TopGguf);
    let count = |is: fn(&HeaderRead) -> bool| rows().filter(|row| is(&row.header)).count();
    let changed: Vec<(&Row, &Verdict)> = rows()
        .filter_map(|row| match &row.header {
            HeaderRead::Read { hub_verdict } => Some((row, hub_verdict)),
            HeaderRead::NotAsked | HeaderRead::TooLong => None,
        })
        .filter(|(row, hub_verdict)| row.verdict() != **hub_verdict)
        .collect();
    let mut lines = vec![
        String::new(),
        "## What the headers changed".to_owned(),
        String::new(),
        "In the GGUF list, each repository judged by the header of its best file, against"
            .to_owned(),
        "the verdict the hub's facts alone give that file.".to_owned(),
        String::new(),
        format!(
            "Headers read: {}. Too long to read: {}. Not asked for: {}.",
            count(|header| matches!(header, HeaderRead::Read { .. })),
            count(|header| *header == HeaderRead::TooLong),
            count(|header| *header == HeaderRead::NotAsked),
        ),
        format!("Verdicts changed: {}.", changed.len()),
        String::new(),
        "| Repository | File | From the hub's facts | From the header |".to_owned(),
        "|---|---|---|---|".to_owned(),
    ];
    for (row, hub_verdict) in changed {
        lines.push(format!(
            "| {} | {} | {} | {} |",
            row.repository.as_str(),
            cell(best_file(row)),
            cell(&describe(hub_verdict)),
            cell(&describe(&row.verdict()))
        ));
    }
    lines
}

/// The name of the best file of `row`'s repository, or nothing when it has
/// none.
fn best_file(row: &Row) -> &str {
    row.best.as_ref().map_or("", |best| best.candidate.name())
}

/// The share of repositories each reason makes unusable, per list.
fn reasons(census: &Census) -> Vec<String> {
    let mut lines = section(
        "Reasons",
        "Reason",
        "Why the unusable repositories are: the first reason checked, in this order.",
    );
    for (code, name) in REASONS {
        lines.push(counts_line(census, name, |row| {
            matches!(row.verdict(), Verdict::Unusable(reason) if reason_code(&reason).0 == code)
        }));
    }
    lines
}

/// The share of repositories each warning goes with, per list.
fn warnings(census: &Census) -> Vec<String> {
    let mut lines = section(
        "Warnings",
        "Warning",
        "What the usable repositories come with.",
    );
    for (warning, _, name) in WARNINGS {
        lines.push(counts_line(census, name, |row| {
            matches!(row.verdict(), Verdict::UsableWithWarnings(given) if given.contains(&warning))
        }));
    }
    lines
}

/// The share of repositories not judged for want of each fact, per list.
fn missing_facts(census: &Census) -> Vec<String> {
    let mut lines = section(
        "Facts not known",
        "Fact",
        "What the repositories not judged lack.",
    );
    for (fact, _, name) in MISSING_FACTS {
        lines.push(counts_line(
            census,
            name,
            |row| matches!(row.verdict(), Verdict::NotJudged(missing) if missing.contains(&fact)),
        ));
    }
    lines
}

/// The architectures no engine runs that make the most repositories
/// unusable, in the lists of the most downloaded.
fn unknown_architectures(census: &Census) -> Vec<String> {
    let mut counts: BTreeMap<(String, &str), usize> = BTreeMap::new();
    for row in top_rows(census) {
        if let Verdict::Unusable(Reason::UnknownArchitecture(name)) = row.verdict() {
            *counts.entry((name, format_name(row.format))).or_default() += 1;
        }
    }
    let mut counted: Vec<_> = counts.into_iter().collect();
    // Most often first; the map already sorted equals by name.
    counted.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    let mut lines = vec![
        String::new(),
        "## Architectures no engine runs".to_owned(),
        String::new(),
        format!(
            "The {ARCHITECTURES_NAMED} that make the most repositories unusable, most often first."
        ),
        String::new(),
        "| Architecture | Format | Repositories |".to_owned(),
        "|---|---|---|".to_owned(),
    ];
    for ((name, format), count) in counted.into_iter().take(ARCHITECTURES_NAMED) {
        lines.push(format!("| {} | {format} | {count} |", cell(&name)));
    }
    lines
}

/// The verdict of each repository of the watch list.
fn watchlist(census: &Census) -> Vec<String> {
    let mut lines = vec![
        String::new(),
        "## Watch list".to_owned(),
        String::new(),
        "| Repository | Format | Verdict | Best file | Why watched |".to_owned(),
        "|---|---|---|---|---|".to_owned(),
    ];
    for row in census.rows.iter().filter(|row| row.list == List::Watchlist) {
        lines.push(format!(
            "| {} | {} | {} | {} | {} |",
            row.repository.as_str(),
            format_name(row.format),
            cell(&describe(&row.verdict())),
            cell(best_file(row)),
            cell(row.why.as_deref().unwrap_or(""))
        ));
    }
    lines
}

/// The repositories whose facts could not be read, if any.
fn unread(census: &Census) -> Vec<String> {
    if census.unread.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![
        String::new(),
        "## Repositories not read".to_owned(),
        String::new(),
        "Left out of the counts above.".to_owned(),
        String::new(),
    ];
    for unread in &census.unread {
        lines.push(format!(
            "- {} ({}): {}",
            unread.repository.as_str(),
            unread.list.code(),
            unread.error
        ));
    }
    lines
}

/// How the facts were gathered and judged, and what is not checked, in a
/// `deep` census or one that asks the hub's API only.
fn method(deep: bool) -> Vec<String> {
    let facts: &[&str] = if deep {
        &[
            "- Facts: the hub's API (each repository's files and their sizes, its details:",
            "  `gguf`, `config`, `safetensors`, `gated`), and one header per GGUF repository:",
            "  the first megabytes of its best file, as the app reads them before a download",
            "  the hub says too little of, and during every one; one per part of a split model.",
            "  No header is read for a gated repository, a companion or a model without all its",
            "  parts, already refused.",
        ]
    } else {
        &[
            "- Facts: the hub's API only, no weights and no file header: each",
            "  repository's files and their sizes, and its details (`gguf`, `config`,",
            "  `safetensors`, `gated`).",
        ]
    };
    let tensor_types: &[&str] = if deep {
        &[
            "  hub gives no GGUF file's tensor types: they come from the header. It speaks",
            "  for its file only: another file of the repository may have another verdict.",
        ]
    } else {
        &[
            "  hub gives no GGUF file's tensor types: only the quantization its name tells",
            "  is checked. `just census --deep` reads them in the files' headers.",
        ]
    };
    let mut lines = vec![
        "",
        "## Method",
        "",
        "- Lists: Discover's own searches, through libria-hub's catalogue: GGUF",
        "  repositories filed under writing text or under no task, safetensors ones",
        "  filed under text generation, most downloaded first. A repository in both",
        "  lists is judged in each format.",
    ];
    lines.extend(facts);
    lines.extend([
        "- What the hub answered is kept in compat/cache: `just census --offline` judges",
        "  the same facts again after a change of the code.",
        "- Gated repositories: the hub hides the checksums of their large files",
        "  from whoever has not been granted access, as the census has not, and the",
        "  catalogue leaves out a file without its checksum. A gated repository",
        "  without a model file is counted as gated, not as missing files, and is",
        "  not judged further: once the user is let in, LibrIA may still not run",
        "  it, by its architecture for example (the table gives it).",
        "- Each repository is judged by its best file (`Judgement::best`, on the hub's",
        "  facts): usable, then the fewest warnings, then not judged, then the reason",
        "  checked last.",
        "- GGUF: the hub sums up one file of a repository (`gguf`: architecture,",
        "  chat template), found by its size. Its facts are taken for every model",
        "  file of the repository, unless it is a companion (a vision projector,",
        "  architecture `clip`, or a prediction head): then they are not known. The",
    ]);
    lines.extend(tensor_types);
    lines.extend([
        "- Chat templates are tried as each engine tries them when a model loads:",
        "  llama-server's own engine for GGUF models, minijinja for candle.",
        "- Memory: the weights against the memory above, as the app estimates it",
        "  (`estimate_memory_fit`): with a conversation of the shortest window when a",
        "  header read says what it takes, else with a fifth more.",
    ]);
    lines.into_iter().map(str::to_owned).collect()
}

/// The start of a table of counts per list, under a title and a sentence.
fn section(title: &str, first_column: &str, sentence: &str) -> Vec<String> {
    let mut lines = vec![String::new(), format!("## {title}"), String::new()];
    if !sentence.is_empty() {
        lines.extend([sentence.to_owned(), String::new()]);
    }
    lines.extend([
        format!("| {first_column} | GGUF | safetensors | Both lists |"),
        "|---|---|---|---|".to_owned(),
    ]);
    lines
}

/// A line of a table of counts: how many repositories of each list
/// `counts` counts, and their share of the list.
fn counts_line(census: &Census, name: &str, counts: impl Fn(&Row) -> bool) -> String {
    let count = |list: Option<List>| {
        top_rows(census)
            .filter(|row| list.is_none_or(|list| row.list == list))
            .filter(|row| counts(row))
            .count()
    };
    let [gguf, safetensors, both] = totals(census);
    format!(
        "| {name} | {} | {} | {} |",
        share(count(Some(List::TopGguf)), gguf),
        share(count(Some(List::TopSafetensors)), safetensors),
        share(count(None), both)
    )
}

/// How many repositories each list of the most downloaded holds, and both.
fn totals(census: &Census) -> [usize; 3] {
    let count = |list| top_rows(census).filter(|row| row.list == list).count();
    let gguf = count(List::TopGguf);
    let safetensors = count(List::TopSafetensors);
    [gguf, safetensors, gguf + safetensors]
}

/// The rows of the lists of the most downloaded repositories.
fn top_rows(census: &Census) -> impl Iterator<Item = &Row> {
    census.rows.iter().filter(|row| row.list != List::Watchlist)
}

/// `count` and its share of `total`, as "3 (25.0 %)".
fn share(count: usize, total: usize) -> String {
    if total == 0 {
        return format!("{count} (n/a)");
    }
    format!(
        "{count} ({:.1} %)",
        to_f64(count as u64) * 100.0 / to_f64(total as u64)
    )
}

/// A count as a float, for a share or a size in GiB, which need no
/// precision beyond the first decimal.
#[allow(clippy::cast_precision_loss)]
fn to_f64(count: u64) -> f64 {
    count as f64
}

/// How the report names a format.
fn format_name(format: ModelFormat) -> &'static str {
    match format {
        ModelFormat::Gguf => "GGUF",
        ModelFormat::Safetensors => "safetensors",
    }
}

/// How the table names a format.
fn format_code(format: ModelFormat) -> &'static str {
    match format {
        ModelFormat::Gguf => "gguf",
        ModelFormat::Safetensors => "safetensors",
    }
}

/// A verdict in words, for the watch list: "Unusable: unknown
/// architecture (lfm3)".
fn describe(verdict: &Verdict) -> String {
    let lower = |name: &str| name.to_lowercase();
    match verdict {
        Verdict::Usable => "Usable".to_owned(),
        Verdict::UsableWithWarnings(given) => {
            let names: Vec<String> = WARNINGS
                .iter()
                .filter(|(warning, _, _)| given.contains(warning))
                .map(|(_, _, name)| lower(name))
                .collect();
            format!("Usable with warnings: {}", names.join(", "))
        }
        Verdict::Unusable(reason) => {
            let (code, detail) = reason_code(reason);
            let name = REASONS
                .iter()
                .find(|(known, _)| *known == code)
                .map_or(code, |(_, name)| name);
            match detail {
                Some(detail) => format!("Unusable: {} ({detail})", lower(name)),
                None => format!("Unusable: {}", lower(name)),
            }
        }
        Verdict::NotJudged(missing) => {
            let names: Vec<String> = MISSING_FACTS
                .iter()
                .filter(|(fact, _, _)| missing.contains(fact))
                .map(|(_, _, name)| lower(name))
                .collect();
            format!("Not judged: {}", names.join(", "))
        }
    }
}

/// A reason's code in the table, and what it names, if anything.
fn reason_code(reason: &Reason) -> (&'static str, Option<&str>) {
    match reason {
        Reason::CompanionFile => ("companion_file", None),
        Reason::MissingFiles(file) => ("missing_files", file.as_deref()),
        Reason::DamagedFile => ("damaged_file", None),
        Reason::NotChatModel(name) => ("not_chat_model", Some(name)),
        Reason::UnknownArchitecture(name) => ("unknown_architecture", Some(name)),
        Reason::UnsupportedQuantization(method) => ("unsupported_quantization", Some(method)),
        Reason::UnknownTensorType(name) => ("unknown_tensor_type", Some(name)),
        Reason::NoChatTemplate => ("no_chat_template", None),
        Reason::UnsupportedChatTemplate => ("unsupported_chat_template", None),
        // Without a token, always for want of one.
        Reason::AccessRefused(_) => ("gated", None),
        Reason::TooLarge(_) => ("too_large", None),
    }
}

/// `text` made safe in a cell of a Markdown table.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

/// The census as a CSV table, one line per repository and format.
pub(crate) fn csv(census: &Census) -> String {
    let mut lines = vec![
        "list,rank,repository,downloads,format,verdict,reason,detail,warnings,missing_facts,\
         best_file,weights_bytes,architecture,gated,header,hub_verdict"
            .to_owned(),
    ];
    lines.extend(census.rows.iter().map(csv_line));
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// One repository and format as a line of the table.
fn csv_line(row: &Row) -> String {
    let verdict = row.verdict();
    let (reason, detail, warnings, missing) = match &verdict {
        Verdict::Usable => ("", "", String::new(), String::new()),
        Verdict::UsableWithWarnings(given) => ("", "", codes(&WARNINGS, given), String::new()),
        Verdict::Unusable(reason) => {
            let (code, detail) = reason_code(reason);
            (code, detail.unwrap_or(""), String::new(), String::new())
        }
        Verdict::NotJudged(lacking) => ("", "", String::new(), codes(&MISSING_FACTS, lacking)),
    };
    let (header, hub_verdict) = match &row.header {
        HeaderRead::NotAsked => ("", ""),
        HeaderRead::TooLong => ("too_long", ""),
        HeaderRead::Read { hub_verdict } => ("read", verdict_code(hub_verdict)),
    };
    let weights = row
        .best
        .as_ref()
        .map(|best| best.candidate.weights_bytes().to_string())
        .unwrap_or_default();
    [
        row.list.code(),
        &row.rank.to_string(),
        row.repository.as_str(),
        &row.downloads.to_string(),
        format_code(row.format),
        verdict_code(&verdict),
        reason,
        detail,
        &warnings,
        &missing,
        best_file(row),
        &weights,
        row.architecture.as_deref().unwrap_or(""),
        if row.gated { "true" } else { "false" },
        header,
        hub_verdict,
    ]
    .iter()
    .map(|field| csv_field(field))
    .collect::<Vec<_>>()
    .join(",")
}

/// How the table names a verdict.
fn verdict_code(verdict: &Verdict) -> &'static str {
    match verdict {
        Verdict::Usable => "usable",
        Verdict::UsableWithWarnings(_) => "usable_with_warnings",
        Verdict::Unusable(_) => "unusable",
        Verdict::NotJudged(_) => "not_judged",
    }
}

/// The codes of the `given` items of `table`, in the table's order,
/// separated by semicolons.
fn codes<T: PartialEq>(table: &[(T, &str, &str)], given: &[T]) -> String {
    table
        .iter()
        .filter(|(item, _, _)| given.contains(item))
        .map(|(_, code, _)| *code)
        .collect::<Vec<_>>()
        .join(";")
}

/// `field` as a CSV field: quoted, its quotes doubled, when it holds a
/// comma, a quote or a line break.
fn csv_field(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::{
        AccessRefusal, Candidate, EngineAbilities, Judgement, MissingFact, ModelFile, ModelFormat,
        ModelPackage, Reason, RepositoryId, Sha256, Verdict, Warning,
    };

    use super::*;
    use crate::census::{HeaderRead, List, Row, Unread};

    const GIB: u64 = 1024 * 1024 * 1024;

    fn engines() -> Vec<EngineAbilities> {
        vec![
            EngineAbilities {
                tensor_type_numbers: Vec::new(),
                format: ModelFormat::Gguf,
                engine: "llama.cpp b13368 (llama-server)".to_owned(),
                chat_architectures: vec!["qwen2".to_owned(), "llama".to_owned()],
                not_chat_architectures: vec!["bert".to_owned()],
                network_classes: Vec::new(),
                tensor_types: vec!["Q4_K".to_owned()],
                quantization_methods: Vec::new(),
                loaded_number_bytes: None,
                loaded_number_bytes_of: Vec::new(),
            },
            EngineAbilities {
                tensor_type_numbers: Vec::new(),
                format: ModelFormat::Safetensors,
                engine: "candle 0.11.1".to_owned(),
                chat_architectures: vec!["qwen2".to_owned()],
                not_chat_architectures: Vec::new(),
                network_classes: Vec::new(),
                tensor_types: vec!["BF16".to_owned()],
                quantization_methods: Vec::new(),
                loaded_number_bytes: None,
                loaded_number_bytes_of: Vec::new(),
            },
        ]
    }

    fn judged(name: &str, format: ModelFormat, verdict: Verdict) -> Judgement {
        let file =
            ModelFile::new(name, 4 * GIB, Sha256::from_hex(&"ab".repeat(32)).unwrap()).unwrap();
        let package = ModelPackage::new(format, vec![file]).unwrap();
        Judgement {
            candidate: Candidate::of_package(&package),
            verdict,
        }
    }

    fn row(list: List, rank: usize, id: &str, format: ModelFormat, verdict: Verdict) -> Row {
        Row {
            list,
            rank,
            repository: RepositoryId::new(id).unwrap(),
            downloads: 1_000 * u64::try_from(rank).unwrap(),
            format,
            architecture: Some("qwen2".to_owned()),
            gated: false,
            best: Some(judged("model-Q4_K_M.gguf", format, verdict)),
            header: HeaderRead::NotAsked,
            why: None,
        }
    }

    /// Four GGUF repositories, two safetensors ones, one watched, one not
    /// read.
    fn census() -> Census {
        let gguf = ModelFormat::Gguf;
        let safetensors = ModelFormat::Safetensors;
        let mut watched = row(
            List::Watchlist,
            1,
            "unsloth/Qwen3.8-27B-GGUF",
            gguf,
            Verdict::UsableWithWarnings(vec![Warning::ReasoningModel]),
        );
        watched.why = Some("A reasoning model, with \"<think>\".".to_owned());
        Census {
            date: "2026-12-17".to_owned(),
            commit: "bfdb892".to_owned(),
            engines: engines(),
            memory_bytes: 62 * GIB,
            memory_is_the_machine_s: true,
            top: 4,
            deep: false,
            rows: vec![
                row(
                    List::TopGguf,
                    1,
                    "Qwen/Qwen2.5-7B-Instruct-GGUF",
                    gguf,
                    Verdict::Usable,
                ),
                row(
                    List::TopGguf,
                    2,
                    "unsloth/Qwen3.8-27B-GGUF",
                    gguf,
                    Verdict::UsableWithWarnings(vec![
                        Warning::CoarseQuantization,
                        Warning::ReasoningModel,
                    ]),
                ),
                row(
                    List::TopGguf,
                    3,
                    "someone/Lfm3-GGUF",
                    gguf,
                    Verdict::Unusable(Reason::UnknownArchitecture("lfm3".to_owned())),
                ),
                row(
                    List::TopGguf,
                    4,
                    "someone/Hidden-GGUF",
                    gguf,
                    Verdict::NotJudged(vec![MissingFact::Architecture]),
                ),
                row(
                    List::TopSafetensors,
                    1,
                    "Qwen/Qwen3-4B-Instruct-2507",
                    safetensors,
                    Verdict::Unusable(Reason::UnknownArchitecture("qwen3".to_owned())),
                ),
                row(
                    List::TopSafetensors,
                    2,
                    "deepseek-ai/DeepSeek-V3.2",
                    safetensors,
                    Verdict::Unusable(Reason::UnsupportedQuantization("fp8".to_owned())),
                ),
                watched,
            ],
            unread: vec![Unread {
                list: List::TopSafetensors,
                repository: RepositoryId::new("gone/Model").unwrap(),
                error: "the hub did not answer".to_owned(),
            }],
        }
    }

    /// The same census, deep: the header of the first repository's file was
    /// read and agreed with the hub, the second's refused the file, the
    /// fourth's was too long.
    fn deep_census() -> Census {
        let mut census = census();
        census.deep = true;
        let read = |hub_verdict| HeaderRead::Read { hub_verdict };
        census.rows[0].header = read(Verdict::Usable);
        census.rows[1].header = read(census.rows[1].verdict());
        census.rows[1].best = Some(judged(
            "model-TQ3_0.gguf",
            ModelFormat::Gguf,
            Verdict::Unusable(Reason::UnknownTensorType("145".to_owned())),
        ));
        census.rows[3].header = HeaderRead::TooLong;
        census
    }

    #[test]
    fn a_deep_report_says_what_the_headers_changed() {
        let report = markdown(&deep_census());

        assert!(report.contains("[census-2026-12-17-deep.csv](census-2026-12-17-deep.csv)"));
        assert!(report.contains("## What the headers changed"), "{report}");
        assert!(report.contains("Headers read: 2. Too long to read: 1. Not asked for: 1."));
        assert!(report.contains("Verdicts changed: 1."));
        assert!(
            report.contains(
                "| unsloth/Qwen3.8-27B-GGUF | model-TQ3_0.gguf \
                 | Usable with warnings: coarse quantization, reasoning model \
                 | Unusable: unknown tensor type (145) |"
            ),
            "{report}"
        );
        assert!(!report.contains("| Qwen/Qwen2.5-7B-Instruct-GGUF | model-Q4_K_M.gguf | Usable |"));
    }

    #[test]
    fn a_report_without_headers_does_not_speak_of_what_they_changed() {
        let report = markdown(&census());

        assert!(!report.contains("What the headers changed"));
        assert!(report.contains("[census-2026-12-17.csv](census-2026-12-17.csv)"));
    }

    #[test]
    fn the_method_says_whether_headers_were_read() {
        assert!(markdown(&census()).contains("no weights and no file header"));

        let deep = markdown(&deep_census());

        assert!(!deep.contains("no weights and no file header"));
        assert!(deep.contains("one header per GGUF repository"));
        assert!(deep.contains("one per part of a split model"));
    }

    #[test]
    fn the_table_tells_what_became_of_each_header() {
        let table = csv(&deep_census());
        let ends: Vec<String> = table
            .lines()
            .map(|line| {
                let fields: Vec<&str> = line.split(',').collect();
                fields[fields.len() - 2..].join(",")
            })
            .collect();

        assert_eq!(
            ends,
            [
                "header,hub_verdict",
                "read,usable",
                "read,usable_with_warnings",
                ",",
                "too_long,",
                ",",
                ",",
                ",",
            ]
        );
    }

    #[test]
    fn every_fact_a_verdict_may_lack_has_its_line_in_the_table() {
        for fact in [
            MissingFact::Files,
            MissingFact::Architecture,
            MissingFact::TensorTypes,
            MissingFact::ChatTemplate,
            MissingFact::Access,
        ] {
            assert!(MISSING_FACTS.iter().any(|(known, _, _)| *known == fact));
        }
    }

    #[test]
    fn every_reason_has_its_line_in_the_table() {
        let name = || "some name".to_owned();
        for reason in [
            Reason::CompanionFile,
            Reason::MissingFiles(None),
            Reason::DamagedFile,
            Reason::NotChatModel(name()),
            Reason::UnknownArchitecture(name()),
            Reason::UnsupportedQuantization(name()),
            Reason::UnknownTensorType(name()),
            Reason::NoChatTemplate,
            Reason::UnsupportedChatTemplate,
            Reason::AccessRefused(AccessRefusal::NoToken),
            Reason::TooLarge(None),
        ] {
            let (code, _) = reason_code(&reason);
            assert!(REASONS.iter().any(|(known, _)| *known == code), "{code}");
        }
    }

    #[test]
    fn the_report_says_what_was_judged_and_against_what() {
        let report = markdown(&census());

        assert!(report.starts_with("# Compatibility census, 2026-12-17\n"));
        assert!(report.contains("bfdb892"));
        assert!(report.contains("llama.cpp b13368 (llama-server)"));
        assert!(report.contains("candle 0.11.1"));
        assert!(report.contains("62.0 GiB"));
    }

    #[test]
    fn the_report_gives_the_share_of_each_verdict_per_format() {
        let report = markdown(&census());

        assert!(
            report.contains("| Usable | 1 (25.0 %) | 0 (0.0 %) | 1 (16.7 %) |"),
            "{report}"
        );
        assert!(report.contains("| Usable with warnings | 1 (25.0 %) | 0 (0.0 %) | 1 (16.7 %) |"));
        assert!(report.contains("| Unusable | 1 (25.0 %) | 2 (100.0 %) | 3 (50.0 %) |"));
        assert!(report.contains("| Not judged | 1 (25.0 %) | 0 (0.0 %) | 1 (16.7 %) |"));
        assert!(report.contains("| Total | 4 | 2 | 6 |"));
    }

    #[test]
    fn the_report_counts_every_reason_and_warning_even_those_met_by_none() {
        let report = markdown(&census());

        assert!(report.contains("| Unknown architecture | 1 (25.0 %) | 1 (50.0 %) | 2 (33.3 %) |"));
        assert!(report.contains(
            "| Safetensors quantization not supported | 0 (0.0 %) | 1 (50.0 %) | 1 (16.7 %) |"
        ));
        assert!(report.contains("| Gated repository | 0 (0.0 %) | 0 (0.0 %) | 0 (0.0 %) |"));
        assert!(report.contains("| Reasoning model | 1 (25.0 %) | 0 (0.0 %) | 1 (16.7 %) |"));
        assert!(report.contains("| Architecture | 1 (25.0 %) | 0 (0.0 %) | 1 (16.7 %) |"));
    }

    #[test]
    fn the_report_names_the_architectures_no_engine_runs_most_often_first() {
        let report = markdown(&census());

        assert!(report.contains("| lfm3 | GGUF | 1 |"));
        assert!(report.contains("| qwen3 | safetensors | 1 |"));
    }

    #[test]
    fn the_report_lists_the_watch_list_and_the_repositories_not_read() {
        let report = markdown(&census());

        assert!(report.contains(
            "| unsloth/Qwen3.8-27B-GGUF | GGUF | Usable with warnings: reasoning model | model-Q4_K_M.gguf |"
        ));
        assert!(report.contains("gone/Model"));
        assert!(report.contains("the hub did not answer"));
    }

    #[test]
    fn the_table_has_one_line_per_repository_and_format() {
        let table = csv(&census());
        let lines: Vec<&str> = table.lines().collect();

        assert_eq!(
            lines[0],
            "list,rank,repository,downloads,format,verdict,reason,detail,warnings,\
             missing_facts,best_file,weights_bytes,architecture,gated,header,hub_verdict"
        );
        assert_eq!(lines.len(), 1 + 7);
        assert_eq!(
            lines[2],
            "top_gguf,2,unsloth/Qwen3.8-27B-GGUF,2000,gguf,usable_with_warnings,,,\
             coarse_quantization;reasoning_model,,model-Q4_K_M.gguf,4294967296,qwen2,false,,"
        );
        assert_eq!(
            lines[3],
            "top_gguf,3,someone/Lfm3-GGUF,3000,gguf,unusable,unknown_architecture,lfm3,,,\
             model-Q4_K_M.gguf,4294967296,qwen2,false,,"
        );
        assert!(lines[4].contains(",not_judged,,,,architecture,"));
    }

    #[test]
    fn a_field_holding_a_comma_or_a_quote_is_quoted() {
        let mut census = census();
        census.rows.truncate(1);
        census.rows[0].architecture = Some("odd, \"name\"".to_owned());

        let table = csv(&census);

        assert!(
            table
                .lines()
                .nth(1)
                .unwrap()
                .ends_with(",\"odd, \"\"name\"\"\",false,,")
        );
    }
}
