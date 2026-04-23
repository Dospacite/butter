use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use butter_flutter_service::RuntimeLogSnapshot;
use butter_inspector_service::InspectorWidgetNode;
use rmcp::ErrorData as McpError;
use rmcp::Json;
use rmcp::handler::server::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::schemars::JsonSchema;
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::RuntimeMcpContext;
use crate::error::{RuntimeErrorCode, RuntimeToolError, RuntimeToolErrorEnvelope};

#[derive(Clone)]
pub struct RuntimeMcpService {
    context: Arc<RuntimeMcpContext>,
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
}

impl RuntimeMcpService {
    pub fn new(context: Arc<RuntimeMcpContext>) -> Self {
        Self {
            context,
            tool_router: Self::tool_router(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct TapScreenParams {
    x: u32,
    y: u32,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ScrollScreenParams {
    direction: String,
    distance_ratio: Option<f32>,
    duration_ms: Option<u32>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct TypeTextParams {
    text: String,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ScreenshotResponse {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RuntimeToolErrorEnvelope>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct SelectedWidgetResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    widget_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    column: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_path: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RuntimeToolErrorEnvelope>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct WidgetSelectionResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RuntimeToolErrorEnvelope>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct WidgetTreeResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    root: Option<WidgetTreeNodeResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RuntimeToolErrorEnvelope>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct WidgetTreeNodeResponse {
    #[serde(rename = "type")]
    widget_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    column: Option<u64>,
    children: Vec<WidgetTreeNodeResponse>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct RuntimeLogLineResponse {
    stream: String,
    line: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    parsed: Option<Value>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct RuntimeLogsResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    logs: Option<Vec<RuntimeLogLineResponse>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    warnings: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exceptions: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stack_traces: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RuntimeToolErrorEnvelope>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ActionResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RuntimeToolErrorEnvelope>,
}

#[tool_router]
impl RuntimeMcpService {
    #[tool(
        description = "Capture a raw screenshot from the active Android device and return a base64 PNG payload."
    )]
    async fn capture_screenshot(&self) -> Result<Json<ScreenshotResponse>, McpError> {
        Ok(Json(self.capture_screenshot_impl().await))
    }

    #[tool(description = "Return the currently selected Flutter widget from the active runtime.")]
    async fn get_selected_widget(&self) -> Result<Json<SelectedWidgetResponse>, McpError> {
        Ok(Json(self.get_selected_widget_impl().await))
    }

    #[tool(
        description = "Enable Flutter widget selection mode inside Butter and the active runtime."
    )]
    async fn enable_widget_selection(&self) -> Result<Json<WidgetSelectionResponse>, McpError> {
        Ok(Json(self.set_widget_selection_impl(true).await))
    }

    #[tool(
        description = "Disable Flutter widget selection mode inside Butter and the active runtime."
    )]
    async fn disable_widget_selection(&self) -> Result<Json<WidgetSelectionResponse>, McpError> {
        Ok(Json(self.set_widget_selection_impl(false).await))
    }

    #[tool(
        description = "Return the normalized Flutter root widget summary tree for the active runtime."
    )]
    async fn get_widget_tree(&self) -> Result<Json<WidgetTreeResponse>, McpError> {
        Ok(Json(self.get_widget_tree_impl().await))
    }

    #[tool(
        description = "Return recent runtime logs plus extracted warnings, exceptions, and stack traces."
    )]
    async fn get_runtime_logs(&self) -> Result<Json<RuntimeLogsResponse>, McpError> {
        Ok(Json(self.get_runtime_logs_impl()))
    }

    #[tool(description = "Tap the active Android device at the given screen coordinates.")]
    async fn tap_screen(
        &self,
        params: Parameters<TapScreenParams>,
    ) -> Result<Json<ActionResponse>, McpError> {
        Ok(Json(self.tap_screen_impl(params.0).await))
    }

    #[tool(
        description = "Scroll the active Android device up or down using Butter's device controls."
    )]
    async fn scroll_screen(
        &self,
        params: Parameters<ScrollScreenParams>,
    ) -> Result<Json<ActionResponse>, McpError> {
        Ok(Json(self.scroll_screen_impl(params.0).await))
    }

    #[tool(description = "Type text into the active Android device.")]
    async fn type_text(
        &self,
        params: Parameters<TypeTextParams>,
    ) -> Result<Json<ActionResponse>, McpError> {
        Ok(Json(self.type_text_impl(params.0).await))
    }
}

#[tool_handler(
    instructions = "Butter runtime tools expose live Flutter inspector state, runtime logs, screenshots, and Android input controls for the active Butter session."
)]
impl ServerHandler for RuntimeMcpService {}

