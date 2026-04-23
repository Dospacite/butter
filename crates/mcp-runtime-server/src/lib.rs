mod error;
mod server;
mod tools;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use butter_device_service::DeviceService;
use butter_flutter_service::FlutterRuntimeService;
use butter_inspector_service::InspectorService;
use parking_lot::Mutex;

pub use error::{RuntimeErrorCode, RuntimeToolError};
pub use server::RuntimeMcpServer;

#[derive(Default)]
pub struct RuntimeSessionState {
    active_device_id: Mutex<Option<String>>,
    inspect_mode: AtomicBool,
    project_root: Mutex<Option<String>>,
}

impl RuntimeSessionState {
    pub fn active_device_id(&self) -> Option<String> {
        self.active_device_id.lock().clone()
    }

    pub fn set_active_device_id(&self, device_id: Option<String>) {
        *self.active_device_id.lock() = device_id.filter(|value| !value.trim().is_empty());
    }

    pub fn inspect_mode(&self) -> bool {
        self.inspect_mode.load(Ordering::SeqCst)
    }

    pub fn set_inspect_mode(&self, enabled: bool) {
        self.inspect_mode.store(enabled, Ordering::SeqCst);
    }

    pub fn project_root(&self) -> Option<String> {
        self.project_root.lock().clone()
    }

    pub fn set_project_root(&self, project_root: Option<String>) {
        *self.project_root.lock() = project_root.filter(|value| !value.trim().is_empty());
    }
}

#[derive(Clone)]
pub struct RuntimeMcpContext {
    pub device: Arc<DeviceService>,
    pub flutter: Arc<FlutterRuntimeService>,
    pub inspector: Arc<InspectorService>,
    pub session: Arc<RuntimeSessionState>,
}

impl RuntimeMcpContext {
    pub fn new(
        device: Arc<DeviceService>,
        flutter: Arc<FlutterRuntimeService>,
        inspector: Arc<InspectorService>,
        session: Arc<RuntimeSessionState>,
    ) -> Self {
        Self {
            device,
            flutter,
            inspector,
            session,
        }
    }
}
