//! How the adapter starts, watches and stops the server, streams a reply
//! and reports what goes wrong, against a fake server told how to behave.

// The behaviour of a process that goes away is read in /proc.
#![cfg(target_os = "linux")]
// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::{BufRead, BufReader};
use std::num::NonZeroU32;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use common::{FakeInstall, ScriptedModel, ask, eventually, impatient, question, reply_to, runs};
use libria_application::fakes::FakeSystemMemory;
use libria_application::ports::{
    InferenceEngine, InferenceError, NextStep, StopReason, ThinkingControls,
};
use libria_domain::{
    GenerationParams, Interruption, MaxTokens, Message, ModelDescriptor, ModelFormat, Reason,
    ReasoningEffort, ReasoningLimit, Reply, ReplyPart, Role, SamplingSetting, SettingSource,
    Temperature, ThinkingChoice,
};
use libria_gguf::test_support::GgufBytes;
use libria_llama_server::{LlamaServerEngine, LlamaServerSettings};
use serde_json::{Value, json};

/// An event that carries a piece of the answer.
fn content(text: &str) -> Value {
    json!({ "event": { "id": "chatcmpl-fake", "choices": [{ "delta": { "content": text } }] } })
}

/// An event that carries a piece of the reasoning.
fn reasoning(text: &str) -> Value {
    let delta = json!({ "reasoning_content": text });
    json!({ "event": { "id": "chatcmpl-fake", "choices": [{ "delta": delta }] } })
}

fn done() -> Value {
    json!({ "event": "[DONE]" })
}

/// An engine whose model replies as `reply` says.
fn replying(
    install: &FakeInstall,
    settings: LlamaServerSettings,
    reply: &Value,
) -> (LlamaServerEngine, ScriptedModel) {
    let model = install.model_with(&json!({ "reply": reply }));
    let mut engine = install.engine(settings);
    engine.load_model(&model.descriptor()).unwrap();
    (engine, model)
}

/// What loading a model that behaves as `loading` says gives.
fn loading(settings: LlamaServerSettings, loading: &Value) -> InferenceError {
    let install = FakeInstall::new();
    let model = install.model_with(&json!({ "loading": loading }));
    let mut engine = install.engine(settings);

    let refused = engine.load_model(&model.descriptor()).unwrap_err();

    assert_eq!(engine.loaded_model(), None);
    assert!(!runs(model.pid()), "the server still runs");
    refused
}

// ----- Starting ---------------------------------------------------------

#[test]
fn a_model_is_loaded_once_the_server_says_it_is_ready() {
    let install = FakeInstall::new();
    let model = install.model_with(&json!({ "loading": [{ "wait_ms": 300 }] }));
    let mut engine = install.engine(LlamaServerSettings::default());

    let asked = Instant::now();
    engine.load_model(&model.descriptor()).unwrap();

    assert!(asked.elapsed() >= Duration::from_millis(300));
    assert!(runs(model.pid()));
    assert!(ask(&mut engine).0.is_ok());
}

#[test]
fn each_server_has_a_key_and_a_port_of_its_own() {
    let install = FakeInstall::new();
    let model = install.model();
    let mut engine = install.engine(LlamaServerSettings::default());

    for _ in 0..2 {
        engine.load_model(&model.descriptor()).unwrap();
        // The fake refuses a request without the key, as the real one does.
        assert!(ask(&mut engine).0.is_ok());
    }

    let starts = model.starts();
    let key = |start: &Value| start["environment"]["LLAMA_API_KEY"].clone();
    let port = |start: &Value| {
        let arguments = start["arguments"].as_array().unwrap();
        let option = arguments.iter().position(|a| a == "--port").unwrap();
        arguments[option + 1].clone()
    };
    assert_ne!(key(&starts[0]), key(&starts[1]));
    assert_ne!(port(&starts[0]), port(&starts[1]));
}

#[test]
fn a_model_the_server_refuses_is_an_engine_failure_with_its_reason() {
    let refused = loading(
        LlamaServerSettings::default(),
        &json!([
            { "log": "0.00.001.000 E srv    load_model: invalid vector subscript" },
            { "exit": 1 },
        ]),
    );

    let InferenceError::EngineFailure(reason) = refused else {
        panic!("{refused:?}");
    };
    assert!(reason.contains("invalid vector subscript"), "{reason}");
}

#[test]
fn a_reason_the_server_s_errors_give_comes_with_its_last_lines() {
    let refused = loading(
        LlamaServerSettings::default(),
        &json!([
            { "log": "0.00.001.001 E llama_model_load: error loading model: check_tensor_dims: tensor 'blk.0.attn_k.weight' not found" },
            { "log": "0.00.001.002 E srv  server_run_i: exiting due to model loading error" },
            { "exit": 1 },
        ]),
    );

    let InferenceError::Unusable { reason, details } = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(reason, Reason::MissingFiles(None));
    let details = details.unwrap();
    // Which engine, how it ended, then what it said.
    let lines: Vec<&str> = details.lines().collect();
    assert!(lines[0].starts_with("llama.cpp b"), "{details}");
    assert!(lines[0].contains("exit status: 1"), "{details}");
    // The fake server's own first line.
    assert_eq!(lines[1], "srv    load_model: loading model");
    assert_eq!(lines.len(), 4, "{details}");
}

#[test]
fn only_the_server_s_errors_give_a_reason() {
    // Other lines repeat what the model's file says, which may be anything.
    let refused = loading(
        LlamaServerSettings::default(),
        &json!([
            { "log": "0.00.001.000 I print_info: general.name = failed to allocate buffer" },
            { "log": "0.00.001.001 E srv  server_run_i: exiting due to model loading error" },
            { "exit": 1 },
        ]),
    );

    assert!(
        matches!(refused, InferenceError::EngineFailure(_)),
        "{refused:?}"
    );
}

