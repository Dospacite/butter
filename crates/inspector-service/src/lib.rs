use anyhow::{Context, Result, anyhow};
use butter_shared::InspectorWidgetPayload;
use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InspectorWidgetNode {
    #[serde(rename = "type")]
    pub widget_type: String,
    pub description: Option<String>,
    pub file: Option<String>,
    pub line: Option<u64>,
    pub column: Option<u64>,
    #[serde(default)]
    pub children: Vec<InspectorWidgetNode>,
}

#[derive(Default)]
pub struct InspectorService {
    vm_service_uri: Mutex<Option<String>>,
}

impl InspectorService {
    pub fn set_vm_service_uri(&self, uri: String) {
        *self.vm_service_uri.lock() = Some(uri);
    }

    pub async fn enable_inspector(&self) -> Result<()> {
        self.call_extension("ext.flutter.inspector.show", json!({ "enabled": "true" }))
            .await
            .map(|_| ())
    }

    pub async fn disable_inspector(&self) -> Result<()> {
        self.call_extension("ext.flutter.inspector.show", json!({ "enabled": "false" }))
            .await
            .map(|_| ())
    }

    pub async fn selected_widget(&self) -> Result<InspectorWidgetPayload> {
        let widget = self
            .call_extension(
                "ext.flutter.inspector.getSelectedSummaryWidget",
                json!({ "objectGroup": "butter-selection" }),
            )
            .await
            .context("failed to read selected Flutter widget")?;

        let raw = decode_inspector_result(widget)?;
        if raw.is_null() {
            return Err(anyhow!("no Flutter inspector widget is currently selected"));
        }

        let normalized = normalize_widget_node(&raw)
            .ok_or_else(|| anyhow!("failed to normalize selected widget"))?;
        let parent_path = self.parent_path(&raw).await.unwrap_or_else(|_| Vec::new());
        let layout_metadata = self.layout_metadata().await.ok();

        Ok(InspectorWidgetPayload {
            widget_type: normalized.widget_type,
            file: normalized.file,
            line: normalized.line,
            column: normalized.column,
            parent_path,
            layout_metadata,
            raw,
        })
    }

    pub async fn get_widget_tree(&self) -> Result<InspectorWidgetNode> {
        let response = self
            .call_extension(
                "ext.flutter.inspector.getRootWidgetSummaryTree",
                json!({
                    "groupName": "butter-tree",
                    "objectGroup": "butter-tree",
                }),
            )
            .await
            .context("failed to read Flutter widget tree")?;
        let raw = decode_inspector_result(response)?;
        normalize_widget_tree_root(&raw)
            .ok_or_else(|| anyhow!("inspector did not return a widget tree"))
    }

    async fn parent_path(&self, widget: &Value) -> Result<Vec<String>> {
        let Some(id) = read_string_key(widget, &["valueId", "objectId", "id"]) else {
            return Ok(vec![]);
        };
        let response = self
            .call_extension(
                "ext.flutter.inspector.getParentChain",
                json!({ "arg": id, "objectGroup": "butter-parent-chain" }),
            )
            .await?;
        let raw = decode_inspector_result(response)?;
        let mut names = Vec::new();
        collect_descriptions(&raw, &mut names);
        names.dedup();
        Ok(names)
    }

    async fn layout_metadata(&self) -> Result<Value> {
        let response = self
            .call_extension(
                "ext.flutter.inspector.getLayoutExplorerNode",
                json!({ "objectGroup": "butter-layout" }),
            )
            .await?;
        decode_inspector_result(response)
    }

    async fn call_extension(&self, method: &str, mut params: Value) -> Result<Value> {
        let isolate_id = self.isolate_id().await?;
        if let Value::Object(map) = &mut params {
            map.insert("isolateId".to_owned(), Value::String(isolate_id));
        }
        self.vm_rpc(method, params).await
    }

    async fn isolate_id(&self) -> Result<String> {
        let response = self.vm_rpc("getVM", json!({})).await?;
        response
            .pointer("/result/isolates/0/id")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .ok_or_else(|| anyhow!("VM service did not return a runnable isolate"))
    }

    async fn vm_rpc(&self, method: &str, params: Value) -> Result<Value> {
        let uri = self
            .vm_service_uri
            .lock()
            .clone()
            .ok_or_else(|| anyhow!("VM service URI is not configured"))?;
        let ws_url = to_vm_ws_url(&uri)?;
        let (mut stream, _) = connect_async(ws_url.as_str())
            .await
            .context("failed to connect to Flutter VM service websocket")?;

        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        });
        stream
            .send(Message::Text(request.to_string().into()))
            .await
            .context("failed to send VM service request")?;

        while let Some(message) = stream.next().await {
            let message = message.context("failed to read VM service response")?;
            let text = match message {
                Message::Text(text) => text,
                Message::Binary(bytes) => String::from_utf8_lossy(&bytes).to_string().into(),
                _ => continue,
            };
            let value: Value = serde_json::from_str(&text).context("invalid VM service JSON")?;
            if value.get("id").and_then(Value::as_i64) == Some(1) {
                if let Some(error) = value.get("error") {
                    return Err(anyhow!("VM service error: {error}"));
                }
                return Ok(value);
            }
        }

        Err(anyhow!(
            "VM service websocket closed before returning a response"
        ))
    }
}

