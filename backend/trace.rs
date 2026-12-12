//! Opt-in local button diagnostics. Never writes to the JSON protocol or USB.

use serde_json::{json, Value};
use std::{
    fs::{File, OpenOptions},
    io::Write,
    sync::{Mutex, OnceLock},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

struct Trace {
    file: File,
    started: Instant,
    sequence: u64,
}

pub fn record(stage: &str, data: impl FnOnce() -> Value) {
    static TRACE: OnceLock<Option<Mutex<Trace>>> = OnceLock::new();
    let trace = TRACE.get_or_init(|| {
        let path = std::env::var_os("SC3_TRACE_BUTTONS")?;
        match OpenOptions::new().create(true).append(true).open(path) {
            Ok(file) => Some(Mutex::new(Trace {
                file,
                started: Instant::now(),
                sequence: 0,
            })),
            Err(err) => {
                eprintln!("Could not open SC3_TRACE_BUTTONS log: {err}");
                None
            }
        }
    });
    let Some(trace) = trace else { return };
    let Ok(mut trace) = trace.lock() else { return };
    trace.sequence += 1;
    let entry = json!({
        "stage": stage, "data": data(), "pid": std::process::id(),
        "seq": trace.sequence, "elapsed_ms": trace.started.elapsed().as_millis(),
        "unix_ms": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
        "thread": std::thread::current().name(),
    });
    let _ = serde_json::to_writer(&mut trace.file, &entry);
    let _ = writeln!(trace.file);
    let _ = trace.file.flush();
}