#[test]
fn the_details_of_a_refusal_name_the_model_s_file_but_not_the_user_s_folders() {
    let install = FakeInstall::new();
    let path = install.model_path("tiny.gguf");
    let engine_folder = install.engine_folder();
    let model = install.model_with(&json!({ "loading": [
        { "log": format!("0.00.001.000 E srv    load_model: failed to load model, '{}'", path.display()) },
        { "log": format!("0.00.001.001 E load_backend: {}/libggml.so\u{1b}[31m", engine_folder.display()) },
        { "exit": 1 },
    ] }));

    let refused = install
        .engine(LlamaServerSettings::default())
        .load_model(&model.descriptor())
        .unwrap_err();

    let details = refused.details().unwrap();
    assert!(
        details.contains("failed to load model, 'tiny.gguf'"),
        "{details}"
    );
    assert!(details.contains("load_backend: libggml.so"), "{details}");
    // Nor what a terminal would obey, were it pasted there.
    assert!(!details.contains('\u{1b}'), "{details}");
}

// ----- Refused before the server starts ---------------------------------

#[test]
fn a_model_refused_by_its_header_leaves_the_one_before_running() {
    let install = FakeInstall::new();
    let loaded = install.model();
    let mut engine = install.engine(LlamaServerSettings::default());
    engine.load_model(&loaded.descriptor()).unwrap();
    let path = install.model_path("exotic.gguf");
    let exotic = GgufBytes::default()
        .text("general.architecture", "qwen2")
        .text("tokenizer.chat_template", "{{ messages }}")
        .tensor_of_type("blk.0.attn_q.weight", 145);
    fs::write(&path, exotic.build_file()).unwrap();
    let exotic = ModelDescriptor::new("Exotic", path, ModelFormat::Gguf).unwrap();

    let refused = engine.load_model(&exotic);

    assert_eq!(
        refused,
        Err(Reason::UnknownTensorType("145".to_owned()).into())
    );
    assert_eq!(engine.loaded_model(), Some(&loaded.descriptor()));
    assert!(ask(&mut engine).0.is_ok());
    assert_eq!(loaded.starts().len(), 1);
}

/// What checking the tiny model gives on a computer with this much memory
/// free, and these graphics cards.
fn checked_with(available: u64, devices: Option<&str>) -> Result<(), InferenceError> {
    let install = FakeInstall::new();
    let install = match devices {
        Some(devices) => install.with_devices(devices),
        None => install,
    };
    let model = install.model();
    let memory = FakeSystemMemory::with_available(available);
    let engine = install.engine_with_memory(LlamaServerSettings::default(), memory);

    let checked = engine.check_model(&model.descriptor(), 0);

    assert_eq!(model.starts().len(), 0, "a server was started");
    checked
}

#[test]
fn a_model_larger_than_all_the_memory_there_is_is_refused_with_both_sizes() {
    let refused = checked_with(100, None);

    let Err(InferenceError::Unusable {
        reason: Reason::TooLarge(Some(shortage)),
        details: None,
    }) = refused
    else {
        panic!("{refused:?}");
    };
    assert_eq!(shortage.available_bytes, 100);
    assert!(shortage.needed_bytes > 100, "{shortage:?}");
}

#[test]
fn the_memory_a_split_model_needs_is_that_of_all_its_parts() {
    let install = FakeInstall::new();
    let part = |number: u32| install.model_path(&format!("split-0000{number}-of-00002.gguf"));
    let first = GgufBytes::default()
        .text("general.architecture", "qwen2")
        .text("tokenizer.chat_template", "{{ messages }}")
        .u32("split.count", 2);
    let second = GgufBytes::default()
        .u32("split.no", 1)
        .tensor("blk.0.attn_q.weight");
    let mut second = second.build_file();
    second.resize(20_000, 0);
    fs::write(part(1), first.build_file()).unwrap();
    fs::write(part(2), second).unwrap();
    let model = ModelDescriptor::new("Split", part(1), ModelFormat::Gguf).unwrap();
    let check = |available: u64| {
        let memory = FakeSystemMemory::with_available(available);
        let engine = install.engine_with_memory(LlamaServerSettings::default(), memory);
        engine.check_model(&model, 0)
    };

    assert!(matches!(
        check(10_000),
        Err(InferenceError::Unusable {
            reason: Reason::TooLarge(Some(shortage)),
            ..
        }) if shortage.needed_bytes > 20_000
    ));
    assert_eq!(check(30_000), Ok(()));
}

#[test]
fn the_memory_of_the_graphics_cards_counts() {
    let card = "ggml_vulkan: 0 = Some card (some driver) | uma: 0 | fp16: 1\n  \
                Vulkan0: Some card (some driver) (8192 MiB, 1 MiB free)\n";
    let full = "  Vulkan0: Some card (some driver) (8192 MiB, 0 MiB free)\n";

    assert_eq!(checked_with(100, Some(card)), Ok(()));
    assert!(checked_with(100, Some(full)).is_err());
}

#[test]
fn a_graphics_chip_that_shares_the_memory_adds_none() {
    let chip = "ggml_vulkan: 0 = Some chip (some driver) | uma: 1 | fp16: 1\n  \
                Vulkan0: Some chip (some driver) (8192 MiB, 4096 MiB free)\n";

    assert!(checked_with(100, Some(chip)).is_err());
}

#[test]
fn a_model_is_let_through_when_the_memory_of_the_graphics_cards_is_not_known() {
    let unknown = "  Vulkan0: Some card (no idea)\n";

    assert_eq!(checked_with(100, Some(unknown)), Ok(()));
}

#[test]
fn the_memory_to_be_given_back_counts_as_free() {
    let install = FakeInstall::new();
    let model = install.model();
    let memory = FakeSystemMemory::with_available(0);
    let mut engine = install.engine_with_memory(LlamaServerSettings::default(), memory);
    let descriptor = model.descriptor();

    // That of a model another engine holds.
    assert!(engine.check_model(&descriptor, 0).is_err());
    assert_eq!(engine.check_model(&descriptor, 1 << 20), Ok(()));

    // That of the model this engine holds, whose place the new one takes.
    let mut engine_with_room = install.engine(LlamaServerSettings::default());
    engine_with_room.load_model(&descriptor).unwrap();
    let size = fs::metadata(descriptor.path()).unwrap().len();
    assert_eq!(engine_with_room.held_bytes(), size);
    engine_with_room.unload_model();
    assert_eq!(engine_with_room.held_bytes(), 0);
    assert!(engine.load_model(&descriptor).is_err());
}

