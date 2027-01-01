//! MCP stdio adapter for the shared local diagnostics client.
use crate::{
    debug_cli::Client,
    diagnostics::{Call, Code, Domain, Fault, LeaseInfo, Response, registry, respond},
};
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListToolsResult,
        PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    },
    service::RequestContext,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
struct Server {
    sessions: Arc<Mutex<HashMap<String, Session>>>,
}

struct Session {
    target: String,
    lease: String,
    last_control: Instant,
    renewed: Instant,
}

fn tools() -> &'static [(String, Tool)] {
    static TOOLS: OnceLock<Vec<(String, Tool)>> = OnceLock::new();
    TOOLS.get_or_init(build_tools)
}

fn build_tools() -> Vec<(String, Tool)> {
    let mut tools: Vec<_> = registry()
        .into_iter()
        .filter(|op| op.access != "lease")
        .filter_map(|operation| {
            let mut schema = operation.input_schema.as_object()?.clone();
            let control = operation.access == "control";
            if operation.domain != Domain::Artifact && operation.name != "instance.list" {
                let (key, description) = if control {
                    (
                        "controlSessionId",
                        "Control session returned by control_begin",
                    )
                } else {
                    ("target", "Live renderer ID from instance_list")
                };
                schema
                    .entry("properties")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()?
                    .insert(
                        key.into(),
                        json!({"type":"string","description":description}),
                    );
                schema
                    .entry("required")
                    .or_insert_with(|| json!([]))
                    .as_array_mut()?
                    .push(json!(key));
            }
            let name = operation.name.replace('.', "_");
            Some((
                operation.name.clone(),
                Tool::new(name, operation.name, schema),
            ))
        })
        .collect();
    for (name, key, description) in [
        (
            "control_begin",
            "target",
            "Acquire and maintain temporary control of a renderer",
        ),
        (
            "control_end",
            "controlSessionId",
            "Restore temporary overrides and release control",
        ),
    ] {
        let schema = json!({"type":"object","properties":{(key):{"type":"string"}},
            "required":[key], "additionalProperties":false});
        tools.push((
            name.into(),
            Tool::new(name, description, schema.as_object().unwrap().clone()),
        ));
    }
    tools
}

impl Server {
    fn end(&self, id: &str) -> anyhow::Result<Response> {
        let session = self.sessions.lock().unwrap().remove(id);
        let Some(session) = session else {
            return Ok(expired());
        };
        let mut response = Client {
            target: Some(session.target),
        }
        .call_with_lease("lease.release".into(), json!({}), Some(session.lease))?;
        if let Response::Success {
            result: Value::Object(fields),
            ..
        } = &mut response
        {
            fields.insert("released".into(), json!(true));
        }
        Ok(response)
    }

    fn begin(&self, target: String) -> anyhow::Result<Response> {
        let mut sessions = self.sessions.lock().unwrap();
        if sessions.len() >= 8 {
            return Ok(respond(
                Some("mcp".into()),
                Err(Fault::new(Code::Busy, "Too many control sessions")),
            ));
        }
        let response = Client {
            target: Some(target.clone()),
        }
        .call("lease.acquire".into(), json!({"ttlMs":15000}))?;
        let Response::Success { result, .. } = response else {
            return Ok(response);
        };
        let lease: LeaseInfo = serde_json::from_value(result)?;
        let id = uuid::Uuid::new_v4().to_string();
        let now = Instant::now();
        sessions.insert(
            id.clone(),
            Session {
                target,
                lease: lease.lease_id,
                last_control: now,
                renewed: now,
            },
        );
        Ok(respond(
            Some("mcp".into()),
            Ok(json!({"controlSessionId":id,"ttlMs":lease.expires_in_ms})),
        ))
    }

