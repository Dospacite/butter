use std::collections::VecDeque;
use std::process::Stdio;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use butter_shared::{FlutterRuntimeStatus, FlutterStartRequest, RuntimeLogLine};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};

const MAX_LOG_LINES: usize = 2_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeLogSnapshot {
    pub logs: Vec<RuntimeLogLine>,
    pub warnings: Vec<String>,
    pub exceptions: Vec<String>,
    pub stack_traces: Vec<String>,
}

#[derive(Default)]
pub struct FlutterRuntimeService {
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    logs: Arc<Mutex<VecDeque<RuntimeLogLine>>>,
    vm_service_uri: Arc<Mutex<Option<String>>>,
    pid: Mutex<Option<u32>>,
}

impl FlutterRuntimeService {
    pub async fn start_flutter_project(
        &self,
        request: FlutterStartRequest,
    ) -> Result<FlutterRuntimeStatus> {
        self.stop_app().await?;

        let mut command = Command::new("flutter");
        command
            .arg("run")
            .arg("--machine")
            .current_dir(&request.path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if let Some(device_id) = &request.device_id {
            command.arg("-d").arg(device_id);
        }

        let mut child = command
            .spawn()
            .context("failed to start flutter run --machine")?;
        let pid = child.id();
        let stdin = child.stdin.take();
        let stdout = child
            .stdout
            .take()
            .context("flutter stdout was not captured")?;
        let stderr = child
            .stderr
            .take()
            .context("flutter stderr was not captured")?;

        *self.stdin.lock() = stdin;
        *self.vm_service_uri.lock() = None;
        *self.pid.lock() = pid;
        self.logs.lock().clear();

        let log_sink = self.logs.clone();
        let vm_sink = self.vm_service_uri.clone();
        tokio::spawn(async move {
            read_stream("stdout", stdout, log_sink, vm_sink).await;
        });

        let log_sink = self.logs.clone();
        let vm_sink = self.vm_service_uri.clone();
        tokio::spawn(async move {
            read_stream("stderr", stderr, log_sink, vm_sink).await;
        });

        *self.child.lock() = Some(child);
        Ok(self.status())
    }

    pub async fn hot_reload(&self) -> Result<()> {
        self.write_command("r\n").await
    }

    pub async fn hot_restart(&self) -> Result<()> {
        self.write_command("R\n").await
    }

    pub async fn stop_app(&self) -> Result<()> {
        let _ = self.write_command("q\n").await;
        let child = self.child.lock().take();
        if let Some(mut child) = child {
            let _ = child.kill().await;
        }
        *self.stdin.lock() = None;
        *self.pid.lock() = None;
        *self.vm_service_uri.lock() = None;
        Ok(())
    }

    pub fn status(&self) -> FlutterRuntimeStatus {
        let mut child = self.child.lock();
        let running = if let Some(process) = child.as_mut() {
            match process.try_wait() {
                Ok(Some(_)) => {
                    *child = None;
                    *self.stdin.lock() = None;
                    *self.pid.lock() = None;
                    *self.vm_service_uri.lock() = None;
                    false
                }
                Ok(None) => true,
                Err(_) => true,
            }
        } else {
            false
        };
        FlutterRuntimeStatus {
            running,
            pid: *self.pid.lock(),
            vm_service_uri: self.vm_service_uri.lock().clone(),
        }
    }

    pub fn logs(&self) -> Vec<RuntimeLogLine> {
        self.logs.lock().iter().cloned().collect()
    }

    pub fn log_snapshot(&self, max_logs: usize) -> RuntimeLogSnapshot {
        classify_runtime_logs(&self.logs(), max_logs)
    }

    async fn write_command(&self, command: &str) -> Result<()> {
        let stdin = self.stdin.lock().take();
        let Some(mut stdin) = stdin else {
            return Err(anyhow!("flutter run is not active"));
        };
        stdin
            .write_all(command.as_bytes())
            .await
            .context("failed to write to flutter run stdin")?;
        *self.stdin.lock() = Some(stdin);
        Ok(())
    }
}

async fn read_stream<R>(
    stream: &'static str,
    reader: R,
    logs: Arc<Mutex<VecDeque<RuntimeLogLine>>>,
    vm_service_uri: Arc<Mutex<Option<String>>>,
) where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let parsed = serde_json::from_str::<Value>(&line).ok();
        if let Some(uri) = parsed
            .as_ref()
            .and_then(find_vm_service_uri)
            .or_else(|| find_vm_service_uri_in_text(&line))
        {
            *vm_service_uri.lock() = Some(uri);
        }
        push_log(
            &logs,
            RuntimeLogLine {
                stream: stream.to_owned(),
                line,
                parsed,
            },
        );
    }
}

fn push_log(logs: &Arc<Mutex<VecDeque<RuntimeLogLine>>>, line: RuntimeLogLine) {
    let mut logs = logs.lock();
    if logs.len() == MAX_LOG_LINES {
        logs.pop_front();
    }
    logs.push_back(line);
}