impl RuntimeMcpService {
    async fn capture_screenshot_impl(&self) -> ScreenshotResponse {
        match self.resolve_active_device_id().await {
            Ok(device_id) => match self
                .context
                .device
                .capture_screenshot_bytes(&device_id)
                .await
            {
                Ok(bytes) => screenshot_response(&bytes),
                Err(error) => ScreenshotResponse::from_error(internal_error(error.to_string())),
            },
            Err(error) => ScreenshotResponse::from_error(error),
        }
    }

    async fn get_selected_widget_impl(&self) -> SelectedWidgetResponse {
        let vm_service_uri = match self.sync_inspector_with_runtime() {
            Ok(uri) => uri,
            Err(error) => return SelectedWidgetResponse::from_error(error),
        };
        let _ = vm_service_uri;
        match self.context.inspector.selected_widget().await {
            Ok(widget) => SelectedWidgetResponse {
                widget_type: Some(widget.widget_type),
                file: widget.file.and_then(|file| {
                    normalize_project_path(
                        &file,
                        self.context.session.project_root().as_deref(),
                    )
                }),
                line: widget.line,
                column: widget.column,
                parent_path: Some(widget.parent_path),
                error: None,
            },
            Err(error) => {
                if error
                    .to_string()
                    .to_ascii_lowercase()
                    .contains("currently selected")
                {
                    SelectedWidgetResponse::from_error(RuntimeToolError::new(
                        RuntimeErrorCode::WidgetNotSelected,
                        "No Flutter widget is currently selected.",
                    ))
                } else {
                    SelectedWidgetResponse::from_error(RuntimeToolError::new(
                        RuntimeErrorCode::InspectorUnavailable,
                        error.to_string(),
                    ))
                }
            }
        }
    }

    async fn set_widget_selection_impl(&self, enabled: bool) -> WidgetSelectionResponse {
        if let Err(error) = self.sync_inspector_with_runtime() {
            return WidgetSelectionResponse::from_error(error);
        }
        self.context.session.set_inspect_mode(enabled);
        if enabled {
            self.context.device.enable_inspect_mode();
        } else {
            self.context.device.disable_inspect_mode();
        }
        let inspector_result = if enabled {
            self.context.inspector.enable_inspector().await
        } else {
            self.context.inspector.disable_inspector().await
        };
        match inspector_result {
            Ok(()) => WidgetSelectionResponse {
                enabled: Some(enabled),
                error: None,
            },
            Err(error) => WidgetSelectionResponse::from_error(RuntimeToolError::new(
                RuntimeErrorCode::InspectorUnavailable,
                error.to_string(),
            )),
        }
    }

    async fn get_widget_tree_impl(&self) -> WidgetTreeResponse {
        if let Err(error) = self.sync_inspector_with_runtime() {
            return WidgetTreeResponse::from_error(error);
        }
        match self.context.inspector.get_widget_tree().await {
            Ok(root) => WidgetTreeResponse {
                root: Some(normalize_widget_tree_response(
                    &root,
                    self.context.session.project_root().as_deref(),
                )),
                error: None,
            },
            Err(error) => WidgetTreeResponse::from_error(RuntimeToolError::new(
                RuntimeErrorCode::InspectorUnavailable,
                error.to_string(),
            )),
        }
    }

    fn get_runtime_logs_impl(&self) -> RuntimeLogsResponse {
        let snapshot = self.context.flutter.log_snapshot(200);
        runtime_logs_response(&snapshot)
    }

    async fn tap_screen_impl(&self, params: TapScreenParams) -> ActionResponse {
        match self.resolve_active_device_id().await {
            Ok(device_id) => match self.context.device.tap(device_id, params.x, params.y).await {
                Ok(()) => ActionResponse {
                    ok: Some(true),
                    error: None,
                },
                Err(error) => ActionResponse::from_error(internal_error(error.to_string())),
            },
            Err(error) => ActionResponse::from_error(error),
        }
    }

    async fn scroll_screen_impl(&self, params: ScrollScreenParams) -> ActionResponse {
        let distance_ratio = params.distance_ratio.unwrap_or(0.6);
        let duration_ms = params.duration_ms.unwrap_or(250).clamp(50, 5_000);
        if !matches!(params.direction.as_str(), "up" | "down") {
            return ActionResponse::from_error(RuntimeToolError::new(
                RuntimeErrorCode::InvalidInput,
                "scroll_screen.direction must be either 'up' or 'down'.",
            ));
        }

        match self.resolve_active_device_id().await {
            Ok(device_id) => match self
                .context
                .device
                .scroll_vertical(device_id, &params.direction, distance_ratio, duration_ms)
                .await
            {
                Ok(()) => ActionResponse {
                    ok: Some(true),
                    error: None,
                },
                Err(error) => ActionResponse::from_error(internal_error(error.to_string())),
            },
            Err(error) => ActionResponse::from_error(error),
        }
    }

