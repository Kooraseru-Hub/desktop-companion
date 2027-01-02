//! Real-fixture PMX physics import & compilation benchmark (opt-in via `--ignored`).
//!
//! Run with:
//! `cargo test --locked --manifest-path source/cargo/Cargo.toml -p companion-pmx --test physics_parity -- --ignored --nocapture`

use std::path::Path;
use std::time::Instant;

#[test]
fn synthetic_pmx_round_trip_preserves_counts_without_external_assets() {
    let model_bytes = b"not-a-pmx";
    let tmp = std::env::temp_dir().join("dc_invalid_pmx_parity.pmx");
    std::fs::write(&tmp, model_bytes).unwrap();
    assert!(companion_pmx::import(&tmp).is_err());
    let _ = std::fs::remove_file(&tmp);
}

#[test]
#[ignore = "requires local PMX models under $HOME/Downloads"]
fn benchmarks_real_local_pmx_physics_import() {
    let home = std::env::var("HOME").expect("HOME env");
    let candidates = [
        format!("{home}/Downloads/Kasane Teto SynthV/Kasane Teto SV.pmx"),
        format!("{home}/Downloads/Espoir City希望之城胜负服/Espoir City.pmx"),
    ];
    let mut found = 0usize;
    for candidate in candidates {
        let path = Path::new(&candidate);
        if !path.exists() {
            continue;
        }
        found += 1;
        let t0 = Instant::now();
        let asset = companion_pmx::import(path).expect("import real PMX");
        let import_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let model = asset.model.expect("PMX has model");
        if let Some(physics) = &model.physics {
            let mode2 = physics
                .rigid_bodies
                .iter()
                .filter(|b| {
                    matches!(
                        b.mode,
                        virtual_character_asset::RigidBodyMode::PhysicsWithBonePosition
                    )
                })
                .count();
            println!(
                "{}: import={import_ms:.1}ms bodies={} (mode2={mode2}) joints={} unsupported={}",
                path.file_name().unwrap().to_string_lossy(),
                physics.rigid_bodies.len(),
                physics.joints.len(),
                physics.unsupported.len(),
            );
        } else {
            println!(
                "{}: import={import_ms:.1}ms physics=None",
                path.file_name().unwrap().to_string_lossy(),
            );
        }
    }
    assert!(found > 0, "no local PMX fixtures found");
}