#[test]
fn a_chat_template_the_server_refuses_is_reported_as_such() {
    let refused = loading(
        LlamaServerSettings::default(),
        &json!([
            { "log": "0.00.001.000 E srv    load_model: chat template parsing error: unknown filter" },
            { "log": "0.00.001.001 E srv  llama_server: exiting due to model loading error" },
            { "exit": 1 },
        ]),
    );

    assert!(
        matches!(
            refused,
            InferenceError::Unusable {
                reason: Reason::UnsupportedChatTemplate,
                details: Some(_)
            }
        ),
        "{refused:?}"
    );
}

#[test]
fn a_server_that_crashes_on_a_model_is_reported_as_crashed() {
    let refused = loading(LlamaServerSettings::default(), &json!(["crash"]));

    let InferenceError::EngineCrashed(how) = refused else {
        panic!("{refused:?}");
    };
    assert!(how.contains("signal: 9"), "{how}");
}

#[test]
fn a_server_never_ready_is_stopped() {
    let settings = LlamaServerSettings {
        ready_timeout: Duration::from_millis(300),
        ..impatient()
    };

    let refused = loading(settings, &json!(["hang"]));

    assert!(
        matches!(refused, InferenceError::EngineTimedOut(_)),
        "{refused:?}"
    );
}

#[test]
fn an_engine_that_is_not_the_expected_one_is_not_started() {
    let install = FakeInstall::new();
    let model = install.model();
    let mut engine = install.engine(LlamaServerSettings::default());
    engine.load_model(&model.descriptor()).unwrap();
    // A plugin put in the folder while the app runs: checked at each start.
    fs::write(install.engine_folder().join("libggml-other.so"), "").unwrap();

    let refused = engine.load_model(&model.descriptor()).unwrap_err();

    let InferenceError::EngineFailure(reason) = refused else {
        panic!("{refused:?}");
    };
    assert!(reason.contains("libggml-other.so"), "{reason}");
    assert_eq!(model.starts().len(), 1, "it was started");
    // The model loaded before is not let go for nothing.
    assert_eq!(engine.loaded_model(), Some(&model.descriptor()));
}

// ----- Stopping ---------------------------------------------------------

#[test]
fn unloading_a_model_ends_its_server() {
    let install = FakeInstall::new();
    let model = install.model();
    let mut engine = install.engine(LlamaServerSettings::default());
    engine.load_model(&model.descriptor()).unwrap();

    engine.unload_model();

    assert!(!runs(model.pid()));
}

#[test]
fn dropping_the_engine_ends_the_server() {
    let install = FakeInstall::new();
    let model = install.model();
    let mut engine = install.engine(LlamaServerSettings::default());
    engine.load_model(&model.descriptor()).unwrap();

    drop(engine);

    assert!(!runs(model.pid()));
}

#[test]
fn a_server_that_does_not_stop_when_asked_is_killed() {
    let install = FakeInstall::new();
    let model = install.model_with(&json!({ "ignores_stop": true }));
    let mut engine = install.engine(impatient());
    engine.load_model(&model.descriptor()).unwrap();

    let asked = Instant::now();
    engine.unload_model();

    // Asked first, and given the time to do it.
    assert!(asked.elapsed() >= impatient().stop_timeout);
    assert!(!runs(model.pid()));
}

#[test]
fn a_second_model_takes_the_place_of_the_first_and_of_its_server() {
    let install = FakeInstall::new();
    let model = install.model();
    let mut engine = install.engine(LlamaServerSettings::default());
    engine.load_model(&model.descriptor()).unwrap();
    let first = model.pid();

    engine.load_model(&model.descriptor()).unwrap();

    assert!(!runs(first));
    assert!(runs(model.pid()));
}

#[test]
fn the_server_of_the_first_model_has_ended_when_that_of_the_second_starts() {
    // Two large models rarely fit in memory together.
    let install = FakeInstall::new();
    let mut engine = install.engine(LlamaServerSettings::default());
    engine.load_model(&install.model().descriptor()).unwrap();
    // The same file, now slow to load, so its journal goes on.
    let second = install.model_with(&json!({ "loading": [{ "wait_ms": 1_000 }] }));
    let first_pid = second.pid();
    let asked = Instant::now();

    thread::scope(|scope| {
        scope.spawn(|| engine.load_model(&second.descriptor()).unwrap());
        while second.starts().len() < 2 {
            assert!(asked.elapsed() < Duration::from_secs(10), "never started");
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!runs(first_pid));
    });
}

// ----- The reply --------------------------------------------------------

#[test]
fn each_piece_is_handed_over_as_soon_as_it_is_written() {
    let install = FakeInstall::new();
    let reply = json!([content("Hel"), { "wait_ms": 400 }, content("lo"), done()]);
    let (mut engine, _) = replying(&install, LlamaServerSettings::default(), &reply);

    let asked = Instant::now();
    let mut received = Vec::new();
    let mut note = |_: ReplyPart, chunk: &str| {
        received.push((chunk.to_owned(), asked.elapsed()));
        NextStep::GoOn
    };
    engine
        .generate(&question("Hi"), GenerationParams::default(), &mut note)
        .unwrap();

    let [(first, early), (second, late)] = received.as_slice() else {
        panic!("{received:?}");
    };
    assert_eq!((first.as_str(), second.as_str()), ("Hel", "lo"));
    assert!(*late - *early >= Duration::from_millis(300), "{received:?}");
}

