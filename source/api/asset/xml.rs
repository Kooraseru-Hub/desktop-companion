//! XML spelling of the native record tree. Field names remain visible in XML.

use crate::codec::MAX_DEPTH;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use ciborium::Value;
use quick_xml::{
    Reader, Writer,
    events::{BytesEnd, BytesStart, BytesText, Event},
};

const ROOT: &str = "virtualCharacterAsset";
const ITEM: &str = "item";

pub(crate) fn encode(value: &Value) -> Result<Vec<u8>> {
    let mut writer = Writer::new_with_indent(Vec::new(), b' ', 2);
    write_node(&mut writer, ROOT, value)?;
    let mut bytes = writer.into_inner();
    bytes.push(b'\n');
    Ok(bytes)
}

fn write_node(writer: &mut Writer<Vec<u8>>, name: &str, value: &Value) -> Result<()> {
    let (kind, text) = match value {
        Value::Map(_) => ("record", None),
        Value::Array(_) => ("list", None),
        Value::Bool(value) => ("bool", Some(value.to_string())),
        Value::Integer(value) => ("uint", Some(u32::try_from(*value)?.to_string())),
        Value::Float(value) => ("float", Some((*value as f32).to_string())),
        Value::Bytes(value) => ("bytes", Some(STANDARD.encode(value))),
        Value::Text(value) if value.chars().all(|c| xml_char(c) && c != '\r') => {
            ("text", Some(value.clone()))
        }
        Value::Text(value) => ("utf8", Some(STANDARD.encode(value.as_bytes()))),
        _ => bail!("Unsupported VCA XML value"),
    };
    let mut start = BytesStart::new(name);
    start.push_attribute(("type", kind));
    writer.write_event(Event::Start(start))?;
    if let Some(text) = text {
        writer.write_event(Event::Text(BytesText::new(&text)))?;
    }
    match value {
        Value::Map(fields) => {
            for (key, child) in fields {
                write_node(
                    writer,
                    key.as_text().context("Invalid XML field name")?,
                    child,
                )?;
            }
        }
        Value::Array(items) => {
            for child in items {
                write_node(writer, ITEM, child)?;
            }
        }
        _ => {}
    }
    writer.write_event(Event::End(BytesEnd::new(name)))?;
    Ok(())
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Value> {
    let text = std::str::from_utf8(bytes).context("VCAX must be UTF-8")?;
    ensure!(text.chars().all(xml_char), "Illegal XML character");
    let mut reader = Reader::from_str(text);
    reader.config_mut().expand_empty_elements = true;
    let start = loop {
        match reader.read_event()? {
            Event::Start(start) => break start,
            Event::Text(text) if text.as_ref().iter().all(u8::is_ascii_whitespace) => {}
            _ => bail!("Expected the VCAX root element"),
        }
    };
    ensure!(
        start.name().as_ref() == ROOT.as_bytes(),
        "Invalid VCAX root"
    );
    let value = read_node(&mut reader, &start, 1)?;
    ensure!(matches!(value, Value::Map(_)), "VCAX root must be a record");
    loop {
        match reader.read_event()? {
            Event::Eof => return Ok(value),
            Event::Text(text) if text.as_ref().iter().all(u8::is_ascii_whitespace) => {}
            _ => bail!("Unexpected content after VCAX root"),
        }
    }
}

fn read_node(reader: &mut Reader<&[u8]>, start: &BytesStart<'_>, depth: usize) -> Result<Value> {
    ensure!(depth <= MAX_DEPTH, "VCAX nesting limit reached");
    let mut attrs = start.attributes();
    let kind = attrs.next().context("Missing XML field type")??;
    ensure!(
        kind.key.as_ref() == b"type" && attrs.next().is_none(),
        "Unexpected XML attribute"
    );
    let is_record = match kind.value.as_ref() {
        b"record" => true,
        b"list" => false,
        kind => return read_scalar(reader, kind),
    };
    let mut fields = Vec::new();
    let mut items = Vec::new();
    loop {
        match reader.read_event()? {
            Event::Start(child) => {
                let key = std::str::from_utf8(child.name().into_inner())?;
                let value = read_node(reader, &child, depth + 1)?;
                if is_record {
                    fields.push((Value::Text(key.to_owned()), value));
                } else {
                    ensure!(key == ITEM, "A list must contain item elements");
                    items.push(value);
                }
            }
            Event::End(_) => break,
            Event::Text(text) if text.as_ref().iter().all(u8::is_ascii_whitespace) => {}
            _ => bail!("Expected a VCAX child element"),
        }
    }
    Ok(if is_record {
        Value::Map(fields)
    } else {
        Value::Array(items)
    })
}

fn read_scalar(reader: &mut Reader<&[u8]>, kind: &[u8]) -> Result<Value> {
    let mut text = String::new();
    loop {
        match reader.read_event()? {
            Event::Text(chunk) => text.push_str(&chunk.xml10_content()?),
            Event::GeneralRef(reference) => {
                let character = match reference.resolve_char_ref()? {
                    Some(character) => character,
                    None => match reference.as_ref() {
                        b"amp" => '&',
                        b"lt" => '<',
                        b"gt" => '>',
                        b"quot" => '"',
                        b"apos" => '\'',
                        _ => bail!("Unsupported XML entity"),
                    },
                };
                ensure!(xml_char(character), "Illegal XML character reference");
                text.push(character);
            }
            Event::End(_) => break,
            _ => bail!("Expected VCAX scalar content"),
        }
    }
    Ok(match kind {
        b"bool" => Value::Bool(text.trim().parse()?),
        b"uint" => Value::Integer(text.trim().parse::<u32>()?.into()),
        b"float" => Value::Float(f64::from(text.trim().parse::<f32>()?)),
        b"bytes" => Value::Bytes(STANDARD.decode(text.trim())?),
        b"text" => Value::Text(text),
        b"utf8" => Value::Text(String::from_utf8(STANDARD.decode(text.trim())?)?),
        _ => bail!("Unknown VCAX field type"),
    })
}

fn xml_char(character: char) -> bool {
    matches!(character, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}
