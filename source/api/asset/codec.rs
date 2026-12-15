//! Both wire encodings use the same typed record tree and validation path.

use crate::{Asset, validation, xml};
use anyhow::{Context, Result, bail, ensure};
use ciborium::Value;
use std::{collections::HashSet, ffi::OsStr, path::Path};

const MAGIC: &[u8] = b"VCA\0";
pub(crate) const MAX_DEPTH: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Binary,
    Xml,
}

impl Encoding {
    pub fn from_path(path: &Path) -> Result<Self> {
        match path.extension().and_then(OsStr::to_str) {
            Some(ext) if ext.eq_ignore_ascii_case("vca") => Ok(Self::Binary),
            Some(ext) if ext.eq_ignore_ascii_case("vcax") => Ok(Self::Xml),
            _ => bail!("Expected a .vca or .vcax file"),
        }
    }

    pub fn document_limit(self) -> usize {
        match self {
            Self::Binary => 512 * 1024 * 1024,
            Self::Xml => 1024 * 1024 * 1024,
        }
    }
}

pub fn encode(asset: &Asset, encoding: Encoding) -> Result<Vec<u8>> {
    validation::relationships(asset)?;
    let mut tree = tree(asset)?;
    let bytes = match encoding {
        Encoding::Binary => {
            order_records(&mut tree);
            let mut bytes = MAGIC.to_vec();
            ciborium::into_writer(&tree, &mut bytes).context("encoding VCA CBOR")?;
            bytes
        }
        Encoding::Xml => xml::encode(&tree)?,
    };
    ensure!(
        bytes.len() <= encoding.document_limit(),
        "Asset exceeds document limit"
    );
    Ok(bytes)
}

pub fn decode(bytes: &[u8], encoding: Encoding) -> Result<Asset> {
    ensure!(
        bytes.len() <= encoding.document_limit(),
        "Asset exceeds document limit"
    );
    let tree = match encoding {
        Encoding::Binary => {
            let mut rest = bytes.strip_prefix(MAGIC).context("Missing VCA signature")?;
            let tree = ciborium::de::from_reader_with_recursion_limit(&mut rest, MAX_DEPTH)
                .context("reading VCA CBOR")?;
            ensure!(rest.is_empty(), "Unexpected data after VCA document");
            tree
        }
        Encoding::Xml => xml::decode(bytes)?,
    };
    validate_tree(&tree)?;
    let asset = tree.deserialized().context("invalid VCA fields")?;
    validation::relationships(&asset)?;
    Ok(asset)
}

pub(crate) fn tree(asset: &Asset) -> Result<Value> {
    let value = Value::serialized(asset).context("serializing VCA record")?;
    validate_tree(&value)?;
    Ok(value)
}

fn validate_tree(value: &Value) -> Result<()> {
    match value {
        Value::Map(fields) => {
            let mut keys = HashSet::new();
            for (key, value) in fields {
                let key = key.as_text().context("VCA record keys must be text")?;
                ensure!(keys.insert(key), "Duplicate VCA field {key}");
                validate_tree(value)?;
            }
        }
        Value::Array(values) => values.iter().try_for_each(validate_tree)?,
        Value::Float(value) => {
            ensure!(
                value.is_finite() && f64::from(*value as f32) == *value,
                "Expected a finite binary32 value"
            );
        }
        Value::Integer(value) => {
            ensure!(
                u32::try_from(*value).is_ok(),
                "VCA integers must fit in u32"
            );
        }
        Value::Bool(_) | Value::Text(_) | Value::Bytes(_) => {}
        _ => bail!("Unsupported VCA value"),
    }
    Ok(())
}

fn order_records(value: &mut Value) {
    match value {
        Value::Map(fields) => {
            // All keys are text. The encoded length prefix sorts before the UTF-8 bytes.
            fields.sort_by(|(a, _), (b, _)| {
                let a = a.as_text().expect("validated field");
                let b = b.as_text().expect("validated field");
                a.len().cmp(&b.len()).then_with(|| a.cmp(b))
            });
            for (_, value) in fields {
                order_records(value);
            }
        }
        Value::Array(values) => values.iter_mut().for_each(order_records),
        _ => {}
    }
}
