use rmcp::schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RuntimeErrorCode {
    DeviceNotFound,
    DeviceDisconnected,
    FlutterRuntimeNotReady,
    VmServiceUnavailable,
    WidgetNotSelected,
    InspectorUnavailable,
    InvalidInput,
    InternalError,
}

impl RuntimeErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DeviceNotFound => "DEVICE_NOT_FOUND",
            Self::DeviceDisconnected => "DEVICE_DISCONNECTED",
            Self::FlutterRuntimeNotReady => "FLUTTER_RUNTIME_NOT_READY",
            Self::VmServiceUnavailable => "VM_SERVICE_UNAVAILABLE",
            Self::WidgetNotSelected => "WIDGET_NOT_SELECTED",
            Self::InspectorUnavailable => "INSPECTOR_UNAVAILABLE",
            Self::InvalidInput => "INVALID_INPUT",
            Self::InternalError => "INTERNAL_ERROR",
        }
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeToolErrorEnvelope {
    pub code: RuntimeErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

#[derive(Debug, Error, Clone)]
#[error("{message}")]
pub struct RuntimeToolError {
    pub code: RuntimeErrorCode,
    pub message: String,
    pub details: Option<Value>,
}

impl RuntimeToolError {
    pub fn new(code: RuntimeErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: None,
        }
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn envelope(&self) -> RuntimeToolErrorEnvelope {
        RuntimeToolErrorEnvelope {
            code: self.code,
            message: self.message.clone(),
            details: self.details.clone(),
        }
    }
}