    fn invoke(
        &self,
        op: String,
        mut params: serde_json::Map<String, Value>,
    ) -> anyhow::Result<Response> {
        if op == "control_begin" || op == "control_end" {
            let key = if op == "control_begin" {
                "target"
            } else {
                "controlSessionId"
            };
            if params.len() != 1 || params.get(key).and_then(Value::as_str).is_none() {
                return Ok(respond(
                    Some("mcp".into()),
                    Err(Fault::new(Code::InvalidRequest, format!("Expected {key}"))),
                ));
            }
            let value = params
                .remove(key)
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap();
            return if op == "control_begin" {
                self.begin(value)
            } else {
                self.end(&value)
            };
        }
        let control = Call::access_for(&op) == Some("control");
        if control {
            let Some(Value::String(id)) = params.remove("controlSessionId") else {
                return Ok(expired());
            };
            let (target, lease) = {
                let mut sessions = self.sessions.lock().unwrap();
                let Some(session) = sessions.get_mut(&id) else {
                    return Ok(expired());
                };
                session.last_control = Instant::now();
                (session.target.clone(), session.lease.clone())
            };
            return Client {
                target: Some(target),
            }
            .call_with_lease(op, Value::Object(params), Some(lease));
        }
        let target = match params.remove("target") {
            Some(Value::String(target)) => Some(target),
            None if op == "instance.list" || op == "artifact.read" => None,
            _ => {
                return Ok(respond(
                    Some("mcp".into()),
                    Err(Fault::new(
                        Code::InvalidRequest,
                        "A live renderer target is required",
                    )),
                ));
            }
        };
        Client { target }.call(op, Value::Object(params))
    }

    fn maintain(&self) {
        let sessions: Vec<_> = self
            .sessions
            .lock()
            .unwrap()
            .iter()
            .map(|(id, session)| {
                (
                    id.clone(),
                    session.target.clone(),
                    session.lease.clone(),
                    session.last_control,
                    session.renewed,
                )
            })
            .collect();
        for (id, target, lease, last_control, renewed) in sessions {
            if last_control.elapsed() >= Duration::from_secs(60) {
                let _ = self.end(&id);
            } else if renewed.elapsed() >= Duration::from_secs(5) {
                let response = Client {
                    target: Some(target),
                }
                .call_with_lease(
                    "lease.renew".into(),
                    json!({"ttlMs":15000}),
                    Some(lease),
                );
                if matches!(response, Ok(Response::Success { .. })) {
                    if let Some(session) = self.sessions.lock().unwrap().get_mut(&id) {
                        session.renewed = Instant::now();
                    }
                } else {
                    let _ = self.end(&id);
                }
            }
        }
    }

    fn release_all(&self) {
        let ids: Vec<_> = self.sessions.lock().unwrap().keys().cloned().collect();
        for id in ids {
            let _ = self.end(&id);
        }
    }
}

fn expired() -> Response {
    respond(
        Some("mcp".into()),
        Err(Fault::new(
            Code::LeaseExpired,
            "Control session is missing or expired",
        )),
    )
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(
            Implementation::new("desktop-companion-diagnostics", env!("CARGO_PKG_VERSION")),
        )
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(
            tools().iter().map(|(_, tool)| tool.clone()).collect(),
        ))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let (op, _) = tools()
            .iter()
            .find(|(_, tool)| tool.name == request.name)
            .ok_or_else(|| ErrorData::invalid_params("Unknown diagnostics operation", None))?;
        let op = op.clone();
        let server = self.clone();
        let params = request.arguments.unwrap_or_default();
        let response = tokio::task::spawn_blocking(move || server.invoke(op, params))
            .await
            .map_err(|error| ErrorData::internal_error(error.to_string(), None))?
            .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
        let success = matches!(response, Response::Success { .. });
        let content = serde_json::to_value(response)
            .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
        Ok(CallToolResponse::Complete(if success {
            CallToolResult::structured(content)
        } else {
            CallToolResult::structured_error(content)
        }))
    }
}

pub(crate) fn run() -> anyhow::Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(async {
            let server = Server::default();
            let worker = server.clone();
            let maintenance = tokio::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_secs(1));
                loop {
                    tick.tick().await;
                    let worker = worker.clone();
                    if tokio::task::spawn_blocking(move || worker.maintain())
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            });
            let result = match server.clone().serve(rmcp::transport::stdio()).await {
                Ok(service) => service
                    .waiting()
                    .await
                    .map(|_| ())
                    .map_err(anyhow::Error::from),
                Err(error) => Err(anyhow::Error::from(error)),
            };
            maintenance.abort();
            tokio::task::spawn_blocking(move || server.release_all()).await?;
            result
        })
}