#[test]
fn each_piece_comes_with_the_part_of_the_reply_it_belongs_to() {
    let install = FakeInstall::new();
    let reply = json!([
        reasoning("Ea"),
        reasoning("sy."),
        content("Paris"),
        content("."),
        done()
    ]);
    let (mut engine, _) = replying(&install, LlamaServerSettings::default(), &reply);

    let (outcome, pieces) = reply_to(
        &mut engine,
        &question("Capital of France?"),
        GenerationParams::default(),
        |_| NextStep::GoOn,
    );

    assert_eq!(outcome, Ok(StopReason::Finished));
    let expected = [
        (ReplyPart::Reasoning, "Ea"),
        (ReplyPart::Reasoning, "sy."),
        (ReplyPart::Answer, "Paris"),
        (ReplyPart::Answer, "."),
    ];
    assert_eq!(pieces, expected.map(|(part, text)| (part, text.to_owned())));
}

#[test]
fn only_the_sampling_the_user_chose_is_sent() {
    let install = FakeInstall::new();
    let (mut engine, model) = replying(&install, LlamaServerSettings::default(), &json!([done()]));
    let chosen = GenerationParams {
        temperature: Some(Temperature::new(0.2).unwrap()),
        ..GenerationParams::default()
    };

    for params in [GenerationParams::default(), chosen] {
        reply_to(&mut engine, &question("Hi"), params, |_| NextStep::GoOn)
            .0
            .unwrap();
    }

    let requests = model.requests();
    assert_eq!(requests[0].get("temperature"), None);
    assert_eq!(requests[0].get("top_p"), None);
    assert_eq!(requests[1]["temperature"], 0.2);
}

#[test]
fn a_reply_the_user_stops_is_stopped_in_the_server_too() {
    let install = FakeInstall::new();
    let model = install.model();
    let mut engine = install.engine(LlamaServerSettings::default());
    engine.load_model(&model.descriptor()).unwrap();
    let mut count = 0;

    // The tiny model would write 2,048 words.
    let outcome = engine.generate(
        &question("Write a long story"),
        GenerationParams::default(),
        &mut |_, _| {
            count += 1;
            if count < 3 {
                NextStep::GoOn
            } else {
                NextStep::Stop
            }
        },
    );

    assert_eq!((outcome, count), (Ok(StopReason::Cancelled), 3));
    eventually("the server sees that the connection is closed", || {
        model.journal().contains(&json!("disconnected"))
    });
    // The server is there for the next reply.
    assert_eq!(engine.loaded_model(), Some(&model.descriptor()));
    assert!(ask(&mut engine).0.is_ok());
}

// ----- The context window and the settings ------------------------------

const GIB: u64 = 1024 * 1024 * 1024;

/// The argument of the option `name` in each start of `model`'s server.
fn options(model: &ScriptedModel, name: &str) -> Vec<Option<String>> {
    let of = |start: &Value| {
        let arguments = start["arguments"].as_array().unwrap();
        let option = arguments.iter().position(|argument| argument == name)?;
        Some(arguments[option + 1].as_str().unwrap().to_owned())
    };
    model.starts().iter().map(of).collect()
}

/// A model whose header says that a token takes 64 KiB, and that it was
/// trained on `trained` tokens.
fn trained_on(install: &FakeInstall, trained: u32) -> ScriptedModel {
    let header = GgufBytes::default()
        .u32("qwen2.context_length", trained)
        .u32("qwen2.block_count", 1)
        .u32("qwen2.attention.head_count_kv", 128)
        .u32("qwen2.attention.key_length", 128)
        .u32("qwen2.attention.value_length", 128);
    install.model_saying("sized.gguf", "{{ messages }}", header)
}

#[test]
fn the_server_chooses_the_window_and_leaves_the_margin_free() {
    let install = FakeInstall::new();
    let model = trained_on(&install, 262_144).following(&json!({ "fitting_context": 100_096 }));
    // 60 GiB in all, 40 free: 20 are taken, and 6 are the margin. The
    // server, which compares with all the memory there is, must leave those
    // 26, and the 2 for the conversations it sets aside.
    let memory = FakeSystemMemory::with_available(40 * GIB).out_of(60 * GIB);
    let mut engine = install.engine_with_memory(LlamaServerSettings::default(), memory);

    engine.load_model(&model.descriptor()).unwrap();

    let option = |name: &str| options(&model, name).remove(0).unwrap();
    assert_eq!(option("--ctx-size"), "0");
    assert_eq!(option("--fit"), "on");
    assert_eq!(option("--fit-target"), (28 * 1_024).to_string());
    assert_eq!(option("--fit-ctx"), "16384");
    let settings = engine.settings().unwrap();
    assert_eq!(settings.context_tokens, 100_096);
    assert_eq!(settings.trained_tokens, Some(262_144));
    let conversation = 100_096 * 64 * 1_024;
    assert!(
        engine.held_bytes() > conversation,
        "it counts in the memory"
    );
}

#[test]
fn a_model_trained_on_a_short_window_is_not_asked_for_more() {
    let install = FakeInstall::new();
    let model = trained_on(&install, 8_192);
    let mut engine = install.engine(LlamaServerSettings::default());

    engine.load_model(&model.descriptor()).unwrap();

    assert_eq!(options(&model, "--fit-ctx"), [Some("8192".to_owned())]);
    assert_eq!(engine.settings().unwrap().context_tokens, 8_192);
}

#[test]
fn a_window_chosen_in_the_settings_is_the_one_asked_for() {
    let install = FakeInstall::new();
    let model = install.model();
    let mut engine = install.engine(LlamaServerSettings {
        context_size: NonZeroU32::new(2_048),
        ..LlamaServerSettings::default()
    });

    engine.load_model(&model.descriptor()).unwrap();

    assert_eq!(options(&model, "--ctx-size"), [Some("2048".to_owned())]);
    assert_eq!(options(&model, "--fit-ctx"), [None]);
    assert_eq!(engine.settings().unwrap().context_tokens, 2_048);
}

