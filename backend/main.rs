use sc3_rgb_backend::{
    error,
    firmware::{Package, Target},
    runtime, trace, usb, Result,
};
use serde_json::json;
use std::{
    env,
    path::Path,
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

fn one_sc3() -> Result<usb::Device> {
    let devices: Vec<_> = usb::discover()
        .into_iter()
        .filter(|d| d.kind == usb::Kind::Normal)
        .collect();
    let [device] = devices.as_slice() else {
        return Err(error("Connect exactly one FIFINE SC3"));
    };
    Ok(device.clone())
}

fn run(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("serve") => runtime::serve(args.iter().any(|arg| arg == "--demo")),
        Some("status") => {
            let devices: Vec<_> = usb::discover().into_iter().map(|entry| {
                json!({"node":entry.usb_path(), "cbtn_v4_descriptor":usb::has_cbtn_descriptor(&entry), "device":entry})
            }).collect();
            println!("{}", serde_json::to_string_pretty(&devices)?);
            Ok(())
        }
        Some("probe") => {
            let device = one_sc3()?;
            let mut connection = usb::Connection::open(&device)?;
            let profile = usb::probe(&mut connection, usb::has_cbtn_descriptor(&device))?;
            println!("{}", serde_json::to_string_pretty(&profile)?);
            Ok(())
        }
        Some("button-status") => {
            let device = one_sc3()?;
            let mut connection = usb::Connection::open(&device)?;
            let snapshot = usb::button_status(&mut connection)?;
            println!("{}", serde_json::to_string_pretty(&snapshot)?);
            Ok(())
        }
        Some("watch-buttons") => {
            let time = args
                .get(1)
                .map_or(Some(15), |arg| arg.parse::<u64>().ok())
                .filter(|duration| (1..=120).contains(duration))
                .ok_or_else(|| error("Use watch-buttons [seconds between 1 and 120]"))?;
            let mut buttons = usb::Buttons::open(&one_sc3()?)?;
            let started = Instant::now();
            let mut seen = 0;
            eprintln!("Listening for {time}s (read-only; enable shortcuts in the app and press and release CUSTOM A–D).");
            while started.elapsed() < Duration::from_secs(time) {
                buttons.collect(|button| {
                    seen += 1;
                    println!(
                        "{:.3}s  #{seen}  CUSTOM {button}",
                        started.elapsed().as_secs_f64()
                    );
                })?;
                thread::sleep(Duration::from_millis(20));
            }
            println!("Received {seen} CUSTOM event(s).");
            Ok(())
        }
        Some("verify-image") => {
            let target = match args.get(1).map(String::as_str) {
                Some("rgb") => Target::Rgb,
                Some("rgb-zones") => Target::RgbZones,
                Some("rgb-zones-cbtn") => Target::RgbZonesCbtn,
                Some("rgb-zones-cbtn-smooth") => Target::RgbZonesCbtnSmooth,
                Some("stock") => Target::Stock,
                _ => return Err(error(
                    "Usage: verify-image <rgb|rgb-zones|rgb-zones-cbtn|rgb-zones-cbtn-smooth|stock> [file.mva|file.zip]",
                )),
            };
            let package = Package::open(target, args.get(2).map(Path::new))?;
            println!("{}", package.summary());
            Ok(())
        }
        None | Some("--help" | "-h") => {
            println!("sc3-rgb-backend {}\n\nserve [--demo] | status | probe | button-status | watch-buttons [seconds] | verify-image <rgb|rgb-zones|rgb-zones-cbtn|rgb-zones-cbtn-smooth|stock> [file]", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => Err(error("Unknown command. Use --help.")),
    }
}

fn main() -> ExitCode {
    trace::record("process.start", || {
        json!({
            "executable": env::current_exe().ok(), "args": env::args().collect::<Vec<_>>(),
            "version": env!("CARGO_PKG_VERSION"), "arch": env::consts::ARCH,
            "abi": if cfg!(target_env = "msvc") { "msvc" } else { "gnu" },
        })
    });
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{}", usb::friendly(&err));
            ExitCode::FAILURE
        }
    }
}