    async fn type_text_impl(&self, params: TypeTextParams) -> ActionResponse {
        if params.text.is_empty() {
            return ActionResponse::from_error(RuntimeToolError::new(
                RuntimeErrorCode::InvalidInput,
                "type_text.text must not be empty.",
            ));
        }

        match self.resolve_active_device_id().await {
            Ok(device_id) => match self.context.device.type_text(device_id, params.text).await {
                Ok(()) => ActionResponse {
                    ok: Some(true),
                    error: None,
                },
                Err(error) => ActionResponse::from_error(internal_error(error.to_string())),
            },
            Err(error) => ActionResponse::from_error(error),
        }
    }

    async fn resolve_active_device_id(&self) -> Result<String, RuntimeToolError> {
        let preferred = self.context.session.active_device_id();
        let mirror_device = self
            .context
            .device
            .mirror_session_status()
            .map(|session| session.device_id);
        let device_id =
            resolve_active_device_candidate(preferred.as_deref(), mirror_device.as_deref())
                .ok_or_else(|| {
                    RuntimeToolError::new(
                        RuntimeErrorCode::DeviceNotFound,
                        "No active Android device is selected in Butter.",
                    )
                })?;
        let devices = self
            .context
            .device
            .list_devices()
            .await
            .map_err(|error| internal_error(error.to_string()))?;
        match devices.into_iter().find(|device| device.id == device_id) {
            Some(device) if device.state == "device" => Ok(device.id),
            Some(_) => Err(RuntimeToolError::new(
                RuntimeErrorCode::DeviceDisconnected,
                format!("Android device {device_id} is connected but not ready."),
            )),
            None => Err(RuntimeToolError::new(
                RuntimeErrorCode::DeviceDisconnected,
                format!("Android device {device_id} is no longer connected."),
            )),
        }
    }

    fn sync_inspector_with_runtime(&self) -> Result<String, RuntimeToolError> {
        let status = self.context.flutter.status();
        if !status.running {
            return Err(RuntimeToolError::new(
                RuntimeErrorCode::FlutterRuntimeNotReady,
                "Flutter runtime is not running.",
            ));
        }
        let vm_service_uri = status.vm_service_uri.ok_or_else(|| {
            RuntimeToolError::new(
                RuntimeErrorCode::VmServiceUnavailable,
                "Flutter VM service is not available yet.",
            )
        })?;
        self.context
            .inspector
            .set_vm_service_uri(vm_service_uri.clone());
        Ok(vm_service_uri)
    }
}

fn resolve_active_device_candidate(
    preferred_device_id: Option<&str>,
    mirror_device_id: Option<&str>,
) -> Option<String> {
    preferred_device_id
        .filter(|device_id| !device_id.trim().is_empty())
        .or(mirror_device_id.filter(|device_id| !device_id.trim().is_empty()))
        .map(ToOwned::to_owned)
}

impl ScreenshotResponse {
    fn from_error(error: RuntimeToolError) -> Self {
        Self {
            kind: None,
            format: None,
            data: None,
            error: Some(error.envelope()),
        }
    }
}

impl SelectedWidgetResponse {
    fn from_error(error: RuntimeToolError) -> Self {
        Self {
            widget_type: None,
            file: None,
            line: None,
            column: None,
            parent_path: None,
            error: Some(error.envelope()),
        }
    }
}

impl WidgetSelectionResponse {
    fn from_error(error: RuntimeToolError) -> Self {
        Self {
            enabled: None,
            error: Some(error.envelope()),
        }
    }
}

impl WidgetTreeResponse {
    fn from_error(error: RuntimeToolError) -> Self {
        Self {
            root: None,
            error: Some(error.envelope()),
        }
    }
}

impl ActionResponse {
    fn from_error(error: RuntimeToolError) -> Self {
        Self {
            ok: None,
            error: Some(error.envelope()),
        }
    }
}

fn screenshot_response(bytes: &[u8]) -> ScreenshotResponse {
    ScreenshotResponse {
        kind: Some("image".to_owned()),
        format: Some("png".to_owned()),
        data: Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
        error: None,
    }
}

fn map_runtime_log_line(line: &butter_shared::RuntimeLogLine) -> RuntimeLogLineResponse {
    RuntimeLogLineResponse {
        stream: line.stream.clone(),
        line: line.line.clone(),
        parsed: line.parsed.clone(),
    }
}