#[test]
fn a_model_without_the_memory_for_a_useful_window_is_refused() {
    let install = FakeInstall::new();
    let model = trained_on(&install, 262_144);
    // 1 GiB for 16,384 tokens, beside a file of a few bytes.
    let memory = FakeSystemMemory::with_available(GIB);
    let engine = install.engine_with_memory(LlamaServerSettings::default(), memory);

    let refused = engine.check_model(&model.descriptor(), 0);

    assert!(
        matches!(
            refused,
            Err(InferenceError::Unusable {
                reason: Reason::TooLarge(Some(_)),
                ..
            })
        ),
        "{refused:?}"
    );
}

#[test]
fn a_window_the_machine_cannot_hold_is_tried_again_at_its_shortest() {
    // What the graphics driver says of memory is not always so: Inkling 2
    // crashes with the longest window that seems to fit.
    let out_of_memory = "0.00.001.000 E ggml_vulkan: Device memory allocation failed: \
                         ErrorOutOfDeviceMemory";
    for failure in [
        json!(["crash"]),
        json!([{ "log": out_of_memory }, { "exit": 1 }]),
    ] {
        let install = FakeInstall::new();
        let model = install.model_with(&json!({ "loading_fitted": failure }));
        let mut engine = install.engine(LlamaServerSettings::default());

        engine.load_model(&model.descriptor()).unwrap();

        let asked = ["0", "16384"].map(|size| Some(size.to_owned()));
        assert_eq!(options(&model, "--ctx-size"), asked);
        assert_eq!(engine.settings().unwrap().context_tokens, 16_384);
        assert!(ask(&mut engine).0.is_ok());
    }
}

#[test]
fn a_failure_that_has_nothing_to_do_with_the_window_is_not_tried_again() {
    let install = FakeInstall::new();
    let model = install.model_with(&json!({ "loading": [{ "exit": 1 }] }));
    let mut engine = install.engine(LlamaServerSettings::default());

    assert!(engine.load_model(&model.descriptor()).is_err());

    assert_eq!(model.starts().len(), 1);
}

#[test]
fn each_sampling_value_says_whether_the_model_recommends_it() {
    use SamplingSetting::{MinP, Temperature, TopK, TopP};
    use SettingSource::{Default, Model};

    // Qwen3.8's file, which says nothing of min_p.
    let install = FakeInstall::new();
    let header = GgufBytes::default()
        .f32("general.sampling.temp", 1.0)
        .f32("general.sampling.top_p", 0.95)
        .u32("general.sampling.top_k", 20);
    let used = json!({ "temperature": 1.0, "top_k": 20, "top_p": 0.949999988079071, "min_p": 0.0 });
    let recommending = install
        .model_saying("qwen.gguf", "{{ messages }}", header)
        .following(&json!({ "sampling": used }));
    let mut engine = install.engine(LlamaServerSettings::default());
    let mut sampling_of = |model: &ScriptedModel| {
        engine.load_model(&model.descriptor()).unwrap();
        let sampling = engine.settings().unwrap().sampling;
        sampling
            .iter()
            .map(|shown| (shown.setting, shown.value, shown.source))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        sampling_of(&recommending),
        [
            (Temperature, 1.0, Model),
            (TopK, 20.0, Model),
            (TopP, 0.95, Model),
            (MinP, 0.0, Default),
        ]
    );
    assert_eq!(
        sampling_of(&install.model()),
        [
            (Temperature, 0.8, Default),
            (TopK, 40.0, Default),
            (TopP, 0.95, Default),
            (MinP, 0.05, Default),
        ]
    );
}

#[test]
fn a_model_that_reasons_is_told_from_one_that_does_not() {
    let install = FakeInstall::new();
    let mut engine = install.engine(LlamaServerSettings::default());
    let mut reasons = |model: &ScriptedModel| {
        engine.load_model(&model.descriptor()).unwrap();
        engine.settings().unwrap().reasons
    };

    let thinker = install.model_with_template("thinker.gguf", "{{ messages }}<think>");
    assert!(reasons(&thinker));
    assert!(!reasons(&install.model()));
}

#[test]
fn a_conversation_is_counted_as_the_model_will_read_it() {
    let install = FakeInstall::new();
    let (mut engine, model) = thinker(&install, json!({ "rereads_reasoning": true }));
    let params = GenerationParams::default();

    let counted = engine.count_tokens(&second_turn(), params);
    let body = request_for((&mut engine, &model), &second_turn(), params);

    // Three, two of reasoning, one, two.
    assert_eq!(counted, Ok(8));
    let measured = model.requests_to("/v1/chat/completions/input_tokens");
    assert_eq!(measured.last().unwrap()["messages"], body["messages"]);
}

#[test]
fn a_conversation_that_cannot_be_counted_says_why() {
    let install = FakeInstall::new();
    let (mut engine, _) = thinker(&install, json!({ "refuses_apply_template": true }));

    let counted = engine.count_tokens(&question("Hi"), GenerationParams::default());

    assert!(
        matches!(&counted, Err(InferenceError::EngineFailure(why)) if why.contains("refuses")),
        "{counted:?}"
    );
}

// ----- Reasoning --------------------------------------------------------

/// A reply that thought `reasoning` before it answered.
fn thought(reasoning: &str, answer: &str, interruption: Option<Interruption>) -> Message {
    let reply = Reply {
        reasoning: reasoning.to_owned(),
        answer: answer.to_owned(),
    };
    Message::reply(reply, interruption).unwrap()
}

/// A question, a reply that thought, and another question.
fn second_turn() -> Vec<Message> {
    let user = |text: &str| Message::new(Role::User, text).unwrap();
    vec![
        user("Capital of France?"),
        thought("Easy enough.", "Paris.", None),
        user("Of Spain?"),
    ]
}

/// An engine with a model that behaves as `script` says, which answers "Hi".
fn thinker(install: &FakeInstall, mut script: Value) -> (LlamaServerEngine, ScriptedModel) {
    script["reply"] = json!([content("Hi"), done()]);
    let model = install.model_with(&script);
    let mut engine = install.engine(LlamaServerSettings::default());
    engine.load_model(&model.descriptor()).unwrap();
    (engine, model)
}

