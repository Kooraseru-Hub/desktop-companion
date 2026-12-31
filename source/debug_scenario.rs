//! Bounded evaluation and operation invocation for checked-in diagnostics scenarios.
use crate::{
    debug_cli::Client,
    diagnostics::{Response, StreamOpened, StreamResult, registry},
};
use anyhow::{Context, Result, bail, ensure};
use schemars::{JsonSchema, schema_for};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{
    io::Read,
    path::Path,
    time::{Duration, Instant},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Scenario {
    version: u32,
    steps: Vec<Step>,
    #[serde(default)]
    cleanup: Vec<Step>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Step {
    Invoke {
        op: String,
        args: Value,
        save_as: Option<String>,
    },
    Let {
        name: String,
        value: Value,
    },
    Assert {
        actual: Value,
        comparison: String,
        expected: Value,
        tolerance: Option<f64>,
    },
    Wait {
        op: String,
        args: Value,
        path: String,
        comparison: String,
        expected: Value,
        tolerance: Option<f64>,
        interval_ms: u64,
        timeout_ms: u64,
    },
    Sample {
        op: String,
        args: Value,
        count: usize,
        interval_ms: u64,
        save_as: String,
    },
    Observe {
        events: Vec<crate::diagnostics::Event>,
        capacity: usize,
        steps: Vec<Step>,
        save_as: String,
    },
}

pub(crate) fn schema() -> schemars::schema::RootSchema {
    schema_for!(Scenario)
}

pub fn run(path: &Path, client: &Client, character: Option<String>) -> Result<()> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(256 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 256 * 1024, "Scenario JSON exceeds 256 KiB");
    let scenario: Scenario = serde_json::from_slice(&bytes)?;
    ensure!(scenario.version == 1, "Expected version 1");
    let operations = registry();
    let capabilities = match client.call("instance.capabilities".into(), json!({}))? {
        Response::Success { result, .. } => {
            serde_json::from_value::<crate::diagnostics::Capabilities>(result)?
        }
        Response::Failure { error, .. } => bail!("{}", error.message),
    };
    let mut count = 0;
    validate(&scenario.steps, &operations, &capabilities, &mut count, 0)?;
    validate(&scenario.cleanup, &operations, &capabilities, &mut count, 0)?;
    let mut state = Run {
        client,
        deadline: Instant::now() + Duration::from_secs(290),
        bindings: Map::from_iter([("target".into(), json!({"characterId":character}))]),
        queries: 0,
        lease: None,
        renewed: Instant::now(),
    };
    let mut failure = None;
    let mut completed = 0;
    for (index, step) in scenario.steps.into_iter().enumerate() {
        if let Err(error) = state.step(step) {
            failure = Some(json!({"stepIndex":index,"message":format!("{error:#}")}));
            break;
        }
        completed += 1;
    }
    state.deadline = Instant::now() + Duration::from_secs(8);
    let mut cleanup_errors = Vec::new();
    for step in scenario.cleanup {
        if let Err(error) = state.step(step) {
            cleanup_errors.push(error.to_string());
        }
    }
    if let Some(lease) = state.lease.take()
        && let Err(error) =
            success(client.call_with_lease("lease.release".into(), json!({}), Some(lease)))
    {
        cleanup_errors.push(format!(
            "Lease release: {error}; remaining extensions expire within 30 seconds"
        ));
    }
    let passed = failure.is_none() && cleanup_errors.is_empty();
    println!(
        "{}",
        json!({"passed":passed,"completedSteps":completed,"queries":state.queries,
        "bindings":state.bindings,"failure":failure,"cleanupErrors":cleanup_errors})
    );
    ensure!(passed, "Scenario failed");
    Ok(())
}

fn success(response: Result<Response>) -> Result<Value> {
    match response? {
        Response::Success { result, .. } => Ok(result),
        Response::Failure { error, .. } => bail!("{:?}: {}", error.code, error.message),
    }
}

fn validate(
    steps: &[Step],
    registry: &[crate::diagnostics::Operation],
    capabilities: &crate::diagnostics::Capabilities,
    count: &mut usize,
    depth: usize,
) -> Result<()> {
    ensure!(depth <= 8, "Observation nesting exceeds eight levels");
    for step in steps {
        *count += 1;
        ensure!(*count <= 200, "Scenario exceeds 200 declared steps");
        let (name, read_only) = match step {
            Step::Invoke { op, .. } => (op, false),
            Step::Wait { op, .. } | Step::Sample { op, .. } => (op, true),
            Step::Observe {
                events,
                capacity,
                steps,
                ..
            } => {
                ensure!(
                    !events.is_empty() && events.len() <= 7 && (1..=4096).contains(capacity),
                    "Invalid observer arguments"
                );
                for operation in ["telemetry.open", "telemetry.read", "telemetry.close"] {
                    ensure!(
                        capabilities
                            .operations
                            .iter()
                            .any(|entry| entry.name == operation),
                        "Renderer lacks telemetry"
                    );
                }
                validate(steps, registry, capabilities, count, depth + 1)?;
                continue;
            }
            _ => continue,
        };
        let operation = registry
            .iter()
            .find(|operation| &operation.name == name)
            .with_context(|| format!("Unknown operation {name}"))?;
        ensure!(
            operation.access != "lease" && !name.starts_with("telemetry."),
            "Scenario manages leases and streams"
        );
        ensure!(
            !read_only || operation.access == "read",
            "Wait and sample require read operations"
        );
        ensure!(
            capabilities
                .operations
                .iter()
                .any(|operation| &operation.name == name),
            "Target does not support {name}"
        );
    }
    Ok(())
}

struct Run<'a> {
    client: &'a Client,
    deadline: Instant,
    bindings: Map<String, Value>,
    queries: usize,
    lease: Option<String>,
    renewed: Instant,
}

