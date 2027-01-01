//! Local client entry points for live diagnostics.
use crate::diagnostics::{self as api, *};
use crate::hosts::implementation::diagnostics as transport;
use anyhow::Context;
use std::{io::Read, path::Path};

pub(crate) struct Client {
    pub target: Option<String>,
}

impl Client {
    pub fn call(&self, op: String, args: serde_json::Value) -> anyhow::Result<Response> {
        self.call_with_lease(op, args, None)
    }

    pub fn call_with_lease(
        &self,
        op: String,
        args: serde_json::Value,
        lease: Option<String>,
    ) -> anyhow::Result<Response> {
        let request = Request {
            version: VERSION,
            id: "client".into(),
            target: self.target.clone(),
            lease,
            op,
            args,
        };
        if request.op == "instance.list" && request.target.is_none() {
            let result = Call::decode(&request.op, request.args).and_then(|_| {
                transport::discover()
                    .map_err(|error| Fault::new(Code::Unavailable, error.to_string()))
                    .and_then(value)
            });
            return Ok(respond(Some(request.id), result));
        }
        if request.op == "artifact.read" {
            return Ok(respond(
                Some(request.id),
                parse(request.args)
                    .and_then(crate::debug_artifacts::read)
                    .and_then(value),
            ));
        }
        Ok(transport::invoke(&request).unwrap_or_else(|error| {
            respond(
                Some(request.id),
                Err(Fault::new(Code::Unavailable, error.to_string())),
            )
        }))
    }
}

pub fn run(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let response = match args.next().as_deref() {
        Some("list") if args.next().is_none() => {
            Client { target: None }.call("instance.list".into(), serde_json::json!({}))?
        }
        Some("schema") if args.next().is_none() => {
            let schemas = serde_json::json!({
                "version": VERSION,
                "requestSchema": schemars::schema_for!(Request),
                "responseSchema": schemars::schema_for!(Response),
                "scenarioSchema": crate::debug_scenario::schema(),
                "operations": api::registry(),
            });
            println!("{}", serde_json::to_string_pretty(&schemas)?);
            return Ok(());
        }
        Some("mcp") if args.next().is_none() => return crate::debug_mcp::run(),
        Some("run") => {
            let file = args.next().context("Expected scenario file")?;
            let mut target = None;
            let mut character = None;
            while let Some(option) = args.next() {
                match option.as_str() {
                    "--target" if target.is_none() => {
                        target = Some(args.next().context("Expected renderer ID")?)
                    }
                    "--character" if character.is_none() => {
                        character = Some(args.next().context("Expected character ID")?)
                    }
                    _ => anyhow::bail!("Invalid or repeated option: {option}"),
                }
            }
            anyhow::ensure!(target.is_some(), "A renderer target is required");
            return crate::debug_scenario::run(Path::new(&file), &Client { target }, character);
        }
        Some("call") => {
            let op = args.next().context("Expected an operation name")?;
            let mut target = None;
            let mut params = None;
            let mut lease = None;
            while let Some(option) = args.next() {
                match option.as_str() {
                    "--target" if target.is_none() => {
                        target = Some(args.next().context("Expected renderer ID")?)
                    }
                    "--lease" if lease.is_none() => {
                        lease = Some(args.next().context("Expected lease ID")?)
                    }
                    "--params" if params.is_none() => {
                        params = Some(args.next().context("Expected JSON arguments")?)
                    }
                    _ => anyhow::bail!("Invalid or repeated option: {option}"),
                }
            }
            let mut text = params.unwrap_or_else(|| "{}".into());
            if text == "-" {
                text.clear();
                std::io::stdin()
                    .take(32 * 1024 + 1)
                    .read_to_string(&mut text)?;
            } else if let Some(file) = text.strip_prefix('@') {
                let mut bytes = String::new();
                std::fs::File::open(file)?
                    .take(32 * 1024 + 1)
                    .read_to_string(&mut bytes)?;
                text = bytes;
            }
            anyhow::ensure!(
                text.len() <= 32 * 1024,
                "JSON arguments exceed the request size limit"
            );
            let args = serde_json::from_str(&text).context("Invalid JSON arguments")?;
            Client { target }.call_with_lease(op, args, lease)?
        }
        _ => anyhow::bail!(
            "Usage: desktop-companion debug list | schema | call OP --target ID [--params JSON|-|@FILE] | run FILE --target ID [--character ID]"
        ),
    };
    println!("{}", serde_json::to_string(&response)?);
    anyhow::ensure!(
        matches!(response, Response::Success { .. }),
        "Diagnostics operation failed"
    );
    Ok(())
}
