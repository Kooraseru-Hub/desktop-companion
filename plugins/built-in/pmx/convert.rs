use anyhow::{Result, ensure};
use std::{fs::OpenOptions, io::Write, path::PathBuf};
use virtual_character_asset::{Encoding, encode};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    ensure!(args.len() == 2, "Usage: pmx-to-vca INPUT.pmx OUTPUT.vca");
    let encoding = Encoding::from_path(&args[1])?;
    let asset = companion_pmx::import(&args[0])?;
    let data = encode(&asset, encoding)?;
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&args[1])?
        .write_all(&data)?;
    if let Some(model) = asset.model {
        println!(
            "{} humanoid bindings, {} textures, {} vertex expressions",
            model.humanoid.len(),
            model.textures.len(),
            model.expressions.len()
        );
    }
    Ok(())
}
