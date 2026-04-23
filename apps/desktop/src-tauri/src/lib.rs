use std::sync::Arc;

use butter_chat_service::ChatService;
use butter_device_service::{DeviceService, MirrorEmbedTarget};
use butter_editor_service::EditorService;
use butter_flutter_service::FlutterRuntimeService;
use butter_inspector_service::InspectorService;
use butter_mcp_runtime_server::{RuntimeMcpContext, RuntimeMcpServer, RuntimeSessionState};
use butter_persistence_service::PersistenceService;
use butter_shared::{
    AdbCommandRequest, AdbServerStatus, AndroidDevice, AndroidVirtualDevice, CodexEvent,
    CodexModelInfo, CodexThreadResume, CodexThreadStart, CodexThreadState, CodexTurnRequest,
    CommandOutput, FileEntry, FlutterRuntimeStatus, FlutterStartRequest, GitOverview,
    InspectorWidgetPayload, MirrorBounds, MirrorEmbedRequest, MirrorFrame, MirrorNavRequest,
    MirrorScreenshot, MirrorScreenshotRequest, MirrorSession, MirrorStartRequest,
    MirrorSwipeRequest, MirrorTapRequest, RuntimeLogLine, SavedProject, WorkspaceSnapshot,
};
use tauri::{Manager, RunEvent, State, ipc::Channel};
use tokio::time::{Duration, sleep};

struct AppState {
    device: Arc<DeviceService>,
    flutter: Arc<FlutterRuntimeService>,
    inspector: Arc<InspectorService>,
    editor: EditorService,
    chat: Arc<ChatService>,
    persistence: Arc<PersistenceService>,
    runtime_session: Arc<RuntimeSessionState>,
    runtime_mcp: Arc<RuntimeMcpServer>,
    default_server_cwd: String,
}

impl AppState {
    async fn new(app_data_dir: std::path::PathBuf) -> anyhow::Result<Self> {
        let device = Arc::new(DeviceService::default());
        let flutter = Arc::new(FlutterRuntimeService::default());
        let inspector = Arc::new(InspectorService::default());
        let runtime_session = Arc::new(RuntimeSessionState::default());
        let runtime_mcp = Arc::new(
            RuntimeMcpServer::start(Arc::new(RuntimeMcpContext::new(
                Arc::clone(&device),
                Arc::clone(&flutter),
                Arc::clone(&inspector),
                Arc::clone(&runtime_session),
            )))
            .await?,
        );

        Ok(Self {
            device,
            flutter,
            inspector,
            editor: EditorService::default(),
            chat: Arc::new(ChatService::default()),
            persistence: Arc::new(PersistenceService::new(app_data_dir)?),
            runtime_session,
            runtime_mcp,
            default_server_cwd: default_server_cwd(),
        })
    }
}

type CommandResult<T> = Result<T, String>;