impl Run<'_> {
    fn store(&mut self, key: String, value: Value) -> Result<()> {
        ensure!(
            !key.is_empty() && key.len() <= 64 && !key.contains('#'),
            "Invalid binding name"
        );
        ensure!(!self.bindings.contains_key(&key), "Duplicate binding {key}");
        let used = self.bindings.values().try_fold(0usize, |total, value| {
            Ok::<_, serde_json::Error>(total + serde_json::to_vec(value)?.len())
        })?;
        ensure!(
            used + serde_json::to_vec(&value)?.len() <= 8 * 1024 * 1024,
            "Scenario bindings exceed 8 MiB"
        );
        self.bindings.insert(key, value);
        Ok(())
    }

    fn invoke(&mut self, op: String, args: &Value) -> Result<Value> {
        ensure!(
            Instant::now() < self.deadline && self.queries < 10_000,
            "Scenario time or sample budget exhausted"
        );
        ensure!(
            !op.starts_with("telemetry."),
            "Telemetry streams require a scoped observe step"
        );
        let args = evaluate(args, &self.bindings, 0)?;
        self.queries += 1;
        let control = registry()
            .iter()
            .any(|entry| entry.name == op && entry.access == "control");
        if control && self.lease.is_none() {
            let info = success(
                self.client
                    .call("lease.acquire".into(), json!({"ttlMs":30000})),
            )?;
            self.lease =
                Some(serde_json::from_value::<crate::diagnostics::LeaseInfo>(info)?.lease_id);
            self.renewed = Instant::now();
        }
        if let Some(lease) = &self.lease
            && self.renewed.elapsed() >= Duration::from_secs(5)
        {
            success(self.client.call_with_lease(
                "lease.renew".into(),
                json!({"ttlMs":30000}),
                Some(lease.clone()),
            ))?;
            self.renewed = Instant::now();
        }
        success(self.client.call_with_lease(
            op,
            args,
            control.then(|| self.lease.clone()).flatten(),
        ))
    }

    fn step(&mut self, step: Step) -> Result<()> {
        ensure!(Instant::now() < self.deadline, "Scenario deadline reached");
        match step {
            Step::Invoke { op, args, save_as } => {
                let result = self.invoke(op, &args)?;
                if let Some(key) = save_as {
                    self.store(key, result)?;
                }
            }
            Step::Let { name, value } => self.store(name, evaluate(&value, &self.bindings, 0)?)?,
            Step::Assert {
                actual,
                comparison,
                expected,
                tolerance,
            } => {
                let actual = evaluate(&actual, &self.bindings, 0)?;
                let expected = evaluate(&expected, &self.bindings, 0)?;
                ensure!(
                    compare(&actual, &comparison, &expected, tolerance)?,
                    "Assertion failed: {actual} {comparison} {expected}"
                );
            }
            Step::Wait {
                op,
                args,
                path,
                comparison,
                expected,
                tolerance,
                interval_ms,
                timeout_ms,
            } => {
                ensure!(
                    (50..=10_000).contains(&interval_ms) && (1..=10_000).contains(&timeout_ms),
                    "Invalid wait bounds"
                );
                let deadline = self
                    .deadline
                    .min(Instant::now() + Duration::from_millis(timeout_ms));
                let expected = evaluate(&expected, &self.bindings, 0)?;
                loop {
                    let result = self.invoke(op.clone(), &args)?;
                    let actual = result.pointer(&path).context("Result field is absent")?;
                    if compare(actual, &comparison, &expected, tolerance)? {
                        break;
                    }
                    ensure!(
                        Instant::now() < deadline,
                        "Condition timed out; last value: {actual}"
                    );
                    std::thread::sleep(
                        Duration::from_millis(interval_ms)
                            .min(deadline.saturating_duration_since(Instant::now())),
                    );
                }
            }
            Step::Observe {
                events,
                capacity,
                steps,
                save_as,
            } => {
                let opened = success(self.client.call(
                    "telemetry.open".into(),
                    json!({"events":events,"capacity":capacity}),
                ))?;
                let stream: StreamOpened = serde_json::from_value(opened)?;
                let stop = Arc::new(AtomicBool::new(false));
                let signal = stop.clone();
                let target = self.client.target.clone();
                let id = stream.stream_id.clone();
                let collection = std::thread::Builder::new().name("scenario-telemetry".into()).spawn(move || {
                    let client = Client { target };
                    let mut records = Vec::new();
                    let mut cursor = stream.next_after;
                    let mut dropped = 0;
                    loop {
                        let stopping = signal.load(Ordering::Acquire);
                        let reply = success(client.call("telemetry.read".into(), json!({
                            "streamId":id,"after":cursor,"limit":200,"waitMs":if stopping {0} else {50}
                        })))?;
                        let read: StreamResult = serde_json::from_value(reply)?;
                        cursor = read.next_after;
                        dropped += read.dropped;
                        let empty = read.records.is_empty();
                        records.extend(read.records);
                        ensure!(records.len() <= 10_000, "Observer exceeded 10,000 records");
                        if stopping || empty && signal.load(Ordering::Acquire) { return Ok((records, dropped)); }
                    }
                });
                let result = match collection {
                    Ok(collection) => {
                        let steps_result = steps.into_iter().try_for_each(|step| self.step(step));
                        stop.store(true, Ordering::Release);
                        let collected = collection
                            .join()
                            .map_err(|_| anyhow::anyhow!("Telemetry collection panicked"));
                        collected.and_then(|result| {
                            result.map(|(records, dropped)| (records, dropped, steps_result))
                        })
                    }
                    Err(error) => Err(error.into()),
                };
                let close = success(self.client.call(
                    "telemetry.close".into(),
                    json!({"streamId":stream.stream_id}),
                ));
                let (records, dropped, steps_result) = result?;
                self.store(save_as, json!({"records":records,"dropped":dropped}))?;
                close?;
                ensure!(dropped == 0, "Observer dropped {dropped} events");
                steps_result?;
            }
            Step::Sample {
                op,
                args,
                count,
                interval_ms,
                save_as,
            } => {
                ensure!(
                    (1..=10_000).contains(&count) && (50..=10_000).contains(&interval_ms),
                    "Invalid sampling bounds"
                );
                let mut results = Vec::new();
                for index in 0..count {
                    if index > 0 {
                        let delay = Duration::from_millis(interval_ms);
                        ensure!(
                            delay < self.deadline.saturating_duration_since(Instant::now()),
                            "Sample interval exceeds the scenario deadline"
                        );
                        std::thread::sleep(delay);
                    }
                    results.push(self.invoke(op.clone(), &args)?);
                }
                self.store(save_as, Value::Array(results))?;
            }
        }
        Ok(())
    }
}