fn to_vm_ws_url(uri: &str) -> Result<Url> {
    let mut url = Url::parse(uri).context("invalid VM service URI")?;
    url.set_scheme(match url.scheme() {
        "http" => "ws",
        "https" => "wss",
        scheme => return Err(anyhow!("unsupported VM service URI scheme: {scheme}")),
    })
    .map_err(|_| anyhow!("failed to set websocket scheme"))?;
    let mut path = url.path().trim_end_matches('/').to_owned();
    path.push_str("/ws");
    url.set_path(&path);
    Ok(url)
}

fn decode_inspector_result(response: Value) -> Result<Value> {
    let result = response
        .pointer("/result/result")
        .cloned()
        .or_else(|| response.get("result").cloned())
        .ok_or_else(|| anyhow!("inspector response did not include result"))?;
    match result {
        Value::String(text) => serde_json::from_str(&text).context("inspector result was not JSON"),
        other => Ok(other),
    }
}

fn normalize_widget_tree_root(value: &Value) -> Option<InspectorWidgetNode> {
    let candidate = value
        .get("result")
        .or_else(|| value.get("root"))
        .unwrap_or(value);
    normalize_widget_node(candidate)
}

fn read_string_key(value: &Value, keys: &[&str]) -> Option<String> {
    let object = value.as_object()?;
    for key in keys {
        if let Some(text) = object.get(*key).and_then(Value::as_str) {
            return Some(text.to_owned());
        }
    }
    None
}

fn read_number_key(value: &Value, keys: &[&str]) -> Option<u64> {
    let object = value.as_object()?;
    keys.iter()
        .find_map(|key| object.get(*key).and_then(Value::as_u64))
}

fn collect_descriptions(value: &Value, names: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if let Some(name) = map.get("description").and_then(Value::as_str) {
                if !name.is_empty() {
                    names.push(name.to_owned());
                }
            }
            for value in map.values() {
                collect_descriptions(value, names);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_descriptions(value, names);
            }
        }
        _ => {}
    }
}

fn normalize_widget_node(value: &Value) -> Option<InspectorWidgetNode> {
    let candidate = value
        .get("diagnostic")
        .or_else(|| value.get("node"))
        .unwrap_or(value);
    let location = candidate
        .get("creationLocation")
        .or_else(|| candidate.get("location"))
        .unwrap_or(candidate);
    let widget_type = read_string_key(
        candidate,
        &[
            "widgetRuntimeType",
            "description",
            "name",
            "type",
            "runtimeType",
        ],
    )
    .filter(|text| !text.is_empty())
    .unwrap_or_else(|| "Widget".to_owned());
    let description =
        read_string_key(candidate, &["description", "name"]).filter(|text| text != &widget_type);
    let file = read_string_key(location, &["file", "fileUri", "uri"]).map(normalize_source_file);
    let line = read_number_key(location, &["line"]);
    let column = read_number_key(location, &["column"]);
    let children = candidate
        .get("children")
        .and_then(Value::as_array)
        .or_else(|| candidate.get("childDiagnostics").and_then(Value::as_array))
        .map(|children| {
            children
                .iter()
                .filter_map(normalize_widget_node)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    Some(InspectorWidgetNode {
        widget_type,
        description,
        file,
        line,
        column,
        children,
    })
}

fn normalize_source_file(file: String) -> String {
    if let Ok(url) = Url::parse(&file) {
        if url.scheme() == "file" {
            if let Ok(path) = url.to_file_path() {
                return path.to_string_lossy().into_owned();
            }
        }
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_selected_widget_payload() {
        let payload = json!({
            "result": {
                "description": "Scaffold",
                "widgetRuntimeType": "Scaffold",
                "creationLocation": {
                    "file": "file:///workspace/lib/main.dart",
                    "line": 12,
                    "column": 8
                }
            }
        });

        let decoded = decode_inspector_result(payload).expect("payload should decode");
        let node = normalize_widget_node(&decoded).expect("node should normalize");

        assert_eq!(node.widget_type, "Scaffold");
        assert_eq!(node.file.as_deref(), Some("/workspace/lib/main.dart"));
        assert_eq!(node.line, Some(12));
        assert_eq!(node.column, Some(8));
    }

    #[test]
    fn normalizes_widget_tree_children() {
        let payload = json!({
            "result": {
                "diagnostic": {
                    "description": "MaterialApp",
                    "widgetRuntimeType": "MaterialApp",
                    "creationLocation": {
                        "fileUri": "file:///workspace/lib/app.dart",
                        "line": 3,
                        "column": 1
                    },
                    "children": [
                        {
                            "diagnostic": {
                                "description": "Scaffold",
                                "widgetRuntimeType": "Scaffold",
                                "creationLocation": {
                                    "fileUri": "file:///workspace/lib/main.dart",
                                    "line": 10,
                                    "column": 3
                                }
                            }
                        }
                    ]
                }
            }
        });

        let decoded = decode_inspector_result(payload).expect("payload should decode");
        let root = normalize_widget_tree_root(&decoded).expect("tree should normalize");

        assert_eq!(root.widget_type, "MaterialApp");
        assert_eq!(root.children.len(), 1);
        assert_eq!(root.children[0].widget_type, "Scaffold");
        assert_eq!(
            root.children[0].file.as_deref(),
            Some("/workspace/lib/main.dart")
        );
    }
}