pub fn run() {
    let builder = tauri::Builder::default()
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            let state = tauri::async_runtime::block_on(AppState::new(app_data_dir))?;
            let chat = Arc::clone(&state.chat);
            let default_server_cwd = state.default_server_cwd.clone();
            app.manage(state);

            tauri::async_runtime::spawn(async move {
                let _ = chat.ensure_server_started(default_server_cwd, None).await;
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            workspace_snapshot,
            save_project,
            pick_project_directory,
            select_project,
            rename_project,
            delete_project,
            rename_thread,
            delete_thread,
            list_devices,
            adb_server_status,
            ensure_adb_server,
            kill_adb_server,
            run_adb_command,
            list_virtual_devices,
            launch_virtual_device,
            launch_scrcpy,
            stop_scrcpy,
            start_mirror_session,
            stop_mirror_session,
            mirror_session_status,
            mirror_frame,
            subscribe_mirror_frames,
            set_active_device,
            sync_mirror_embed,
            take_mirror_screenshot,
            send_mirror_tap,
            send_mirror_swipe,
            send_mirror_nav,
            enable_inspect_mode,
            disable_inspect_mode,
            start_flutter_project,
            hot_reload,
            hot_restart,
            stop_app,
            flutter_status,
            wait_for_vm_service,
            runtime_logs,
            set_vm_service_uri,
            sync_inspector_from_runtime,
            enable_flutter_inspector,
            disable_flutter_inspector,
            selected_widget,
            inspect_tap,
            list_project_files,
            read_project_file,
            save_project_file,
            start_dart_lsp,
            stop_dart_lsp,
            git_overview,
            git_switch_branch,
            git_init_repository,
            git_commit_repository,
            git_push_repository,
            github_publish_repository,
            start_codex_thread,
            resume_codex_thread,
            read_codex_thread,
            list_codex_models,
            send_codex_turn,
            codex_events,
            resolve_codex_request,
            interrupt_codex_turn,
            stop_codex
        ]);

    let app = builder
        .build(tauri::generate_context!())
        .unwrap_or_else(|error| panic!("failed to build Butter: {error}"));

    app.run(|app_handle, event| {
        if matches!(event, RunEvent::Exit) {
            if let Some(state) = app_handle.try_state::<AppState>() {
                let chat = Arc::clone(&state.chat);
                let runtime_mcp = Arc::clone(&state.runtime_mcp);
                tauri::async_runtime::block_on(async move {
                    let _ = chat.stop().await;
                    runtime_mcp.stop().await;
                });
            }
        }
    });
}

fn default_server_cwd() -> String {
    std::env::var("HOME")
        .ok()
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|path| path.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "/".to_owned())
}

fn embed_target_from_bounds(bounds: Option<&MirrorBounds>) -> Option<MirrorEmbedTarget> {
    bounds.map(|bounds| MirrorEmbedTarget {
        width: scaled_u32(bounds.width),
        height: scaled_u32(bounds.height),
    })
}

fn scaled_u32(value: f64) -> u32 {
    if !value.is_finite() {
        return 1;
    }
    value.round().clamp(1.0, u32::MAX as f64) as u32
}

#[tauri::command]
async fn workspace_snapshot(state: State<'_, AppState>) -> CommandResult<WorkspaceSnapshot> {
    state
        .chat
        .ensure_server_started(state.default_server_cwd.clone(), None)
        .await
        .map_err(to_command_error)?;
    Ok(state.persistence.snapshot(state.chat.server_ready()))
}

#[tauri::command]
fn save_project(state: State<'_, AppState>, path: String) -> CommandResult<SavedProject> {
    state
        .persistence
        .upsert_project(&path)
        .map_err(to_command_error)
}

#[tauri::command]
fn pick_project_directory() -> Option<String> {
    rfd::FileDialog::new()
        .pick_folder()
        .map(|path| path.to_string_lossy().into_owned())
}

#[tauri::command]
fn select_project(state: State<'_, AppState>, project_id: String) -> CommandResult<SavedProject> {
    let project = state
        .persistence
        .select_project(&project_id)
        .map_err(to_command_error)?;
    state
        .runtime_session
        .set_project_root(Some(project.root.clone()));
    Ok(project)
}

#[tauri::command]
fn rename_project(
    state: State<'_, AppState>,
    project_id: String,
    name: String,
) -> CommandResult<SavedProject> {
    state
        .persistence
        .rename_project(&project_id, &name)
        .map_err(to_command_error)
}

#[tauri::command]
fn delete_project(state: State<'_, AppState>, project_id: String) -> CommandResult<()> {
    state
        .persistence
        .delete_project(&project_id)
        .map_err(to_command_error)
}

#[tauri::command]
fn rename_thread(
    state: State<'_, AppState>,
    thread_id: String,
    title: String,
) -> CommandResult<butter_shared::SavedCodexThread> {
    state
        .persistence
        .rename_thread(&thread_id, &title)
        .map_err(to_command_error)
}

