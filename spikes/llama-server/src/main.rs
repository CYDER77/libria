//! Throwaway spike: run GGUF models through llama-server, llama.cpp's own
//! HTTP server, started as a child process. Evidence for ADR 0002.
//!
//! Usage: llama-server-spike <command> <release folder> <model>... [-- server args]
//! Commands: info, stream, cancel, control, cache, orphan, port0, models.
//! Server logs go to $SPIKE_LOGS (default ./logs).

mod experiments;
mod server;
mod sse;

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let extra = match args.iter().position(|a| a == "--") {
        Some(at) => {
            let extra = args.split_off(at + 1);
            args.pop();
            extra
        }
        None => Vec::new(),
    };
    if args.len() < 3 {
        eprintln!(
            "usage: llama-server-spike <command> <release folder> <model>... [-- server args]"
        );
        return ExitCode::FAILURE;
    }
    let command = args[0].clone();
    let setup = experiments::Setup {
        server_dir: PathBuf::from(&args[1]),
        model: PathBuf::from(&args[2]),
        rest: args[3..].to_vec(),
        extra,
        logs: PathBuf::from(std::env::var("SPIKE_LOGS").unwrap_or_else(|_| "logs".into())),
    };
    if let Err(e) = std::fs::create_dir_all(&setup.logs) {
        eprintln!("logs: {e}");
        return ExitCode::FAILURE;
    }
    let result = match command.as_str() {
        "info" => experiments::info(&setup),
        "stream" => experiments::stream(&setup),
        "cancel" => experiments::cancel(&setup),
        "control" => experiments::control(&setup),
        "cache" => experiments::cache(&setup),
        "orphan" => experiments::orphan(&setup),
        "parent" => experiments::parent(&setup),
        "port0" => experiments::port_zero(&setup),
        "models" => experiments::models(&setup),
        other => Err(format!("unknown command {other}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