fn runtime_logs_response(snapshot: &RuntimeLogSnapshot) -> RuntimeLogsResponse {
    RuntimeLogsResponse {
        logs: Some(snapshot.logs.iter().map(map_runtime_log_line).collect()),
        warnings: Some(snapshot.warnings.clone()),
        exceptions: Some(snapshot.exceptions.clone()),
        stack_traces: Some(snapshot.stack_traces.clone()),
        error: None,
    }
}

fn normalize_widget_tree_response(
    node: &InspectorWidgetNode,
    project_root: Option<&str>,
) -> WidgetTreeNodeResponse {
    WidgetTreeNodeResponse {
        widget_type: node.widget_type.clone(),
        description: node.description.clone(),
        file: node
            .file
            .as_deref()
            .and_then(|file| normalize_project_path(file, project_root)),
        line: node.line,
        column: node.column,
        children: node
            .children
            .iter()
            .map(|child| normalize_widget_tree_response(child, project_root))
            .collect(),
    }
}

fn normalize_project_path(path: &str, project_root: Option<&str>) -> Option<String> {
    if path.trim().is_empty() {
        return None;
    }
    let candidate = PathBuf::from(path);
    if let Some(root) = project_root.map(Path::new) {
        if let Ok(relative) = candidate.strip_prefix(root) {
            return Some(relative.to_string_lossy().into_owned());
        }
    }
    Some(candidate.to_string_lossy().into_owned())
}

fn internal_error(message: String) -> RuntimeToolError {
    RuntimeToolError::new(RuntimeErrorCode::InternalError, message)
}

#[cfg(test)]
mod tests {
    use butter_shared::RuntimeLogLine;
    use serde_json::json;

    use super::*;

    fn log(line: &str) -> RuntimeLogLine {
        RuntimeLogLine {
            stream: "stdout".to_owned(),
            line: line.to_owned(),
            parsed: None,
        }
    }

    #[test]
    fn resolves_active_device_from_backend_state_first() {
        assert_eq!(
            resolve_active_device_candidate(Some("emulator-5554"), Some("device-1")),
            Some("emulator-5554".to_owned())
        );
        assert_eq!(
            resolve_active_device_candidate(None, Some("device-1")),
            Some("device-1".to_owned())
        );
        assert_eq!(resolve_active_device_candidate(None, None), None);
    }

    #[test]
    fn maps_structured_error_envelope() {
        let error = RuntimeToolError::new(RuntimeErrorCode::DeviceNotFound, "missing device")
            .with_details(json!({ "hint": "Select a device in Butter" }));

        assert_eq!(
            serde_json::to_value(error.envelope()).unwrap(),
            json!({
                "code": "DEVICE_NOT_FOUND",
                "message": "missing device",
                "details": { "hint": "Select a device in Butter" },
            })
        );
    }

    #[test]
    fn builds_screenshot_image_envelope() {
        let response = screenshot_response(b"png-bytes");
        let value = serde_json::to_value(response).unwrap();
        assert_eq!(value["type"], "image");
        assert_eq!(value["format"], "png");
        assert_eq!(
            value["data"],
            json!(base64::engine::general_purpose::STANDARD.encode(b"png-bytes"))
        );
    }

    #[test]
    fn normalizes_widget_tree_paths() {
        let response = normalize_widget_tree_response(
            &InspectorWidgetNode {
                widget_type: "Scaffold".to_owned(),
                description: Some("Scaffold".to_owned()),
                file: Some("/workspace/lib/main.dart".to_owned()),
                line: Some(10),
                column: Some(2),
                children: vec![InspectorWidgetNode {
                    widget_type: "Text".to_owned(),
                    description: Some("Text".to_owned()),
                    file: Some("/workspace/lib/widgets/label.dart".to_owned()),
                    line: Some(4),
                    column: Some(6),
                    children: Vec::new(),
                }],
            },
            Some("/workspace"),
        );

        let value = serde_json::to_value(response).unwrap();
        assert_eq!(value["file"], "lib/main.dart");
        assert_eq!(value["children"][0]["file"], "lib/widgets/label.dart");
    }

    #[test]
    fn shapes_runtime_log_response() {
        let snapshot = RuntimeLogSnapshot {
            logs: vec![log("line 1"), log("line 2")],
            warnings: vec!["warn".to_owned()],
            exceptions: vec!["exception".to_owned()],
            stack_traces: vec!["#0 frame".to_owned()],
        };

        let response = runtime_logs_response(&snapshot);
        let value = serde_json::to_value(response).unwrap();
        assert_eq!(value["warnings"], json!(["warn"]));
        assert_eq!(value["exceptions"], json!(["exception"]));
        assert_eq!(value["stackTraces"], json!(["#0 frame"]));
    }
}