fn number(value: &Value) -> Result<f64> {
    value
        .as_f64()
        .filter(|value| value.is_finite())
        .context("Expected a finite number")
}

fn compare(actual: &Value, op: &str, expected: &Value, tolerance: Option<f64>) -> Result<bool> {
    Ok(match op {
        "eq" => actual == expected,
        "ne" => actual != expected,
        "lt" => number(actual)? < number(expected)?,
        "lte" => number(actual)? <= number(expected)?,
        "gt" => number(actual)? > number(expected)?,
        "gte" => number(actual)? >= number(expected)?,
        "near" => {
            let tolerance = tolerance
                .filter(|value| value.is_finite() && *value >= 0.0)
                .context("Invalid tolerance")?;
            (number(actual)? - number(expected)?).abs() <= tolerance
        }
        _ => bail!("Unknown comparison: {op}"),
    })
}

fn evaluate(expression: &Value, env: &Map<String, Value>, depth: usize) -> Result<Value> {
    ensure!(depth <= 16, "Expression nesting exceeds 16 levels");
    if let Some(object) = expression.as_object() {
        if let Some(reference) = object.get("$ref") {
            ensure!(object.len() == 1, "A reference has only one field");
            let (name, pointer) = reference
                .as_str()
                .and_then(|text| text.split_once('#'))
                .context("Expected binding#pointer")?;
            return env
                .get(name)
                .and_then(|value| value.pointer(pointer))
                .cloned()
                .with_context(|| format!("Missing reference {name}#{pointer}"));
        }
        if let Some(operation) = object.get("$op") {
            ensure!(object.len() == 2, "An expression has an operation and args");
            let op = operation.as_str().context("Expected operation name")?;
            let args = object
                .get("args")
                .and_then(Value::as_array)
                .context("Expected expression arguments")?;
            if op == "map" {
                let [items, body] = args.as_slice() else {
                    bail!("map expects a collection and a body")
                };
                let items = evaluate(items, env, depth + 1)?;
                let items = items.as_array().context("map expects an array")?;
                ensure!(items.len() <= 10_000, "Collection exceeds 10,000 elements");
                let mut scope = env.clone();
                return items
                    .iter()
                    .map(|item| {
                        scope.insert("item".into(), item.clone());
                        evaluate(body, &scope, depth + 1)
                    })
                    .collect::<Result<Vec<_>>>()
                    .map(Value::Array);
            }
            let args = args
                .iter()
                .map(|arg| evaluate(arg, env, depth + 1))
                .collect::<Result<Vec<_>>>()?;
            return arithmetic(op, &args);
        }
        return object
            .iter()
            .map(|(key, value)| Ok((key.clone(), evaluate(value, env, depth + 1)?)))
            .collect::<Result<Map<_, _>>>()
            .map(Value::Object);
    }
    if let Some(array) = expression.as_array() {
        ensure!(array.len() <= 10_000, "Collection exceeds 10,000 elements");
        return array
            .iter()
            .map(|item| evaluate(item, env, depth + 1))
            .collect::<Result<Vec<_>>>()
            .map(Value::Array);
    }
    Ok(expression.clone())
}