/// The body of the request made for the reply to `messages`.
fn request_for(
    (engine, model): (&mut LlamaServerEngine, &ScriptedModel),
    messages: &[Message],
    params: GenerationParams,
) -> Value {
    reply_to(engine, messages, params, |_| NextStep::GoOn)
        .0
        .unwrap();
    model.requests().pop().unwrap()
}

#[test]
fn an_earlier_reasoning_goes_back_only_to_a_template_that_reads_it() {
    for (rereads, expected) in [(true, json!("Easy enough.")), (false, Value::Null)] {
        let install = FakeInstall::new();
        let (mut engine, model) = thinker(&install, json!({ "rereads_reasoning": rereads }));

        let body = request_for(
            (&mut engine, &model),
            &second_turn(),
            GenerationParams::default(),
        );

        let reply = &body["messages"][1];
        assert_eq!(reply["content"], "Paris.");
        assert_eq!(reply["reasoning_content"], expected, "rereads: {rereads}");
    }
}

#[test]
fn an_earlier_reasoning_is_left_out_when_the_reply_would_lack_room() {
    let install = FakeInstall::new();
    let (mut engine, model) = thinker(&install, json!({ "rereads_reasoning": true }));
    // Eight words with the reasoning, in a window of 16,384.
    let at_most = |max_tokens: u32| GenerationParams {
        max_tokens: MaxTokens::new(max_tokens).unwrap(),
        ..GenerationParams::default()
    };
    let mut reasoning_sent = |max_tokens: u32| {
        let engine = (&mut engine, &model);
        let body = request_for(engine, &second_turn(), at_most(max_tokens));
        body["messages"][1]["reasoning_content"].clone()
    };

    assert_eq!(reasoning_sent(16_376), json!("Easy enough."));
    assert_eq!(reasoning_sent(16_377), Value::Null);
}

/// The settings of a reply where the model thinks as `thinking` says.
fn thinking_as(thinking: ThinkingChoice) -> GenerationParams {
    GenerationParams {
        thinking,
        max_tokens: MaxTokens::new(16_384).unwrap(),
        ..GenerationParams::default()
    }
}

#[test]
fn a_model_that_knows_levels_of_effort_is_asked_for_the_nearest_to_the_user_s() {
    use ReasoningEffort::{High, Low, Medium};
    let levels = |known: &[&str]| json!({ "effort_levels": known });
    let muse = levels(&["low", "medium", "high", "xhigh"]);
    // Its hardest level has another name.
    let qwen = levels(&["low", "medium", "xhigh"]);
    let two_levels = levels(&["none", "high", "max"]);

    for (script, efforts, asked) in [
        (&muse, vec![Low, Medium, High], ["low", "medium", "high"]),
        (&qwen, vec![Low, Medium, High], ["low", "medium", "xhigh"]),
        (&two_levels, vec![High], ["high", "high", "high"]),
    ] {
        let install = FakeInstall::new();
        let (mut engine, model) = thinker(&install, script.clone());

        assert_eq!(engine.thinking_controls().efforts, efforts);
        for (effort, sent) in [Low, Medium, High].into_iter().zip(asked) {
            let params = thinking_as(ThinkingChoice {
                effort,
                ..ThinkingChoice::default()
            });
            let body = request_for((&mut engine, &model), &question("Hi"), params);
            assert_eq!(body["reasoning_effort"], sent);
        }
    }
}

#[test]
fn no_effort_is_asked_of_a_model_that_knows_none_or_must_not_think() {
    let install = FakeInstall::new();
    let (mut engine, model) = thinker(&install, json!({}));
    let body = request_for(
        (&mut engine, &model),
        &question("Hi"),
        GenerationParams::default(),
    );
    assert_eq!(body.get("reasoning_effort"), None);

    let install = FakeInstall::new();
    let both = json!({ "effort_levels": ["low", "high"], "obeys_thinking": true });
    let (mut engine, model) = thinker(&install, both);
    let at_once = thinking_as(ThinkingChoice {
        enabled: false,
        ..ThinkingChoice::default()
    });
    let body = request_for((&mut engine, &model), &question("Hi"), at_once);
    assert_eq!(body.get("reasoning_effort"), None);
}

#[test]
fn a_model_that_can_be_told_not_to_think_is_told_what_the_user_chose() {
    let install = FakeInstall::new();
    let (mut engine, model) = thinker(&install, json!({ "obeys_thinking": true }));

    assert!(engine.thinking_controls().can_be_turned_off);
    for thinking in [true, false] {
        let params = thinking_as(ThinkingChoice {
            enabled: thinking,
            ..ThinkingChoice::default()
        });
        let body = request_for((&mut engine, &model), &question("Hi"), params);
        assert_eq!(
            body["chat_template_kwargs"],
            json!({ "enable_thinking": thinking })
        );
    }
}

#[test]
fn a_model_that_cannot_be_told_not_to_think_is_told_nothing() {
    // The second one's template cannot even be tried.
    for script in [json!({}), json!({ "refuses_apply_template": true })] {
        let install = FakeInstall::new();
        let (mut engine, model) = thinker(&install, script);

        assert!(!engine.thinking_controls().can_be_turned_off);
        let params = thinking_as(ThinkingChoice {
            enabled: false,
            ..ThinkingChoice::default()
        });
        let body = request_for((&mut engine, &model), &question("Hi"), params);
        assert_eq!(body.get("chat_template_kwargs"), None);
    }
}

#[test]
fn a_model_asked_to_end_its_reasoning_is_asked_once_and_answers() {
    let install = FakeInstall::new();
    let reply = json!([
        reasoning("Hmm"),
        "wait_for_reasoning_end",
        reasoning("."),
        reasoning("."),
        content("Paris."),
        done()
    ]);
    let (mut engine, model) = replying(&install, LlamaServerSettings::default(), &reply);

    let (outcome, pieces) = reply_to(
        &mut engine,
        &question("Capital of France?"),
        GenerationParams::default(),
        |_| NextStep::EndReasoning,
    );

    assert_eq!(outcome, Ok(StopReason::Finished));
    assert_eq!(pieces.len(), 4);
    assert_eq!(model.requests()[0]["reasoning_control"], true);
    assert_eq!(
        model.requests_to("/v1/chat/completions/control"),
        [json!({ "id": "chatcmpl-fake", "action": "reasoning_end" })]
    );
}

