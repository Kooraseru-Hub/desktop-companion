//! Common package entry points; built-ins use the same descriptor/dispatch path.
use crate::{clip::Clip, model::Model};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Model,
    Motion,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Descriptor {
    pub api_version: u32,
    pub id: String,
    pub version: String,
    pub kind: Kind,
    pub extensions: Vec<String>,
    pub entry: String,
}

pub trait ModelPackage {
    fn import_model(&self, path: &Path) -> Result<Model>;
}
pub trait MotionPackage {
    fn import_motion(&self, bytes: &[u8]) -> Result<Clip>;
}
struct Vrm;
impl ModelPackage for Vrm {
    fn import_model(&self, path: &Path) -> Result<Model> {
        crate::model::inspect(path)
    }
}
struct Vrma;
impl MotionPackage for Vrma {
    fn import_motion(&self, bytes: &[u8]) -> Result<Clip> {
        Clip::from_bytes(bytes)
    }
}

pub fn descriptors() -> Result<Vec<Descriptor>> {
    let packages: Vec<Descriptor> = [
        include_str!("../packages/vrm/package.json"),
        include_str!("../packages/vrma/package.json"),
    ]
    .into_iter()
    .map(serde_json::from_str)
    .collect::<std::result::Result<_, _>>()?;
    for package in &packages {
        ensure!(package.api_version == 1, "unsupported package API");
        ensure!(!package.extensions.is_empty(), "package has no file types");
    }
    Ok(packages)
}

fn select(path: &Path, kind: Kind) -> Result<Option<Descriptor>> {
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    let mut candidates = descriptors()?.into_iter().filter(|p| {
        p.kind == kind
            && p.extensions
                .iter()
                .any(|e| e.eq_ignore_ascii_case(extension))
    });
    let selected = candidates.next();
    ensure!(
        candidates.next().is_none(),
        "multiple packages claim this file type; explicit provider selection is required"
    );
    Ok(selected)
}

pub fn model(path: &Path) -> Result<Model> {
    let package =
        select(path, Kind::Model)?.context("no installed model package handles this file type")?;
    match package.entry.as_str() {
        "builtin:vrm" => Vrm.import_model(path),
        _ => bail!("package entry is not executable by this host"),
    }
}

pub fn motion(path: &Path, bytes: &[u8]) -> Result<Option<Clip>> {
    let Some(package) = select(path, Kind::Motion)? else {
        return Ok(None);
    };
    match package.entry.as_str() {
        "builtin:vrma" => Ok(Some(Vrma.import_motion(bytes)?)),
        _ => bail!("package entry is not executable by this host"),
    }
}