fn vector(value: &Value) -> Result<(&Value, Vec<f64>)> {
    let axes = value
        .get("value")
        .unwrap_or(value)
        .as_array()
        .context("Expected a vector")?;
    ensure!(
        (2..=4).contains(&axes.len()),
        "Expected a two-, three-, or four-dimensional vector"
    );
    Ok((value, axes.iter().map(number).collect::<Result<_>>()?))
}

fn real(value: f64) -> Result<Value> {
    serde_json::Number::from_f64(value)
        .map(Value::Number)
        .context("Arithmetic produced a nonfinite result")
}

fn arithmetic(op: &str, args: &[Value]) -> Result<Value> {
    if let [a, b] = args {
        if op == "at" {
            let index = b
                .as_u64()
                .and_then(|index| usize::try_from(index).ok())
                .context("Expected array index")?;
            return a.get(index).cloned().context("Array index out of range");
        }
        if !a.is_number() || !b.is_number() {
            let (kind, axes) = vector(a)?;
            let result = match op {
                "add" | "sub" | "dot" => {
                    let (other, rhs) = vector(b)?;
                    ensure!(
                        axes.len() == rhs.len()
                            && kind.get("space") == other.get("space")
                            && kind.get("outputId") == other.get("outputId"),
                        "Incompatible vector spaces or dimensions"
                    );
                    if op == "dot" {
                        return real(axes.into_iter().zip(rhs).map(|(a, b)| a * b).sum());
                    }
                    axes.into_iter()
                        .zip(rhs)
                        .map(|(a, b)| if op == "add" { a + b } else { a - b })
                        .collect::<Vec<_>>()
                }
                "mul" | "div" => {
                    let factor = number(b)?;
                    ensure!(op != "div" || factor != 0.0, "Division by zero");
                    axes.into_iter()
                        .map(|a| if op == "mul" { a * factor } else { a / factor })
                        .collect()
                }
                _ => bail!("Unsupported vector operation {op}"),
            };
            let values = Value::Array(result.into_iter().map(real).collect::<Result<_>>()?);
            if let Some(object) = kind.as_object() {
                let mut object = object.clone();
                object.insert("value".into(), values);
                return Ok(Value::Object(object));
            }
            return Ok(values);
        }
        let (a, b) = (number(a)?, number(b)?);
        return real(match op {
            "add" => a + b,
            "sub" => a - b,
            "mul" => a * b,
            "div" if b != 0.0 => a / b,
            "div" => bail!("Division by zero"),
            _ => bail!("Unknown binary operation {op}"),
        });
    }
    let [arg] = args else {
        bail!("Invalid operand count for {op}")
    };
    match op {
        "abs" => real(number(arg)?.abs()),
        "norm" => real(vector(arg)?.1.into_iter().fold(0.0, f64::hypot)),
        "min" | "max" | "mean" => {
            let values = arg.as_array().context("Expected a numeric array")?;
            ensure!(
                !values.is_empty() && values.len() <= 10_000,
                "Expected 1–10,000 values"
            );
            let values = values.iter().map(number).collect::<Result<Vec<_>>>()?;
            real(match op {
                "min" => values.into_iter().reduce(f64::min).unwrap(),
                "max" => values.into_iter().reduce(f64::max).unwrap(),
                _ => values.iter().sum::<f64>() / values.len() as f64,
            })
        }
        _ => bail!("Unknown unary operation {op}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenario_expressions_measure_relative_tracking_error() {
        let env = Map::from_iter([
            (
                "window".into(),
                json!({"space":"desktopLogicalPx","value":[180,140]}),
            ),
            (
                "character".into(),
                json!({"space":"desktopLogicalPx","value":[194,111]}),
            ),
            (
                "baseline".into(),
                json!({"space":"desktopLogicalPx","value":[12,-30]}),
            ),
        ]);
        let expression = json!({"$op":"norm","args":[{"$op":"sub","args":[
            {"$op":"sub","args":[{"$ref":"character#"},{"$ref":"window#"}]},
            {"$ref":"baseline#"}
        ]}]});
        let error = evaluate(&expression, &env, 0).unwrap();
        assert!(compare(&error, "near", &json!(5_f64.sqrt()), Some(1e-9)).unwrap());
    }

    #[test]
    fn scenario_expressions_reject_incompatible_spaces_and_zero_divisors() {
        let env = Map::new();
        let expression = json!({"$op":"sub","args":[
            {"space":"monitorPhysicalPx","outputId":"A","value":[2,3]},
            {"space":"monitorPhysicalPx","outputId":"B","value":[5,7]}
        ]});
        assert!(evaluate(&expression, &env, 0).is_err());
        assert!(evaluate(&json!({"$op":"div","args":[1,0]}), &env, 0).is_err());
    }
}
