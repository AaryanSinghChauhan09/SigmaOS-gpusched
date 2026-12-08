#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! sigmaos-gpusched — GPU health CLI.
//!
//! Usage: sigmaos-gpusched [list|sample <card> <interval-ms>]
//! Env SIGMAOS_DRM overrides /sys/class/drm.

use gpusched as lib;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

fn drm_dir() -> PathBuf {
    PathBuf::from(std::env::var("SIGMAOS_DRM").unwrap_or_else(|_| "/sys/class/drm".into()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: sigmaos-gpusched <list|sample> ...");
        return ExitCode::from(2);
    }
    match args[1].as_str() {
        "list" => {
            let gpus = lib::inventory(&drm_dir());
            if gpus.is_empty() {
                println!("no GPUs found");
                return ExitCode::FAILURE;
            }
            for g in &gpus {
                println!(
                    "{}: driver={} busy={}% engines={} {}",
                    g.card,
                    g.driver.as_deref().unwrap_or("-"),
                    g.busy_percent
                        .map(|b| b.to_string())
                        .unwrap_or_else(|| "?".into()),
                    g.engines.len(),
                    lib::pressure(g)
                );
            }
            ExitCode::SUCCESS
        }
        "sample" => {
            let card = args.get(2).map(String::as_str).unwrap_or("card0");
            let interval: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1000);
            let dir = drm_dir().join(card);
            let busy_path = dir.join("device/gpu_busy_percent");
            let busy_path2 = dir.join("gpu_busy_percent");
            let path = if busy_path.exists() {
                busy_path
            } else {
                busy_path2
            };
            let mut last: Option<u32> = None;
            let mut samples = 0u32;
            let mut max = 0u32;
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                if let Ok(t) = std::fs::read_to_string(&path) {
                    if let Some(b) = lib::parse_busy(&t) {
                        if let Some(prev) = last {
                            let _ = lib::busy_delta(prev, b);
                        }
                        max = max.max(b);
                        samples += 1;
                        last = Some(b);
                    }
                }
                std::thread::sleep(Duration::from_millis(interval));
            }
            println!(
                "{card}: {} samples, peak busy={}%, last={:?}",
                samples, max, last
            );
            if samples == 0 {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        _ => {
            eprintln!("usage: sigmaos-gpusched <list|sample> ...");
            ExitCode::from(2)
        }
    }
}
