use std::collections::{HashMap, VecDeque};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use anyhow::{Context, Result, anyhow};
use butter_shared::{
    CodexEvent, CodexModelInfo, CodexReasoningEffortOption, CodexSessionInfo, CodexSessionStart,
    CodexThreadMessage, CodexThreadResume, CodexThreadStart, CodexTurnRequest, CodexUserInput,
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::oneshot;
use uuid::Uuid;

const MAX_EVENTS: usize = 1_000;

type RpcResult = std::result::Result<Value, String>;

#[derive(Default)]
pub struct ChatService {
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    pending: Arc<Mutex<HashMap<i64, oneshot::Sender<RpcResult>>>>,
    events: Arc<Mutex<VecDeque<CodexEvent>>>,
    session: Mutex<Option<CodexSessionInfo>>,
    next_id: AtomicI64,
    initialized: AtomicBool,
}

impl ChatService {
    pub async fn ensure_server_started(
        &self,
        cwd: String,
        binary_path: Option<String>,
    ) -> Result<()> {
        if self.server_ready() {
            return Ok(());
        }

        self.next_id.store(1, Ordering::SeqCst);
        self.events.lock().clear();

        let binary = binary_path.unwrap_or_else(|| "codex".to_owned());
        let mut child = Command::new(&binary)
            .arg("app-server")
            .current_dir(&cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("failed to launch {binary} app-server"))?;

        let stdin = child.stdin.take().context("codex stdin was not captured")?;
        let stdout = child
            .stdout
            .take()
            .context("codex stdout was not captured")?;
        let stderr = child
            .stderr
            .take()
            .context("codex stderr was not captured")?;
        *self.stdin.lock() = Some(stdin);

        let pending = self.pending.clone();
        let events = self.events.clone();
        tokio::spawn(async move {
            read_codex_stdout(stdout, pending, events).await;
        });

        let events = self.events.clone();
        tokio::spawn(async move {
            read_codex_stderr(stderr, events).await;
        });

        *self.child.lock() = Some(child);

        self.request(
            "initialize",
            json!({
                "clientInfo": {
                    "name": "butter_desktop",
                    "title": "Butter",
                    "version": env!("CARGO_PKG_VERSION")
                },
                "capabilities": {
                    "experimentalApi": true
                }
            }),
        )
        .await?;
        self.notify("initialized", Value::Null).await?;
        self.initialized.store(true, Ordering::SeqCst);
        Ok(())
    }

    pub fn server_ready(&self) -> bool {
        self.initialized.load(Ordering::SeqCst) && self.stdin.lock().is_some()
    }

    pub async fn start_thread(
        &self,
        request: CodexThreadStart,
    ) -> Result<(CodexSessionInfo, Option<String>, Vec<CodexThreadMessage>)> {
        self.ensure_server_started(request.cwd.clone(), None)
            .await?;
        self.events.lock().clear();

        let opened = self
            .request(
                "thread/start",
                json!({
                    "cwd": request.cwd,
                    "model": request.model,
                    "approvalPolicy": "on-request",
                    "sandbox": requested_sandbox_mode(request.sandbox_mode.as_deref()),
                    "serviceName": "Butter",
                    "personality": "pragmatic",
                    "developerInstructions": developer_instructions(),
                    "config": thread_config(request.mcp_runtime_url.as_deref()),
                }),
            )
            .await?;

        let info = session_from_response(&opened, request.model);
        let thread_name = extract_thread_name(&opened);
        let messages = extract_thread_messages(&opened);
        *self.session.lock() = Some(info.clone());
        Ok((info, thread_name, messages))
    }

    pub async fn resume_thread(
        &self,
        request: CodexThreadResume,
    ) -> Result<(CodexSessionInfo, Option<String>, Vec<CodexThreadMessage>)> {
        self.ensure_server_started(request.cwd.clone(), None)
            .await?;
        self.events.lock().clear();

        let resumed = self
            .request(
                "thread/resume",
                json!({
                    "threadId": request.provider_thread_id,
                    "cwd": request.cwd,
                    "model": request.model,
                    "approvalPolicy": "on-request",
                    "sandbox": requested_sandbox_mode(request.sandbox_mode.as_deref()),
                    "serviceName": "Butter",
                    "personality": "pragmatic",
                    "developerInstructions": developer_instructions(),
                    "config": thread_config(request.mcp_runtime_url.as_deref()),
                }),
            )
            .await?;

        let info = session_from_response(&resumed, request.model);
        let thread_name = extract_thread_name(&resumed);
        let messages = extract_thread_messages(&resumed);
        *self.session.lock() = Some(info.clone());
        Ok((info, thread_name, messages))
    }

    pub async fn read_thread(
        &self,
        provider_thread_id: String,
    ) -> Result<(Option<String>, Vec<CodexThreadMessage>)> {
        let response = self
            .request("thread/read", json!({ "threadId": provider_thread_id }))
            .await?;
        Ok((
            extract_thread_name(&response),
            extract_thread_messages(&response),
        ))
    }

    pub async fn start_session(&self, request: CodexSessionStart) -> Result<CodexSessionInfo> {
        let (session, _, _) = self
            .start_thread(CodexThreadStart {
                cwd: request.cwd,
                model: request.model,
                mcp_runtime_url: None,
                sandbox_mode: None,
            })
            .await?;
        Ok(session)
    }

    pub async fn list_models(&self, cwd: String) -> Result<Vec<CodexModelInfo>> {
        self.ensure_server_started(cwd, None).await?;
        let response = self
            .request(
                "model/list",
                json!({
                    "limit": 100,
                    "includeHidden": false,
                }),
            )
            .await?;

        let data = response
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        Ok(data
            .into_iter()
            .filter_map(|item| {
                Some(CodexModelInfo {
                    id: item.get("id")?.as_str()?.to_owned(),
                    model: item.get("model")?.as_str()?.to_owned(),
                    display_name: item.get("displayName")?.as_str()?.to_owned(),
                    description: item
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    hidden: item.get("hidden").and_then(Value::as_bool).unwrap_or(false),
                    default_reasoning_effort: item
                        .get("defaultReasoningEffort")
                        .and_then(Value::as_str)
                        .unwrap_or("medium")
                        .to_owned(),
                    supported_reasoning_efforts: item
                        .get("supportedReasoningEfforts")
                        .and_then(Value::as_array)
                        .map(|entries| {
                            entries
                                .iter()
                                .filter_map(|entry| {
                                    Some(CodexReasoningEffortOption {
                                        reasoning_effort: entry
                                            .get("reasoningEffort")?
                                            .as_str()?
                                            .to_owned(),
                                        description: entry
                                            .get("description")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_owned(),
                                    })
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
                    is_default: item
                        .get("isDefault")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                })
            })
            .collect())
    }

    pub async fn send_turn(&self, request: CodexTurnRequest) -> Result<Value> {
        let session = self
            .session
            .lock()
            .clone()
            .ok_or_else(|| anyhow!("Codex session is not started"))?;
        let provider_thread_id = session
            .provider_thread_id
            .ok_or_else(|| anyhow!("Codex provider thread id is missing"))?;

        let mut input = vec![json!({
            "type": "text",
            "text": request.prompt,
            "text_elements": [],
        })];

        if let Some(context) = request.context {
            input.push(json!({
                "type": "text",
                "text": format!(
                    "[Butter context]\n```json\n{}\n```",
                    serde_json::to_string_pretty(&context)?
                ),
                "text_elements": [],
            }));
        }

        if let Some(items) = request.input_items {
            for item in items {
                input.push(user_input_to_json(item));
            }
        }

        self.request(
            "turn/start",
            json!({
                "threadId": provider_thread_id,
                "model": request.model,
                "effort": request.effort,
                "collaborationMode": request.plan_mode.and_then(|enabled| {
                    enabled.then(|| {
                        json!({
                            "mode": "plan",
                            "settings": {
                                "model": request
                                    .model
                                    .clone()
                                    .or(session.model.clone())
                                    .unwrap_or_else(|| "gpt-5.4".to_owned()),
                                "reasoning_effort": request.effort.clone().unwrap_or_else(|| "high".to_owned()),
                                "developer_instructions": Value::Null,
                            }
                        })
                    })
                }),
                "input": input
            }),
        )
        .await
    }

    pub async fn interrupt_turn(&self, thread_id: String, turn_id: String) -> Result<()> {
        let _ = self
            .request(
                "turn/interrupt",
                json!({
                    "threadId": thread_id,
                    "turnId": turn_id,
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn resolve_request(
        &self,
        request_id: String,
        method: String,
        accept: bool,
    ) -> Result<()> {
        let decision = if accept { "accept" } else { "cancel" };
        let result = match method.as_str() {
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                json!({ "decision": decision })
            }
            _ => json!({ "decision": decision }),
        };
        remove_request_event(&self.events, &request_id, &method);
        self.respond(request_id, result).await
    }

    pub fn events(&self) -> Vec<CodexEvent> {
        self.events.lock().iter().cloned().collect()
    }

    pub fn session(&self) -> Option<CodexSessionInfo> {
        self.session.lock().clone()
    }

    pub async fn stop(&self) -> Result<()> {
        let child = self.child.lock().take();
        if let Some(mut child) = child {
            let _ = child.kill().await;
        }
        *self.stdin.lock() = None;
        self.pending.lock().clear();
        self.events.lock().clear();
        *self.session.lock() = None;
        self.initialized.store(false, Ordering::SeqCst);
        Ok(())
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().insert(id, tx);
        self.write_json(json!({ "id": id, "method": method, "params": params }))
            .await?;
        match rx
            .await
            .context("Codex app-server response channel closed")?
        {
            Ok(value) => Ok(value),
            Err(error) => Err(anyhow!(error)),
        }
    }

    async fn notify(&self, method: &str, params: Value) -> Result<()> {
        let message = if params.is_null() {
            json!({ "method": method })
        } else {
            json!({ "method": method, "params": params })
        };
        self.write_json(message).await
    }

    async fn respond(&self, id: String, result: Value) -> Result<()> {
        let id = id
            .parse::<i64>()
            .map(Value::from)
            .unwrap_or(Value::String(id));
        self.write_json(json!({ "id": id, "result": result })).await
    }

    async fn write_json(&self, value: Value) -> Result<()> {
        let stdin = self.stdin.lock().take();
        let Some(mut stdin) = stdin else {
            return Err(anyhow!("Codex app-server is not running"));
        };
        let line = format!("{value}\n");
        stdin
            .write_all(line.as_bytes())
            .await
            .context("failed to write Codex JSON-RPC message")?;
        *self.stdin.lock() = Some(stdin);
        Ok(())
    }
}

fn developer_instructions() -> &'static str {
    "You are running inside Butter, a Flutter-first IDE. Prefer small, reviewable patches. Prefer Butter runtime MCP tools for live Flutter state, widget selection, widget trees, runtime logs, and device input. Use Flutter inspector metadata and selected code when supplied. Do not rely on OCR or screenshots for widget identity when inspector data is available."
}

fn requested_sandbox_mode(mode: Option<&str>) -> &'static str {
    match mode.map(str::trim) {
        Some("workspace-write") => "workspace-write",
        _ => "danger-full-access",
    }
}

fn thread_config(mcp_runtime_url: Option<&str>) -> Value {
    match mcp_runtime_url {
        Some(url) if !url.trim().is_empty() => json!({
            "mcp_servers": {
                "butterRuntime": {
                    "url": url,
                    "enabled": true,
                }
            }
        }),
        _ => Value::Null,
    }
}

fn session_from_response(response: &Value, request_model: Option<String>) -> CodexSessionInfo {
    let provider_thread_id = response
        .pointer("/thread/id")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let model = response
        .get("model")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or(request_model);

    CodexSessionInfo {
        thread_id: Uuid::new_v4().to_string(),
        provider_thread_id,
        cwd: response
            .get("cwd")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        model,
        status: "ready".to_owned(),
    }
}

fn extract_thread_name(response: &Value) -> Option<String> {
    response
        .pointer("/thread/name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned)
}

fn extract_thread_messages(response: &Value) -> Vec<CodexThreadMessage> {
    response
        .pointer("/thread/turns")
        .and_then(Value::as_array)
        .map(|turns| {
            turns
                .iter()
                .flat_map(|turn| {
                    turn.get("items")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                })
                .filter_map(extract_message)
                .collect()
        })
        .unwrap_or_default()
}

fn extract_message(item: &Value) -> Option<CodexThreadMessage> {
    let id = item.get("id")?.as_str()?.to_owned();
    let item_type = item.get("type")?.as_str()?;
    match item_type {
        "agentMessage" => Some(CodexThreadMessage {
            id,
            role: "assistant".to_owned(),
            text: item
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            phase: item
                .get("phase")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
        }),
        "userMessage" => {
            let text = item
                .get("content")
                .and_then(Value::as_array)
                .map(|content| {
                    content
                        .iter()
                        .filter_map(|entry| match entry.get("type").and_then(Value::as_str) {
                            Some("text") => entry
                                .get("text")
                                .and_then(Value::as_str)
                                .map(ToOwned::to_owned),
                            Some("image") => Some("[image]".to_owned()),
                            Some("localImage") => Some("[local image]".to_owned()),
                            Some("skill") => entry
                                .get("name")
                                .and_then(Value::as_str)
                                .map(|name| format!("[skill:{name}]")),
                            Some("mention") => entry
                                .get("name")
                                .and_then(Value::as_str)
                                .map(|name| format!("[mention:{name}]")),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .into_iter()
                        .map(|entry| summarize_user_input_text(&entry))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();

            Some(CodexThreadMessage {
                id,
                role: "user".to_owned(),
                text,
                phase: None,
            })
        }
        _ => None,
    }
}

fn user_input_to_json(item: CodexUserInput) -> Value {
    match item {
        CodexUserInput::Text {
            text,
            text_elements,
        } => json!({
            "type": "text",
            "text": text,
            "text_elements": text_elements,
        }),
        CodexUserInput::Image { url } => json!({
            "type": "image",
            "url": url,
        }),
        CodexUserInput::LocalImage { path } => json!({
            "type": "localImage",
            "path": path,
        }),
        CodexUserInput::Skill { name, path } => json!({
            "type": "skill",
            "name": name,
            "path": path,
        }),
        CodexUserInput::Mention { name, path } => json!({
            "type": "mention",
            "name": name,
            "path": path,
        }),
    }
}

fn summarize_user_input_text(text: &str) -> String {
    if let Some(first_line) = text.lines().next() {
        if first_line.starts_with("[Butter context]") || first_line.starts_with("[Attached file:") {
            return first_line.to_owned();
        }
    }
    text.to_owned()
}

async fn read_codex_stdout<R>(
    reader: R,
    pending: Arc<Mutex<HashMap<i64, oneshot::Sender<RpcResult>>>>,
    events: Arc<Mutex<VecDeque<CodexEvent>>>,
) where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            push_event(
                &events,
                "protocol",
                None,
                None,
                None,
                json!({ "line": line }),
            );
            continue;
        };

        if let Some(id_value) = message.get("id") {
            if let Some(method) = message.get("method").and_then(Value::as_str) {
                let request_id = json_rpc_id_as_string(id_value);
                push_event(
                    &events,
                    "request",
                    Some(method.to_owned()),
                    None,
                    request_id,
                    message.get("params").cloned().unwrap_or(Value::Null),
                );
                continue;
            }

            if let Some(id) = id_value.as_i64() {
                if let Some(tx) = pending.lock().remove(&id) {
                    let result = if let Some(error) = message.get("error") {
                        Err(error.to_string())
                    } else {
                        Ok(message.get("result").cloned().unwrap_or(Value::Null))
                    };
                    let _ = tx.send(result);
                }
            }
            continue;
        }

        let method = message
            .get("method")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let text_delta = if method.as_deref() == Some("item/agentMessage/delta") {
            message
                .pointer("/params/delta")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        } else {
            None
        };
        push_event(
            &events,
            "notification",
            method,
            text_delta,
            None,
            message.get("params").cloned().unwrap_or(message),
        );
    }
}

async fn read_codex_stderr<R>(reader: R, events: Arc<Mutex<VecDeque<CodexEvent>>>)
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        push_event(
            &events,
            "stderr",
            Some("process/stderr".to_owned()),
            None,
            None,
            json!({ "line": line }),
        );
    }
}

fn push_event(
    events: &Arc<Mutex<VecDeque<CodexEvent>>>,
    kind: &str,
    method: Option<String>,
    text_delta: Option<String>,
    request_id: Option<String>,
    payload: Value,
) {
    let mut events = events.lock();
    if events.len() == MAX_EVENTS {
        events.pop_front();
    }
    events.push_back(CodexEvent {
        kind: kind.to_owned(),
        method,
        text_delta,
        request_id,
        payload,
    });
}

fn remove_request_event(
    events: &Arc<Mutex<VecDeque<CodexEvent>>>,
    request_id: &str,
    method: &str,
) {
    events.lock().retain(|event| {
        !(event.kind == "request"
            && event.request_id.as_deref() == Some(request_id)
            && event.method.as_deref() == Some(method))
    });
}

fn json_rpc_id_as_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}
