//! How the adapter starts, watches and stops the server, streams a reply
//! and reports what goes wrong, against a fake server told how to behave.

// The behaviour of a process that goes away is read in /proc.
#![cfg(target_os = "linux")]
// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::{BufRead, BufReader};
use std::ops::ControlFlow;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use common::{FakeInstall, ScriptedModel, ask, eventually, impatient, question, runs};
use libria_application::fakes::FakeSystemMemory;
use libria_application::ports::{InferenceEngine, InferenceError};
use libria_domain::{GenerationParams, ModelDescriptor, ModelFormat, Reason, Temperature};
use libria_gguf::test_support::GgufBytes;
use libria_llama_server::{LlamaServerEngine, LlamaServerSettings};
use serde_json::{Value, json};

/// An event that carries a piece of the answer.
fn content(text: &str) -> Value {
    json!({ "event": { "choices": [{ "delta": { "content": text } }] } })
}

/// An event that carries a piece of the reasoning.
fn reasoning(text: &str) -> Value {
    json!({ "event": { "choices": [{ "delta": { "reasoning_content": text } }] } })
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
    assert_eq!(ask(&mut engine).0, Ok(()));
}

#[test]
fn each_server_has_a_key_and_a_port_of_its_own() {
    let install = FakeInstall::new();
    let model = install.model();
    let mut engine = install.engine(LlamaServerSettings::default());

    for _ in 0..2 {
        engine.load_model(&model.descriptor()).unwrap();
        // The fake refuses a request without the key, as the real one does.
        assert_eq!(ask(&mut engine).0, Ok(()));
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
    assert_eq!(ask(&mut engine).0, Ok(()));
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
fn the_memory_of_the_graphics_cards_counts() {
    let card = "  Vulkan0: Some card (some driver) (8192 MiB, 1 MiB free)\n";
    let full = "  Vulkan0: Some card (some driver) (8192 MiB, 0 MiB free)\n";

    assert_eq!(checked_with(100, Some(card)), Ok(()));
    assert!(checked_with(100, Some(full)).is_err());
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
    let mut note = |chunk: &str| {
        received.push((chunk.to_owned(), asked.elapsed()));
        ControlFlow::Continue(())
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
fn the_reasoning_comes_between_tags_in_as_many_pieces_as_written() {
    let install = FakeInstall::new();
    let reply = json!([
        reasoning("Ea"),
        reasoning("sy."),
        content("Paris"),
        content("."),
        done()
    ]);
    let (mut engine, _) = replying(&install, LlamaServerSettings::default(), &reply);

    let (outcome, chunks) = ask(&mut engine);

    assert_eq!(outcome, Ok(()));
    assert_eq!(chunks, ["<think>\nEa", "sy.", "\n</think>\n\nParis", "."]);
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
        let mut go_on = |_: &str| ControlFlow::Continue(());
        engine
            .generate(&question("Hi"), params, &mut go_on)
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
        &mut |_| {
            count += 1;
            if count < 3 {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        },
    );

    assert_eq!((outcome, count), (Ok(()), 3));
    eventually("the server sees that the connection is closed", || {
        model.journal().contains(&json!("disconnected"))
    });
    // The server is there for the next reply.
    assert_eq!(engine.loaded_model(), Some(&model.descriptor()));
    assert_eq!(ask(&mut engine).0, Ok(()));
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
    assert_eq!(ask(&mut engine).0, Ok(()));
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

    assert_eq!(ask(&mut engine), (Ok(()), vec!["Hello".to_owned()]));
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
    assert_eq!(ask(&mut engine).0, Ok(()));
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