#[test]
fn the_reasoning_ends_where_the_user_said_and_leaves_the_answer_room() {
    let install = FakeInstall::new();
    let (mut engine, model) = thinker(&install, json!({}));

    for (limit, max_tokens, budget) in [
        (ReasoningLimit::Short, 8_192, 1_024),
        (ReasoningLimit::Long, 8_192, 4_096),
        (ReasoningLimit::Long, 300, 150),
        (ReasoningLimit::Short, 1, 0),
    ] {
        let params = GenerationParams {
            max_tokens: MaxTokens::new(max_tokens).unwrap(),
            ..thinking_as(ThinkingChoice {
                limit,
                ..ThinkingChoice::default()
            })
        };
        let body = request_for((&mut engine, &model), &question("Hi"), params);

        assert_eq!(body["reasoning_budget_tokens"], budget);
        // Without a word on it, the model may go on thinking in its answer.
        let message = body["reasoning_budget_message"].as_str().unwrap();
        assert!(message.contains("answer"), "{message:?}");
    }
}

#[test]
fn the_marks_the_server_does_not_know_of_are_told_with_the_request() {
    // Without them the server says it ends the reasoning, and does nothing.
    let marks_sent_for = |template: &str| {
        let install = FakeInstall::new();
        let model = install.model_with_template("model.gguf", template);
        let mut engine = install.engine(LlamaServerSettings::default());
        engine.load_model(&model.descriptor()).unwrap();
        assert!(engine.thinking_controls().can_be_ended);
        let params = GenerationParams::default();
        let mut body = request_for((&mut engine, &model), &question("Hi"), params);
        [
            body["reasoning_budget_start_tag"].take(),
            body["reasoning_budget_end_tags"].take(),
        ]
    };
    let muse = [
        json!(" to=self<|message|>"),
        json!(["<|eom|><|start|>assistant to=user<|message|>"]),
    ];

    let glimmer = "to=self {{ messages }}<|eom|><atem:function_calls>";
    let spark = "to=self {{ messages }}<|eom|> to=commentary";
    assert_eq!(marks_sent_for(glimmer), muse);
    assert_eq!(marks_sent_for(spark), muse);
    assert_eq!(
        marks_sent_for("<think>{{ messages }}</think>"),
        [Value::Null, Value::Null]
    );
}

#[test]
fn a_model_whose_marks_address_the_user_answers_without_a_word_more() {
    // Each token of that word is written at the model's speed: on Muse Glimmer,
    // it made the user wait 4.7 s for the answer, 1.2 s without.
    let install = FakeInstall::new();
    let glimmer = "to=self {{ messages }}<|eom|><atem:function_calls>";
    let model = install.model_with_template("model.gguf", glimmer);
    let mut engine = install.engine(LlamaServerSettings::default());
    engine.load_model(&model.descriptor()).unwrap();

    let params = GenerationParams::default();
    let body = request_for((&mut engine, &model), &question("Hi"), params);

    assert_eq!(body["reasoning_control"], true);
    // Empty, not left out: the pinned build then ends no reasoning of Muse.
    assert_eq!(body["reasoning_budget_message"], "");
}

#[test]
fn a_model_of_the_harmony_format_is_never_cut_short_in_its_reasoning() {
    // The pinned build breaks such replies when it ends their reasoning.
    let install = FakeInstall::new();
    let model = install
        .model_with_template("gpt-oss.gguf", "<|channel|>analysis{{ messages }}")
        .following(&json!({ "reply": [reasoning("Hmm"), content("Paris."), done()] }));
    let mut engine = install.engine(LlamaServerSettings::default());
    engine.load_model(&model.descriptor()).unwrap();

    let (outcome, _) = reply_to(
        &mut engine,
        &question("Capital of France?"),
        GenerationParams::default(),
        |_| NextStep::EndReasoning,
    );

    assert_eq!(engine.thinking_controls(), ThinkingControls::default());
    assert_eq!(outcome, Ok(StopReason::Finished));
    let request = &model.requests()[0];
    assert_eq!(request.get("reasoning_budget_tokens"), None);
    assert_eq!(request.get("reasoning_budget_message"), None);
    assert_eq!(request.get("reasoning_control"), None);
    assert!(model.requests_to("/v1/chat/completions/control").is_empty());
}

#[test]
fn an_engine_without_a_model_has_no_thinking_to_control() {
    let engine = FakeInstall::new().engine(LlamaServerSettings::default());

    assert_eq!(engine.thinking_controls(), ThinkingControls::default());
}

#[test]
fn a_reply_that_goes_on_is_sent_last_with_all_the_model_wrote() {
    let install = FakeInstall::new();
    // Its template drops earlier reasoning, but this is the current reply's.
    let (mut engine, model) = thinker(&install, json!({ "rereads_reasoning": false }));
    let cut = Some(Interruption::MaxTokens(16));
    let mut body_with = |last: Message| {
        let messages = [question("Capital of France?").to_vec(), vec![last]].concat();
        request_for(
            (&mut engine, &model),
            &messages,
            GenerationParams::default(),
        )
    };

    let in_its_answer = body_with(thought("Easy.", "Par", cut));
    let in_its_reasoning = body_with(thought("Eas", "", cut));

    assert_eq!(
        in_its_answer["messages"][1],
        json!({ "role": "assistant", "content": "Par", "reasoning_content": "Easy." })
    );
    assert_eq!(in_its_answer["add_generation_prompt"], false);
    assert_eq!(in_its_answer["continue_final_message"], true);
    assert_eq!(
        in_its_reasoning["messages"][1],
        json!({ "role": "assistant", "content": "", "reasoning_content": "Eas" })
    );
    assert_eq!(in_its_reasoning["add_generation_prompt"], false);
    assert_eq!(
        in_its_reasoning["continue_final_message"],
        "reasoning_content"
    );
}

