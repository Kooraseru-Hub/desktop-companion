//! Headless built-in provider probe. Inputs are supplied by the developer.
use anyhow::{Context, Result};
use companion_plugin_api::motion::{MotionEvaluator, MotionRig, MotionSample};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    anyhow::ensure!(args.len() == 2, "usage: live WORKER RIG.json");
    let rig: MotionRig = serde_json::from_slice(&std::fs::read(&args[1])?)?;
    let started = std::time::Instant::now();
    let player = companion_unity::worker::Player::bind(std::path::Path::new(&args[0]), rig)?;
    eprintln!(
        "Bound live provider in {:?}, walk {} seconds",
        started.elapsed(),
        player.walk_duration()
    );
    let mut maximum = std::time::Duration::ZERO;
    let mut total = std::time::Duration::ZERO;
    for frame in 0..120 {
        let time = frame as f32 / 60.0;
        let started = std::time::Instant::now();
        let joints = player
            .sample(MotionSample {
                idle_time: time,
                walk_time: time % player.walk_duration(),
                blend: if frame < 40 {
                    0.0
                } else if frame < 80 {
                    0.5
                } else {
                    1.0
                },
                direction: if frame % 2 == 0 { 1.0 } else { -1.0 },
                foot_ik: true,
            })
            .context("sampling live provider")?;
        let duration = started.elapsed();
        maximum = maximum.max(duration);
        total += duration;
        println!("{}", serde_json::to_string(&joints)?);
    }
    eprintln!("120 samples: mean {:?}, max {:?}", total / 120, maximum);
    Ok(())
}