#[tauri::command]
fn delete_thread(state: State<'_, AppState>, thread_id: String) -> CommandResult<()> {
    state
        .persistence
        .delete_thread(&thread_id)
        .map_err(to_command_error)
}

#[tauri::command]
async fn list_devices(state: State<'_, AppState>) -> CommandResult<Vec<AndroidDevice>> {
    state.device.list_devices().await.map_err(to_command_error)
}

#[tauri::command]
async fn adb_server_status(state: State<'_, AppState>) -> CommandResult<AdbServerStatus> {
    Ok(state.device.adb_server_status().await)
}

#[tauri::command]
async fn ensure_adb_server(state: State<'_, AppState>) -> CommandResult<AdbServerStatus> {
    state
        .device
        .ensure_adb_server()
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn kill_adb_server(state: State<'_, AppState>) -> CommandResult<CommandOutput> {
    state
        .device
        .kill_adb_server()
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn run_adb_command(
    state: State<'_, AppState>,
    request: AdbCommandRequest,
) -> CommandResult<CommandOutput> {
    state
        .device
        .run_adb_command(request)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn list_virtual_devices(
    state: State<'_, AppState>,
) -> CommandResult<Vec<AndroidVirtualDevice>> {
    state
        .device
        .list_virtual_devices()
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn launch_virtual_device(
    state: State<'_, AppState>,
    avd_name: String,
) -> CommandResult<CommandOutput> {
    state
        .device
        .launch_virtual_device(avd_name)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn launch_scrcpy(
    state: State<'_, AppState>,
    device_id: String,
) -> CommandResult<MirrorSession> {
    let session = state
        .device
        .launch_scrcpy(device_id)
        .await
        .map_err(to_command_error)?;
    state
        .runtime_session
        .set_active_device_id(Some(session.device_id.clone()));
    Ok(session)
}

#[tauri::command]
async fn stop_scrcpy(state: State<'_, AppState>) -> CommandResult<()> {
    state.device.stop_scrcpy().await.map_err(to_command_error)
}

#[tauri::command]
async fn start_mirror_session(
    state: State<'_, AppState>,
    request: MirrorStartRequest,
) -> CommandResult<MirrorSession> {
    let embed_target = embed_target_from_bounds(request.bounds.as_ref());
    let session = state
        .device
        .start_mirror_session(request.device_id, embed_target)
        .await
        .map_err(to_command_error)?;
    state
        .runtime_session
        .set_active_device_id(Some(session.device_id.clone()));
    Ok(session)
}

#[tauri::command]
async fn stop_mirror_session(state: State<'_, AppState>) -> CommandResult<()> {
    state
        .device
        .stop_mirror_session()
        .await
        .map_err(to_command_error)
}

#[tauri::command]
fn mirror_session_status(state: State<'_, AppState>) -> Option<MirrorSession> {
    state.device.mirror_session_status()
}

#[tauri::command]
async fn mirror_frame(state: State<'_, AppState>) -> CommandResult<MirrorFrame> {
    state.device.mirror_frame().await.map_err(to_command_error)
}

#[tauri::command]
fn subscribe_mirror_frames(state: State<'_, AppState>, channel: Channel<Vec<u8>>) {
    let mut frames = state.device.subscribe_mirror_frames();
    tauri::async_runtime::spawn(async move {
        loop {
            match frames.recv().await {
                Ok(frame) => {
                    if channel.send(frame.as_ref().to_vec()).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

#[tauri::command]
fn set_active_device(state: State<'_, AppState>, device_id: Option<String>) {
    state.runtime_session.set_active_device_id(device_id);
}

#[tauri::command]
async fn sync_mirror_embed(
    state: State<'_, AppState>,
    request: MirrorEmbedRequest,
) -> CommandResult<MirrorSession> {
    let embed_target = embed_target_from_bounds(Some(&request.bounds))
        .ok_or_else(|| "missing mirror bounds".to_owned())?;
    state
        .device
        .sync_mirror_embed(embed_target)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn take_mirror_screenshot(
    state: State<'_, AppState>,
    request: MirrorScreenshotRequest,
) -> CommandResult<MirrorScreenshot> {
    state
        .device
        .mirror_screenshot(request)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn send_mirror_tap(
    state: State<'_, AppState>,
    request: MirrorTapRequest,
) -> CommandResult<()> {
    state
        .device
        .mirror_tap(request)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn send_mirror_swipe(
    state: State<'_, AppState>,
    request: MirrorSwipeRequest,
) -> CommandResult<()> {
    state
        .device
        .mirror_swipe(request)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn send_mirror_nav(
    state: State<'_, AppState>,
    request: MirrorNavRequest,
) -> CommandResult<()> {
    state
        .device
        .mirror_nav(request)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
fn enable_inspect_mode(state: State<'_, AppState>) {
    state.device.enable_inspect_mode();
    state.runtime_session.set_inspect_mode(true);
}

#[tauri::command]
fn disable_inspect_mode(state: State<'_, AppState>) {
    state.device.disable_inspect_mode();
    state.runtime_session.set_inspect_mode(false);
}

#[tauri::command]
async fn start_flutter_project(
    state: State<'_, AppState>,
    request: FlutterStartRequest,
) -> CommandResult<FlutterRuntimeStatus> {
    if let Some(device_id) = request.device_id.clone() {
        state.runtime_session.set_active_device_id(Some(device_id));
    }
    state
        .device
        .ensure_adb_server()
        .await
        .map_err(to_command_error)?;
    state
        .flutter
        .start_flutter_project(request)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn hot_reload(state: State<'_, AppState>) -> CommandResult<()> {
    state.flutter.hot_reload().await.map_err(to_command_error)
}

#[tauri::command]
async fn hot_restart(state: State<'_, AppState>) -> CommandResult<()> {
    state.flutter.hot_restart().await.map_err(to_command_error)
}

#[tauri::command]
async fn stop_app(state: State<'_, AppState>) -> CommandResult<()> {
    state.flutter.stop_app().await.map_err(to_command_error)
}

#[tauri::command]
fn flutter_status(state: State<'_, AppState>) -> FlutterRuntimeStatus {
    state.flutter.status()
}

#[tauri::command]
async fn wait_for_vm_service(
    state: State<'_, AppState>,
    timeout_ms: Option<u64>,
) -> CommandResult<String> {
    let timeout_ms = timeout_ms.unwrap_or(90_000).clamp(1_000, 180_000);
    let started_at = std::time::Instant::now();
    loop {
        let status = state.flutter.status();
        if let Some(uri) = status.vm_service_uri {
            state.inspector.set_vm_service_uri(uri.clone());
            return Ok(uri);
        }
        if !status.running {
            let last_log = state
                .flutter
                .logs()
                .into_iter()
                .rev()
                .find(|line| !line.line.trim().is_empty())
                .map(|line| line.line)
                .unwrap_or_else(|| {
                    "flutter run exited before exposing a VM service URI".to_owned()
                });
            return Err(last_log);
        }
        if started_at.elapsed() >= Duration::from_millis(timeout_ms) {
            return Err("Flutter started, but the VM service is not ready yet.".to_owned());
        }
        sleep(Duration::from_millis(800)).await;
    }
}

#[tauri::command]
fn runtime_logs(state: State<'_, AppState>) -> Vec<RuntimeLogLine> {
    state.flutter.logs()
}

#[tauri::command]
fn set_vm_service_uri(state: State<'_, AppState>, uri: String) {
    state.inspector.set_vm_service_uri(uri);
}

#[tauri::command]
fn sync_inspector_from_runtime(state: State<'_, AppState>) -> CommandResult<Option<String>> {
    let uri = state.flutter.status().vm_service_uri;
    if let Some(uri) = &uri {
        state.inspector.set_vm_service_uri(uri.clone());
    }
    Ok(uri)
}

#[tauri::command]
async fn enable_flutter_inspector(state: State<'_, AppState>) -> CommandResult<()> {
    state
        .inspector
        .enable_inspector()
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn disable_flutter_inspector(state: State<'_, AppState>) -> CommandResult<()> {
    state
        .inspector
        .disable_inspector()
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn selected_widget(state: State<'_, AppState>) -> CommandResult<InspectorWidgetPayload> {
    state
        .inspector
        .selected_widget()
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn inspect_tap(
    state: State<'_, AppState>,
    device_id: String,
    x: u32,
    y: u32,
) -> CommandResult<InspectorWidgetPayload> {
    state
        .runtime_session
        .set_active_device_id(Some(device_id.clone()));
    state
        .device
        .tap(device_id, x, y)
        .await
        .map_err(to_command_error)?;
    sleep(Duration::from_millis(250)).await;
    state
        .inspector
        .selected_widget()
        .await
        .map_err(to_command_error)
}

#[tauri::command]
fn list_project_files(state: State<'_, AppState>, root: String) -> CommandResult<Vec<FileEntry>> {
    state.editor.list_files(root).map_err(to_command_error)
}

#[tauri::command]
async fn read_project_file(
    state: State<'_, AppState>,
    root: String,
    path: String,
) -> CommandResult<String> {
    state
        .editor
        .read_file(root, path)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn save_project_file(
    state: State<'_, AppState>,
    root: String,
    path: String,
    content: String,
) -> CommandResult<()> {
    state
        .editor
        .save_file(root, path, content)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn start_dart_lsp(state: State<'_, AppState>, root: String) -> CommandResult<()> {
    state
        .editor
        .start_dart_lsp(root)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn stop_dart_lsp(state: State<'_, AppState>) -> CommandResult<()> {
    state.editor.stop_dart_lsp().await.map_err(to_command_error)
}

#[tauri::command]
async fn git_overview(state: State<'_, AppState>, root: String) -> CommandResult<GitOverview> {
    state.editor.git_overview(root).await.map_err(to_command_error)
}

#[tauri::command]
async fn git_switch_branch(
    state: State<'_, AppState>,
    root: String,
    branch: String,
) -> CommandResult<CommandOutput> {
    state
        .editor
        .git_switch_branch(root, branch)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn git_init_repository(
    state: State<'_, AppState>,
    root: String,
) -> CommandResult<CommandOutput> {
    state.editor.git_init(root).await.map_err(to_command_error)
}

#[tauri::command]
async fn git_commit_repository(
    state: State<'_, AppState>,
    root: String,
    message: String,
) -> CommandResult<CommandOutput> {
    state
        .editor
        .git_commit_all(root, message)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn git_push_repository(
    state: State<'_, AppState>,
    root: String,
) -> CommandResult<CommandOutput> {
    state.editor.git_push(root).await.map_err(to_command_error)
}

#[tauri::command]
async fn github_publish_repository(
    state: State<'_, AppState>,
    root: String,
    repo_name: String,
    private: bool,
) -> CommandResult<CommandOutput> {
    state
        .editor
        .github_publish(root, repo_name, private)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn start_codex_thread(
    state: State<'_, AppState>,
    project_id: String,
    model: Option<String>,
    sandbox_mode: Option<String>,
) -> CommandResult<CodexThreadState> {
    let project = state
        .persistence
        .select_project(&project_id)
        .map_err(to_command_error)?;
    let (session, thread_name, messages) = state
        .chat
        .start_thread(CodexThreadStart {
            cwd: project.root.clone(),
            model,
            mcp_runtime_url: Some(state.runtime_mcp.url().to_owned()),
            sandbox_mode,
        })
        .await
        .map_err(to_command_error)?;
    state
        .runtime_session
        .set_project_root(Some(project.root.clone()));

    let thread = state
        .persistence
        .save_thread(
            &project.id,
            session
                .provider_thread_id
                .as_deref()
                .ok_or_else(|| "Codex provider thread id is missing".to_owned())?,
            session.model.clone(),
            derive_thread_title(thread_name.as_deref()).unwrap_or_else(|| "New thread".to_owned()),
            derive_thread_summary(&messages),
        )
        .map_err(to_command_error)?;

    Ok(CodexThreadState {
        session,
        thread,
        messages,
    })
}

#[tauri::command]
async fn list_codex_models(state: State<'_, AppState>) -> CommandResult<Vec<CodexModelInfo>> {
    state
        .chat
        .list_models(state.default_server_cwd.clone())
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn resume_codex_thread(
    state: State<'_, AppState>,
    thread_id: String,
    sandbox_mode: Option<String>,
) -> CommandResult<CodexThreadState> {
    let existing = state
        .persistence
        .thread_by_id(&thread_id)
        .ok_or_else(|| "thread was not found".to_owned())?;
    let project = state
        .persistence
        .select_project(&existing.project_id)
        .map_err(to_command_error)?;

    let (session, provider_thread_id, thread_name, messages) = match state
        .chat
        .resume_thread(CodexThreadResume {
            cwd: project.root.clone(),
            provider_thread_id: existing.provider_thread_id.clone(),
            model: existing.model.clone(),
            mcp_runtime_url: Some(state.runtime_mcp.url().to_owned()),
            sandbox_mode: sandbox_mode.clone(),
        })
        .await
    {
        Ok((session, thread_name, messages)) => {
            let provider_thread_id = session
                .provider_thread_id
                .clone()
                .unwrap_or_else(|| existing.provider_thread_id.clone());
            (session, provider_thread_id, thread_name, messages)
        }
        Err(error) if is_recoverable_thread_resume_error(&error) => {
            let rebound = reopen_thread_provider(&state, &existing, &project, sandbox_mode.clone())
                .await
                .map_err(to_command_error)?;
            let session = state
                .chat
                .session()
                .ok_or_else(|| "Codex session is not started".to_owned())?;
            (session, rebound.provider_thread_id, Some(rebound.title), Vec::new())
        }
        Err(error) => return Err(to_command_error(error)),
    };
    state
        .runtime_session
        .set_project_root(Some(project.root.clone()));

    let thread = state
        .persistence
        .save_thread(
            &project.id,
            &provider_thread_id,
            session.model.clone().or(existing.model.clone()),
            derive_thread_title(thread_name.as_deref()).unwrap_or_else(|| existing.title.clone()),
            derive_thread_summary(&messages),
        )
        .map_err(to_command_error)?;

    Ok(CodexThreadState {
        session,
        thread,
        messages,
    })
}

#[tauri::command]
async fn send_codex_turn(
    state: State<'_, AppState>,
    request: CodexTurnRequest,
) -> CommandResult<CodexThreadState> {
    let thread_id = request
        .thread_id
        .clone()
        .ok_or_else(|| "thread id is required".to_owned())?;
    let existing = state
        .persistence
        .thread_by_id(&thread_id)
        .ok_or_else(|| "thread was not found".to_owned())?;
    let project = state
        .persistence
        .select_project(&existing.project_id)
        .map_err(to_command_error)?;

    let session_matches_thread = state
        .chat
        .session()
        .and_then(|session| session.provider_thread_id)
        .is_some_and(|provider_thread_id| provider_thread_id == existing.provider_thread_id);

    if !session_matches_thread {
        match state
            .chat
                .resume_thread(CodexThreadResume {
                    cwd: project.root.clone(),
                    provider_thread_id: existing.provider_thread_id.clone(),
                    model: existing.model.clone(),
                    mcp_runtime_url: Some(state.runtime_mcp.url().to_owned()),
                    sandbox_mode: request.sandbox_mode.clone(),
                })
            .await
        {
            Ok(_) => {}
            Err(error) if is_recoverable_thread_resume_error(&error) => {
                reopen_thread_provider(&state, &existing, &project, request.sandbox_mode.clone())
                    .await
                    .map_err(to_command_error)?;
            }
            Err(error) => return Err(to_command_error(error)),
        }
    }

    let response = match state.chat.send_turn(request.clone()).await {
        Ok(response) => response,
        Err(error) if is_no_rollout_error(&error) => {
            let latest = state
                .persistence
                .thread_by_id(&thread_id)
                .ok_or_else(|| "thread was not found".to_owned())?;
            match state
                .chat
                .resume_thread(CodexThreadResume {
                    cwd: project.root.clone(),
                    provider_thread_id: latest.provider_thread_id.clone(),
                    model: latest.model.clone(),
                    mcp_runtime_url: Some(state.runtime_mcp.url().to_owned()),
                    sandbox_mode: request.sandbox_mode.clone(),
                })
                .await
            {
                Ok(_) => {}
                Err(resume_error) if is_recoverable_thread_resume_error(&resume_error) => {
                    reopen_thread_provider(&state, &latest, &project, request.sandbox_mode.clone())
                        .await
                        .map_err(to_command_error)?;
                }
                Err(resume_error) => return Err(to_command_error(resume_error)),
            }
            state.chat.send_turn(request).await.map_err(to_command_error)?
        }
        Err(error) => return Err(to_command_error(error)),
    };

    let existing = state
        .persistence
        .thread_by_id(&thread_id)
        .ok_or_else(|| "thread was not found".to_owned())?;
    let session = state
        .chat
        .session()
        .ok_or_else(|| "Codex session is not started".to_owned())?;
    let provider_thread_id = session
        .provider_thread_id
        .clone()
        .unwrap_or(existing.provider_thread_id.clone());
    let (thread_name, messages) = read_thread_with_retry(
        &state.chat,
        provider_thread_id.clone(),
    )
    .await
    .map_err(to_command_error)?;

    let thread = state
        .persistence
        .save_thread(
            &existing.project_id,
            &provider_thread_id,
            session.model.clone().or(existing.model.clone()),
            derive_thread_title(thread_name.as_deref()).unwrap_or_else(|| existing.title.clone()),
            derive_thread_summary(&messages),
        )
        .map_err(to_command_error)?;

    let _ = response;

    Ok(CodexThreadState {
        session,
        thread,
        messages,
    })
}

#[tauri::command]
async fn read_codex_thread(
    state: State<'_, AppState>,
    thread_id: String,
) -> CommandResult<CodexThreadState> {
    let existing = state
        .persistence
        .thread_by_id(&thread_id)
        .ok_or_else(|| "thread was not found".to_owned())?;
    let project = state
        .persistence
        .select_project(&existing.project_id)
        .map_err(to_command_error)?;
    let session = state
        .chat
        .session()
        .ok_or_else(|| "Codex session is not started".to_owned())?;
    let provider_thread_id = session
        .provider_thread_id
        .clone()
        .filter(|provider_thread_id| provider_thread_id == &existing.provider_thread_id)
        .unwrap_or_else(|| existing.provider_thread_id.clone());
    let (thread_name, messages) = read_thread_with_retry(&state.chat, provider_thread_id.clone())
        .await
        .map_err(to_command_error)?;

    let thread = state
        .persistence
        .save_thread(
            &project.id,
            &provider_thread_id,
            session.model.clone().or(existing.model.clone()),
            derive_thread_title(thread_name.as_deref()).unwrap_or_else(|| existing.title.clone()),
            derive_thread_summary(&messages),
        )
        .map_err(to_command_error)?;

    Ok(CodexThreadState {
        session,
        thread,
        messages,
    })
}

#[tauri::command]
fn codex_events(state: State<'_, AppState>) -> Vec<CodexEvent> {
    state.chat.events()
}

#[tauri::command]
async fn resolve_codex_request(
    state: State<'_, AppState>,
    request_id: String,
    method: String,
    accept: bool,
) -> CommandResult<()> {
    state
        .chat
        .resolve_request(request_id, method, accept)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn interrupt_codex_turn(
    state: State<'_, AppState>,
    thread_id: String,
    turn_id: String,
) -> CommandResult<()> {
    state
        .chat
        .interrupt_turn(thread_id, turn_id)
        .await
        .map_err(to_command_error)
}

#[tauri::command]
async fn stop_codex(state: State<'_, AppState>) -> CommandResult<()> {
    state.chat.stop().await.map_err(to_command_error)
}

fn is_no_rollout_error(error: &anyhow::Error) -> bool {
    error
        .to_string()
        .to_ascii_lowercase()
        .contains("no rollout found")
}

fn is_recoverable_thread_resume_error(error: &anyhow::Error) -> bool {
    let message = error.to_string().to_ascii_lowercase();
    if !message.contains("thread") {
        return false;
    }
    [
        "not found",
        "missing thread",
        "no such thread",
        "unknown thread",
        "does not exist",
        "no rollout found",
    ]
    .iter()
    .any(|snippet| message.contains(snippet))
}

fn is_transient_thread_read_error(error: &anyhow::Error) -> bool {
    let message = error.to_string().to_ascii_lowercase();
    message.contains("no rollout found") || message.contains("not materialized yet")
}

async fn read_thread_with_retry(
    chat: &Arc<ChatService>,
    provider_thread_id: String,
) -> anyhow::Result<(Option<String>, Vec<butter_shared::CodexThreadMessage>)> {
    const MAX_ATTEMPTS: usize = 8;
    const RETRY_DELAY_MS: u64 = 250;

    for attempt in 0..MAX_ATTEMPTS {
        match chat.read_thread(provider_thread_id.clone()).await {
            Ok(result) => return Ok(result),
            Err(error) if is_transient_thread_read_error(&error) && attempt + 1 < MAX_ATTEMPTS => {
                sleep(Duration::from_millis(RETRY_DELAY_MS)).await;
            }
            Err(error) => return Err(error),
        }
    }

    unreachable!("read_thread_with_retry must return within the retry loop")
}

async fn reopen_thread_provider(
    state: &AppState,
    thread: &butter_shared::SavedCodexThread,
    project: &SavedProject,
    sandbox_mode: Option<String>,
) -> anyhow::Result<butter_shared::SavedCodexThread> {
    let (session, thread_name, messages) = state
        .chat
        .start_thread(CodexThreadStart {
            cwd: project.root.clone(),
            model: thread.model.clone(),
            mcp_runtime_url: Some(state.runtime_mcp.url().to_owned()),
            sandbox_mode,
        })
        .await?;
    state
        .runtime_session
        .set_project_root(Some(project.root.clone()));

    state.persistence.rebind_thread_provider(
        &thread.id,
        session
            .provider_thread_id
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("Codex provider thread id is missing"))?,
        session.model.clone().or(thread.model.clone()),
        derive_thread_title(thread_name.as_deref()),
        derive_thread_summary(&messages),
    )
}

fn derive_thread_title(thread_name: Option<&str>) -> Option<String> {
    thread_name
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(ToOwned::to_owned)
}

fn derive_thread_summary(messages: &[butter_shared::CodexThreadMessage]) -> Option<String> {
    messages
        .iter()
        .rev()
        .find(|message| !message.text.trim().is_empty())
        .map(|message| compact_text(&message.text, 180))
        .filter(|summary| !summary.is_empty())
}

fn compact_text(text: &str, max_len: usize) -> String {
    let single_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if single_line.chars().count() <= max_len {
        return single_line;
    }
    let truncated = single_line
        .chars()
        .take(max_len.saturating_sub(1))
        .collect::<String>();
    format!("{truncated}…")
}

fn to_command_error(error: anyhow::Error) -> String {
    error.to_string()
}