// ----- What goes wrong during a reply -----------------------------------

#[test]
fn a_crash_during_a_reply_is_reported_and_leaves_no_model() {
    let install = FakeInstall::new();
    let reply = json!([content("Hel"), "crash"]);
    let (mut engine, _) = replying(&install, LlamaServerSettings::default(), &reply);

    let (outcome, chunks) = ask(&mut engine);

    assert!(
        matches!(outcome, Err(InferenceError::EngineCrashed(_))),
        "{outcome:?}"
    );
    assert_eq!(chunks, ["Hel"]);
    assert_eq!(engine.loaded_model(), None);
    assert_eq!(ask(&mut engine).0, Err(InferenceError::NoModelLoaded));
}

#[test]
fn a_server_gone_between_two_replies_is_reported() {
    let install = FakeInstall::new();
    let reply = json!([content("Hello"), done(), { "wait_ms": 50 }, { "exit": 0 }]);
    let (mut engine, model) = replying(&install, LlamaServerSettings::default(), &reply);
    assert!(ask(&mut engine).0.is_ok());
    eventually("the server ends", || !runs(model.pid()));

    let (outcome, _) = ask(&mut engine);

    assert!(
        matches!(outcome, Err(InferenceError::EngineCrashed(_))),
        "{outcome:?}"
    );
    assert_eq!(engine.loaded_model(), None);
}

#[test]
fn a_server_that_stops_answering_is_stopped() {
    for reply in [json!(["hang"]), json!([content("Hel"), "hang"])] {
        let install = FakeInstall::new();
        let (mut engine, model) = replying(&install, impatient(), &reply);

        let (outcome, _) = ask(&mut engine);

        assert!(
            matches!(outcome, Err(InferenceError::EngineTimedOut(_))),
            "{outcome:?}"
        );
        assert_eq!(engine.loaded_model(), None);
        assert!(!runs(model.pid()), "it still holds the memory");
    }
}

#[test]
fn a_server_that_reads_a_long_conversation_is_left_the_time() {
    // Four signs of life, each before the engine loses patience, for longer
    // than its patience in all.
    let pause = json!({ "wait_ms": 200 });
    let sign = json!("sign_of_life");
    let reply = json!([
        pause,
        sign,
        pause,
        sign,
        pause,
        sign,
        pause,
        sign,
        content("Hello"),
        done()
    ]);
    let install = FakeInstall::new();
    let (mut engine, _) = replying(&install, impatient(), &reply);

    assert_eq!(
        ask(&mut engine),
        (Ok(StopReason::Finished), vec!["Hello".to_owned()])
    );
}

#[test]
fn a_failure_the_server_survives_keeps_the_model() {
    let error =
        json!({ "error": { "code": 500, "message": "Compute error.", "type": "server_error" } });
    let failures = [
        (
            "Compute error.",
            json!([content("Hel"), { "event": error }]),
        ),
        ("Compute error.", json!([{ "refuse": [500, error] }])),
        // A stream that ends without saying that the reply is complete.
        ("cut", json!([content("Hel")])),
    ];
    for (expected, reply) in failures {
        let install = FakeInstall::new();
        let (mut engine, model) = replying(&install, LlamaServerSettings::default(), &reply);

        let (outcome, _) = ask(&mut engine);

        let Err(InferenceError::EngineFailure(reason)) = outcome else {
            panic!("{outcome:?}");
        };
        assert!(reason.contains(expected), "{reason}");
        assert_eq!(engine.loaded_model(), Some(&model.descriptor()));
        assert!(runs(model.pid()));
    }
}

// ----- The app and its server -------------------------------------------

/// Starts this test program again to run only the test `name`, which is
/// ignored otherwise: it plays the app, in a process of its own.
fn app(name: &str) -> Command {
    let mut app = Command::new(env::current_exe().unwrap());
    app.args(["--exact", name, "--ignored", "--nocapture"]);
    app
}

/// What the app prints before the number of its server's process.
const SERVER: &str = "server ";

#[test]
#[ignore = "the app killed by `a_killed_app_leaves_no_server_behind`, which starts it"]
fn an_app_with_a_model_loaded() {
    let install = FakeInstall::new();
    let model = install.model();
    let mut engine = install.engine(LlamaServerSettings::default());
    engine.load_model(&model.descriptor()).unwrap();
    println!("\n{SERVER}{}", model.pid());
    // Killed long before.
    thread::sleep(Duration::from_secs(30));
}

#[test]
fn a_killed_app_leaves_no_server_behind() {
    let mut app = app("an_app_with_a_model_loaded")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(app.stdout.take().unwrap());
    let server: u64 = output
        .lines()
        .find_map(|line| line.unwrap().strip_prefix(SERVER)?.parse().ok())
        .expect("the app did not load its model");
    assert!(runs(server));

    // SIGKILL: the app can clean nothing up.
    app.kill().unwrap();
    app.wait().unwrap();

    eventually("the server ends with the app", || !runs(server));
}

#[test]
#[ignore = "the app started by `a_proxy_never_sees_the_conversation`"]
fn an_app_behind_a_proxy() {
    let install = FakeInstall::new();
    let model = install.model();
    // Asked through the proxy, the server would never be ready.
    let mut engine = install.engine(LlamaServerSettings {
        ready_timeout: Duration::from_secs(5),
        ..LlamaServerSettings::default()
    });
    engine.load_model(&model.descriptor()).unwrap();
    assert!(ask(&mut engine).0.is_ok());
}

#[test]
fn a_proxy_never_sees_the_conversation() {
    // No one listens there: a request sent to the proxy would fail.
    let proxy = "http://127.0.0.1:9";
    let output = app("an_app_behind_a_proxy")
        .envs(["http_proxy", "HTTP_PROXY", "ALL_PROXY", "all_proxy"].map(|name| (name, proxy)))
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .output()
        .unwrap();

    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{text}"
    );
}