fn find_vm_service_uri(value: &Value) -> Option<String> {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if matches!(
                    key.as_str(),
                    "vmServiceUri" | "vmServiceUrl" | "observatoryUri" | "wsUri" | "ddsUri"
                ) {
                    if let Some(uri) = value.as_str() {
                        if let Some(uri) = normalize_vm_service_uri(uri) {
                            return Some(uri);
                        }
                    }
                }
                if let Some(uri) = find_vm_service_uri(value) {
                    return Some(uri);
                }
            }
            None
        }
        Value::Array(values) => values.iter().find_map(find_vm_service_uri),
        _ => None,
    }
}

fn find_vm_service_uri_in_text(line: &str) -> Option<String> {
    line.split_whitespace().find_map(normalize_vm_service_uri)
}

fn normalize_vm_service_uri(value: &str) -> Option<String> {
    let trimmed = value.trim_matches(|character: char| {
        character.is_whitespace()
            || matches!(character, '"' | '\'' | ',' | ';' | ')' | '(' | ']' | '[')
    });

    let normalized = if let Some(rest) = trimmed.strip_prefix("ws://") {
        format!("http://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_owned()
    } else {
        return None;
    };

    let normalized = normalized
        .trim_end_matches('/')
        .trim_end_matches("/ws")
        .to_owned();
    if normalized.is_empty() {
        return None;
    }

    Some(format!("{normalized}/"))
}

pub fn classify_runtime_logs(lines: &[RuntimeLogLine], max_logs: usize) -> RuntimeLogSnapshot {
    let max_logs = max_logs.max(1);
    let logs = lines
        .iter()
        .rev()
        .take(max_logs)
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>();

    let mut warnings = Vec::new();
    let mut exceptions = Vec::new();
    let mut stack_traces = Vec::new();
    let mut pending_stack = Vec::<String>::new();

    for line in logs.iter().map(|entry| entry.line.trim()) {
        if line.is_empty() {
            if !pending_stack.is_empty() {
                stack_traces.push(pending_stack.join("\n"));
                pending_stack.clear();
            }
            continue;
        }

        let lowercase = line.to_ascii_lowercase();
        if lowercase.contains("warning")
            || lowercase.contains("warn:")
            || lowercase.starts_with("w/")
            || lowercase.starts_with("[warn")
        {
            warnings.push(line.to_owned());
        }

        if lowercase.contains("exception")
            || lowercase.contains("error:")
            || lowercase.contains("uncaught")
            || lowercase.contains("fluttererror")
        {
            exceptions.push(line.to_owned());
        }

        if is_stack_trace_line(line) {
            pending_stack.push(line.to_owned());
        } else if !pending_stack.is_empty() {
            stack_traces.push(pending_stack.join("\n"));
            pending_stack.clear();
        }
    }

    if !pending_stack.is_empty() {
        stack_traces.push(pending_stack.join("\n"));
    }

    RuntimeLogSnapshot {
        logs,
        warnings: dedupe_preserve_order(warnings),
        exceptions: dedupe_preserve_order(exceptions),
        stack_traces: dedupe_preserve_order(stack_traces),
    }
}

fn is_stack_trace_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("#0")
        || trimmed.starts_with("#1")
        || trimmed.starts_with("#2")
        || trimmed.starts_with("#3")
        || trimmed.starts_with("at ")
        || trimmed.starts_with("Caused by:")
        || trimmed.starts_with("Stack trace:")
}

fn dedupe_preserve_order(items: Vec<String>) -> Vec<String> {
    let mut deduped = Vec::new();
    for item in items {
        if !deduped.contains(&item) {
            deduped.push(item);
        }
    }
    deduped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(line: &str) -> RuntimeLogLine {
        RuntimeLogLine {
            stream: "stdout".to_owned(),
            line: line.to_owned(),
            parsed: None,
        }
    }

    #[test]
    fn normalizes_vm_service_websocket_url() {
        let normalized = normalize_vm_service_uri("ws://127.0.0.1:12345/abcd=/ws");
        assert_eq!(normalized.as_deref(), Some("http://127.0.0.1:12345/abcd=/"));
    }

    #[test]
    fn classifies_runtime_log_snapshot() {
        let snapshot = classify_runtime_logs(
            &[
                log("W/Flutter: Warning: frame budget exceeded"),
                log("Unhandled Exception: Boom"),
                log("#0      main (package:app/main.dart:10:3)"),
                log("#1      _start (dart:isolate-patch/isolate_patch.dart:300:19)"),
                log("normal line"),
            ],
            200,
        );

        assert_eq!(snapshot.logs.len(), 5);
        assert_eq!(
            snapshot.warnings,
            vec!["W/Flutter: Warning: frame budget exceeded"]
        );
        assert_eq!(snapshot.exceptions, vec!["Unhandled Exception: Boom"]);
        assert_eq!(
            snapshot.stack_traces,
            vec![
                "#0      main (package:app/main.dart:10:3)\n#1      _start (dart:isolate-patch/isolate_patch.dart:300:19)"
            ]
        );
    }
}
