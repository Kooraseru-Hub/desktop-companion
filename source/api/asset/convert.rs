use anyhow::{Context, Result, bail};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::PathBuf,
};
use virtual_character_asset::{Encoding, decode, encode};

fn main() -> Result<()> {
    let paths = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    let [source, destination] = paths.as_slice() else {
        bail!("Usage: vca-convert INPUT.vca OUTPUT.vcax (or the reverse)");
    };
    let input = Encoding::from_path(source)?;
    let output = Encoding::from_path(destination)?;
    let mut bytes = Vec::new();
    File::open(source)
        .with_context(|| format!("opening {}", source.display()))?
        .take(input.document_limit() as u64 + 1)
        .read_to_end(&mut bytes)?;
    let result = encode(&decode(&bytes, input)?, output)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .with_context(|| format!("creating {}", destination.display()))?;
    if let Err(error) = file.write_all(&result).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(destination);
        return Err(error).context("writing converted asset");
    }
    Ok(())
}
