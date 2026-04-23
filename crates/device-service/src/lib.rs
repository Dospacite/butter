use std::env;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow};
use base64::Engine as _;
use butter_shared::{
    AdbCommandRequest, AdbServerStatus, AndroidDevice, AndroidDeviceKind, AndroidVirtualDevice,
    CommandOutput, MirrorFrame, MirrorNavRequest, MirrorScreenshot, MirrorScreenshotRequest,
    MirrorSession, MirrorSwipeRequest, MirrorTapRequest,
};
use parking_lot::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::OwnedWriteHalf;
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex as AsyncMutex, broadcast};
use tokio::task::JoinHandle;

pub struct DeviceService {
    scrcpy: Mutex<Option<Child>>,
    mirror_runtime: Mutex<Option<MirrorRuntime>>,
    mirror: Mutex<Option<MirrorSession>>,
    inspect_mode: AtomicBool,
    frame_tx: broadcast::Sender<Arc<[u8]>>,
}

struct MirrorRuntime {
    server: Child,
    video_task: JoinHandle<()>,
    decode_task: JoinHandle<()>,
    control_task: JoinHandle<()>,
    control_writer: Arc<AsyncMutex<OwnedWriteHalf>>,
    latest_frame: Arc<Mutex<Option<CachedMirrorFrame>>>,
    device_id: String,
    forward_port: u16,
    preview_width: u32,
    preview_height: u32,
    session_width: Option<u32>,
    session_height: Option<u32>,
}

#[derive(Clone)]
struct CachedMirrorFrame {
    device_id: String,
    mime_type: &'static str,
    bytes: Arc<[u8]>,
    width: Option<u32>,
    height: Option<u32>,
    rotation: u16,
    captured_at_ms: u128,
}

#[derive(Debug, Clone)]
pub struct MirrorEmbedTarget {
    pub width: u32,
    pub height: u32,
}

impl Default for DeviceService {
    fn default() -> Self {
        let (frame_tx, _) = broadcast::channel(8);
        Self {
            scrcpy: Mutex::new(None),
            mirror_runtime: Mutex::new(None),
            mirror: Mutex::new(None),
            inspect_mode: AtomicBool::new(false),
            frame_tx,
        }
    }
}

impl DeviceService {
    pub fn subscribe_mirror_frames(&self) -> broadcast::Receiver<Arc<[u8]>> {
        self.frame_tx.subscribe()
    }

    pub async fn list_devices(&self) -> Result<Vec<AndroidDevice>> {
        self.devices_from_adb().await
    }

    pub async fn launch_scrcpy(&self, device_id: String) -> Result<MirrorSession> {
        let session = self.start_scrcpy_session(device_id, None).await?;
        *self.mirror.lock() = Some(session.clone());
        Ok(session)
    }

    pub async fn stop_scrcpy(&self) -> Result<()> {
        let child = self.scrcpy.lock().take();
        if let Some(mut child) = child {
            let _ = child.kill().await;
        }
        Ok(())
    }

    async fn start_scrcpy_session(
        &self,
        device_id: String,
        window_title: Option<String>,
    ) -> Result<MirrorSession> {
        self.stop_scrcpy().await?;
        let scrcpy_binary = resolve_scrcpy_path()?;
        let window_title =
            window_title.unwrap_or_else(|| format!("Butter Device Screen - {device_id}"));
        let mut child = Command::new(&scrcpy_binary)
            .arg("--serial")
            .arg(&device_id)
            .arg("--window-title")
            .arg(&window_title)
            .arg("--window-borderless")
            .arg("--stay-awake")
            .arg("--max-size")
            .arg("1280")
            .arg("--bit-rate")
            .arg("8M")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("failed to launch scrcpy for {device_id}"))?;

        tokio::time::sleep(Duration::from_millis(250)).await;
        if let Some(status) = child
            .try_wait()
            .context("failed to inspect scrcpy process status")?
        {
            return Err(anyhow!("scrcpy exited during startup with status {status}"));
        }

        let pid = child.id();
        *self.scrcpy.lock() = Some(child);

        Ok(MirrorSession {
            device_id: device_id.clone(),
            pid,
            window_title,
            embedded: false,
            source: "scrcpy".to_owned(),
            status: "streaming".to_owned(),
            stream_url: Some(format!("scrcpy://{device_id}")),
            width: None,
            height: None,
            rotation: 0,
            title: format!("scrcpy - {device_id}"),
            error: None,
        })
    }

    pub async fn start_mirror_session(
        &self,
        device_id: String,
        embed_target: Option<MirrorEmbedTarget>,
    ) -> Result<MirrorSession> {
        self.stop_mirror_runtime().await?;
        self.stop_scrcpy().await?;
        self.ensure_adb_server().await?;
        let devices = self.devices_from_adb().await?;
        let device = devices
            .iter()
            .find(|entry| entry.id == device_id)
            .ok_or_else(|| anyhow!("device {device_id} is not connected"))?;
        if device.state != "device" {
            return Err(anyhow!("device {device_id} is not ready: {}", device.state));
        }

        let (width, height) = self
            .device_screen_size(&device_id)
            .await
            .unwrap_or((None, None));
        let source = if matches!(device.kind, AndroidDeviceKind::Emulator) {
            "emulator"
        } else {
            "device"
        };
        let title = device
            .model
            .clone()
            .or(device.product.clone())
            .unwrap_or_else(|| device.id.clone());
        let preview_size = fit_preview_size(embed_target, width, height);
        let runtime = self
            .start_embedded_mirror_runtime(
                device_id.clone(),
                preview_size.width,
                preview_size.height,
                width,
                height,
            )
            .await?;
        let session = MirrorSession {
            device_id: device_id.clone(),
            pid: None,
            window_title: format!("Butter Device Screen - {title}"),
            embedded: true,
            source: source.to_owned(),
            status: "streaming".to_owned(),
            stream_url: Some(format!("butter-mirror://{device_id}")),
            width,
            height,
            rotation: 0,
            title,
            error: None,
        };
        *self.mirror_runtime.lock() = Some(runtime);
        *self.mirror.lock() = Some(session.clone());
        Ok(session)
    }

    pub async fn sync_mirror_embed(
        &self,
        embed_target: MirrorEmbedTarget,
    ) -> Result<MirrorSession> {
        let session = self
            .mirror
            .lock()
            .clone()
            .ok_or_else(|| anyhow!("mirror session is not started"))?;
        if !session.embedded {
            return Ok(session);
        }

        let preview_size = fit_preview_size(Some(embed_target), session.width, session.height);
        let current_preview = {
            let runtime = self.mirror_runtime.lock();
            runtime
                .as_ref()
                .map(|runtime| (runtime.preview_width, runtime.preview_height))
        };
        if current_preview == Some((preview_size.width, preview_size.height)) {
            return Ok(session);
        }

        self.stop_mirror_runtime().await?;
        let runtime = self
            .start_embedded_mirror_runtime(
                session.device_id.clone(),
                preview_size.width,
                preview_size.height,
                session.width,
                session.height,
            )
            .await?;
        *self.mirror_runtime.lock() = Some(runtime);
        *self.mirror.lock() = Some(session.clone());
        Ok(session)
    }

    pub async fn stop_mirror_session(&self) -> Result<()> {
        self.stop_mirror_runtime().await?;
        *self.mirror.lock() = None;
        Ok(())
    }

    pub fn mirror_session_status(&self) -> Option<MirrorSession> {
        self.mirror.lock().clone()
    }

    pub async fn mirror_frame(&self) -> Result<MirrorFrame> {
        const STALE_FRAME_FALLBACK_MS: u128 = 400;

        let (latest_frame, device_id, session_width, session_height) = {
            let runtime = self.mirror_runtime.lock();
            let runtime = runtime
                .as_ref()
                .ok_or_else(|| anyhow!("mirror session is not started"))?;
            (
                runtime.latest_frame.clone(),
                runtime.device_id.clone(),
                runtime.session_width,
                runtime.session_height,
            )
        };

        let current_frame = latest_frame.lock().clone();
        if current_frame.as_ref().is_some_and(|frame| {
            now_ms().saturating_sub(frame.captured_at_ms) < STALE_FRAME_FALLBACK_MS
        }) {
            return current_frame
                .map(mirror_frame_response)
                .ok_or_else(|| anyhow!("mirror frame was unexpectedly missing"));
        }

        if let Ok(frame) = capture_screencap_frame(&device_id, session_width, session_height).await
        {
            *latest_frame.lock() = Some(frame.clone());
            return Ok(mirror_frame_response(frame));
        }

        current_frame
            .map(mirror_frame_response)
            .ok_or_else(|| anyhow!("mirror is starting; first frame is not ready yet"))
    }

    async fn stop_mirror_runtime(&self) -> Result<()> {
        let runtime = self.mirror_runtime.lock().take();
        let Some(mut runtime) = runtime else {
            return Ok(());
        };

        runtime.video_task.abort();
        runtime.decode_task.abort();
        runtime.control_task.abort();
        let _ = runtime.server.kill().await;
        let _ = remove_scrcpy_forward(&runtime.device_id, runtime.forward_port).await;
        Ok(())
    }

    async fn start_embedded_mirror_runtime(
        &self,
        device_id: String,
        preview_width: u32,
        preview_height: u32,
        session_width: Option<u32>,
        session_height: Option<u32>,
    ) -> Result<MirrorRuntime> {
        let adb_binary =
            resolve_tool_path("ADB", "platform-tools/adb", "adb", &["platform-tools/adb"])?;
        let ffmpeg_binary = resolve_ffmpeg_path()?;
        let scrcpy_server = resolve_scrcpy_server_path()?;
        let scrcpy_version = resolve_scrcpy_version()?;
        let forward_port = reserve_local_port().await?;
        let latest_frame = Arc::new(Mutex::new(None));
        let max_size = preview_width.max(preview_height).clamp(480, 1600);

        push_scrcpy_server(&adb_binary, &device_id, &scrcpy_server).await?;
        configure_scrcpy_forward(&adb_binary, &device_id, forward_port).await?;

        let mut server = Command::new(&adb_binary)
            .arg("-s")
            .arg(&device_id)
            .arg("shell")
            .arg(format!("CLASSPATH={REMOTE_SCRCPY_SERVER_PATH}"))
            .arg("app_process")
            .arg("/")
            .arg("com.genymobile.scrcpy.Server")
            .arg(&scrcpy_version)
            .arg("tunnel_forward=true")
            .arg("control=true")
            .arg("cleanup=false")
            .arg(format!("max_size={max_size}"))
            .arg("max_fps=60")
            .arg("bit_rate=12000000")
            .arg("raw_video_stream=true")
            .arg("stay_awake=true")
            .arg("power_off_on_close=false")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("failed to launch scrcpy server for {device_id}"))?;

        tokio::time::sleep(Duration::from_millis(120)).await;
        if let Some(status) = server
            .try_wait()
            .context("failed to inspect scrcpy server status")?
        {
            let _ = remove_scrcpy_forward(&device_id, forward_port).await;
            return Err(anyhow!(
                "scrcpy server exited during startup with status {status}"
            ));
        }

        let socket = match connect_scrcpy_forward(forward_port).await {
            Ok(socket) => socket,
            Err(error) => {
                let _ = server.kill().await;
                let _ = remove_scrcpy_forward(&device_id, forward_port).await;
                return Err(error);
            }
        };

        let control_socket = match connect_scrcpy_forward(forward_port).await {
            Ok(socket) => socket,
            Err(error) => {
                let _ = server.kill().await;
                let _ = remove_scrcpy_forward(&device_id, forward_port).await;
                return Err(error);
            }
        };

        let (control_reader, control_writer) = control_socket.into_split();
        let control_writer = Arc::new(AsyncMutex::new(control_writer));
        let control_task = spawn_control_drain(control_reader);
        let (video_task, decode_task) = spawn_video_pipeline(
            socket,
            ffmpeg_binary,
            device_id.clone(),
            session_width,
            session_height,
            latest_frame.clone(),
            self.frame_tx.clone(),
        );

        let ready_at = std::time::Instant::now();
        loop {
            if latest_frame.lock().is_some() {
                break;
            }
            if let Some(status) = server
                .try_wait()
                .context("failed to inspect scrcpy server status")?
            {
                video_task.abort();
                decode_task.abort();
                control_task.abort();
                let _ = remove_scrcpy_forward(&device_id, forward_port).await;
                return Err(anyhow!("scrcpy server exited with status {status}"));
            }
            if ready_at.elapsed() >= Duration::from_secs(6) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }

        if latest_frame.lock().is_none() {
            if let Ok(frame) =
                capture_screencap_frame(&device_id, session_width, session_height).await
            {
                *latest_frame.lock() = Some(frame);
            }
        }

        Ok(MirrorRuntime {
            server,
            video_task,
            decode_task,
            control_task,
            control_writer,
            latest_frame,
            device_id,
            forward_port,
            preview_width,
            preview_height,
            session_width,
            session_height,
        })
    }

    pub async fn mirror_screenshot(
        &self,
        request: MirrorScreenshotRequest,
    ) -> Result<MirrorScreenshot> {
        let bytes = self.capture_screenshot_bytes(&request.device_id).await?;

        let dir = screenshot_dir();
        tokio::fs::create_dir_all(&dir)
            .await
            .with_context(|| format!("failed to create screenshot directory {}", dir.display()))?;
        let captured_at_ms = now_ms();
        let safe_device_id = sanitize_filename(&request.device_id);
        let path = dir.join(format!("butter-{safe_device_id}-{captured_at_ms}.png"));
        tokio::fs::write(&path, bytes)
            .await
            .with_context(|| format!("failed to write screenshot {}", path.display()))?;

        Ok(MirrorScreenshot {
            device_id: request.device_id,
            path: path.to_string_lossy().into_owned(),
            captured_at_ms,
        })
    }

    pub async fn capture_screenshot_bytes(&self, device_id: &str) -> Result<Vec<u8>> {
        let adb_binary =
            resolve_tool_path("ADB", "platform-tools/adb", "adb", &["platform-tools/adb"])?;
        let output = Command::new(&adb_binary)
            .arg("-s")
            .arg(device_id)
            .arg("exec-out")
            .arg("screencap")
            .arg("-p")
            .output()
            .await
            .with_context(|| format!("failed to capture screenshot for {device_id}"))?;

        if !output.status.success() {
            return Err(anyhow!(compact_output(
                "",
                &String::from_utf8_lossy(&output.stderr),
                "adb exec-out screencap failed"
            )));
        }

        Ok(output.stdout)
    }

    pub async fn mirror_tap(&self, request: MirrorTapRequest) -> Result<()> {
        if self
            .send_touch_sequence(
                &request.device_id,
                &[
                    TouchEvent::down(request.x, request.y),
                    TouchEvent::up(request.x, request.y),
                ],
            )
            .await
            .is_ok()
        {
            return Ok(());
        }

        self.tap(request.device_id, request.x, request.y).await
    }

    pub async fn mirror_swipe(&self, request: MirrorSwipeRequest) -> Result<()> {
        if self
            .send_touch_swipe(
                &request.device_id,
                request.from_x,
                request.from_y,
                request.to_x,
                request.to_y,
                request.duration_ms,
            )
            .await
            .is_ok()
        {
            return Ok(());
        }

        let result = self
            .run_adb_command(AdbCommandRequest {
                command: "shell".to_owned(),
                args: vec![
                    "input".to_owned(),
                    "swipe".to_owned(),
                    request.from_x.to_string(),
                    request.from_y.to_string(),
                    request.to_x.to_string(),
                    request.to_y.to_string(),
                    request.duration_ms.to_string(),
                ],
                device_id: Some(request.device_id),
            })
            .await?;
        if result.success {
            Ok(())
        } else {
            Err(anyhow!(compact_output(
                &result.stdout,
                &result.stderr,
                "adb input swipe failed"
            )))
        }
    }

    pub async fn mirror_nav(&self, request: MirrorNavRequest) -> Result<()> {
        let key_code = match request.action.as_str() {
            "back" => 4,
            "home" => 3,
            "recent" => 187,
            action => return Err(anyhow!("unsupported mirror nav action: {action}")),
        };
        if self
            .send_keycode(&request.device_id, key_code)
            .await
            .is_ok()
        {
            return Ok(());
        }

        let key_name = match request.action.as_str() {
            "back" => "KEYCODE_BACK",
            "home" => "KEYCODE_HOME",
            "recent" => "KEYCODE_APP_SWITCH",
            _ => unreachable!(),
        };
        let result = self
            .run_adb_command(AdbCommandRequest {
                command: "shell".to_owned(),
                args: vec![
                    "input".to_owned(),
                    "keyevent".to_owned(),
                    key_name.to_owned(),
                ],
                device_id: Some(request.device_id),
            })
            .await?;
        if result.success {
            Ok(())
        } else {
            Err(anyhow!(compact_output(
                &result.stdout,
                &result.stderr,
                "adb input keyevent failed"
            )))
        }
    }

    pub fn enable_inspect_mode(&self) {
        self.inspect_mode.store(true, Ordering::SeqCst);
    }

    pub fn disable_inspect_mode(&self) {
        self.inspect_mode.store(false, Ordering::SeqCst);
    }

    pub fn inspect_mode(&self) -> bool {
        self.inspect_mode.load(Ordering::SeqCst)
    }

    pub async fn adb_server_status(&self) -> AdbServerStatus {
        let adb_binary =
            match resolve_tool_path("ADB", "platform-tools/adb", "adb", &["platform-tools/adb"]) {
                Ok(path) => path,
                Err(error) => {
                    return AdbServerStatus {
                        installed: false,
                        running: false,
                        version: None,
                        binary_path: None,
                        emulator_path: resolve_tool_path(
                            "EMULATOR",
                            "emulator/emulator",
                            "emulator",
                            &["emulator/emulator"],
                        )
                        .ok()
                        .map(|path| path.to_string_lossy().into_owned()),
                        error: Some(error.to_string()),
                    };
                }
            };

        let version_output = Command::new(&adb_binary).arg("version").output().await;
        let running = TcpStream::connect("127.0.0.1:5037").await.is_ok();

        match version_output {
            Ok(output) => {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let stderr = String::from_utf8_lossy(&output.stderr);
                let version = parse_adb_version(&stdout).or_else(|| parse_adb_version(&stderr));
                let error = if output.status.success() {
                    None
                } else {
                    Some(compact_output(&stdout, &stderr, "adb version failed"))
                };

                AdbServerStatus {
                    installed: output.status.success(),
                    running,
                    version,
                    binary_path: Some(adb_binary.to_string_lossy().into_owned()),
                    emulator_path: resolve_tool_path(
                        "EMULATOR",
                        "emulator/emulator",
                        "emulator",
                        &["emulator/emulator"],
                    )
                    .ok()
                    .map(|path| path.to_string_lossy().into_owned()),
                    error,
                }
            }
            Err(error) => AdbServerStatus {
                installed: false,
                running,
                version: None,
                binary_path: Some(adb_binary.to_string_lossy().into_owned()),
                emulator_path: resolve_tool_path(
                    "EMULATOR",
                    "emulator/emulator",
                    "emulator",
                    &["emulator/emulator"],
                )
                .ok()
                .map(|path| path.to_string_lossy().into_owned()),
                error: Some(error.to_string()),
            },
        }
    }

    pub async fn ensure_adb_server(&self) -> Result<AdbServerStatus> {
        let status = self.adb_server_status().await;
        if status.running {
            return Ok(status);
        }

        let result = self
            .run_adb_command(AdbCommandRequest {
                command: "start-server".to_owned(),
                args: Vec::new(),
                device_id: None,
            })
            .await?;
        if !result.success {
            return Err(anyhow!(compact_output(
                &result.stdout,
                &result.stderr,
                "adb start-server failed"
            )));
        }

        Ok(self.adb_server_status().await)
    }

    pub async fn kill_adb_server(&self) -> Result<CommandOutput> {
        self.run_adb_command(AdbCommandRequest {
            command: "kill-server".to_owned(),
            args: Vec::new(),
            device_id: None,
        })
        .await
    }

    pub async fn run_adb_command(&self, request: AdbCommandRequest) -> Result<CommandOutput> {
        let adb_binary =
            resolve_tool_path("ADB", "platform-tools/adb", "adb", &["platform-tools/adb"])?;
        let mut command = Command::new(&adb_binary);
        if let Some(device_id) = request
            .device_id
            .as_deref()
            .filter(|device_id| !device_id.is_empty())
        {
            command.arg("-s").arg(device_id);
        }
        command.arg(&request.command);
        for arg in &request.args {
            command.arg(arg);
        }
        let output = command
            .output()
            .await
            .with_context(|| format!("failed to run {}", display_command(&adb_binary, &request)))?;

        Ok(CommandOutput {
            success: output.status.success(),
            command_line: display_command(&adb_binary, &request),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            exit_code: output.status.code(),
        })
    }

    pub async fn list_virtual_devices(&self) -> Result<Vec<AndroidVirtualDevice>> {
        let emulator_binary = resolve_tool_path(
            "EMULATOR",
            "emulator/emulator",
            "emulator",
            &["emulator/emulator"],
        )?;
        let output = Command::new(&emulator_binary)
            .arg("-list-avds")
            .output()
            .await
            .context("failed to run emulator -list-avds")?;

        if !output.status.success() {
            return Err(anyhow!(compact_output(
                &String::from_utf8_lossy(&output.stdout),
                &String::from_utf8_lossy(&output.stderr),
                "emulator -list-avds failed"
            )));
        }

        let devices = self.devices_from_adb().await.unwrap_or_default();
        let running = self.running_avd_names(&devices).await;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut avds = stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(|name| AndroidVirtualDevice {
                name: name.to_owned(),
                device_id: running.get(name).cloned(),
                running: running.contains_key(name),
            })
            .collect::<Vec<_>>();
        avds.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(avds)
    }

    pub async fn launch_virtual_device(&self, avd_name: String) -> Result<CommandOutput> {
        let emulator_binary = resolve_tool_path(
            "EMULATOR",
            "emulator/emulator",
            "emulator",
            &["emulator/emulator"],
        )?;
        let command_line = format!("{} @{}", emulator_binary.display(), avd_name);
        let child = Command::new(&emulator_binary)
            .arg(format!("@{avd_name}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("failed to launch Android emulator {avd_name}"))?;

        Ok(CommandOutput {
            success: true,
            command_line,
            stdout: format!("Launched Android emulator {avd_name}"),
            stderr: String::new(),
            exit_code: child.id().and_then(|pid| i32::try_from(pid).ok()),
        })
    }

    pub async fn tap(&self, device_id: String, x: u32, y: u32) -> Result<()> {
        if self
            .send_touch_sequence(&device_id, &[TouchEvent::down(x, y), TouchEvent::up(x, y)])
            .await
            .is_ok()
        {
            return Ok(());
        }

        let result = self
            .run_adb_command(AdbCommandRequest {
                command: "shell".to_owned(),
                args: vec![
                    "input".to_owned(),
                    "tap".to_owned(),
                    x.to_string(),
                    y.to_string(),
                ],
                device_id: Some(device_id),
            })
            .await?;
        if result.success {
            Ok(())
        } else {
            Err(anyhow!(compact_output(
                &result.stdout,
                &result.stderr,
                "adb input tap failed"
            )))
        }
    }

    pub async fn scroll_vertical(
        &self,
        device_id: String,
        direction: &str,
        distance_ratio: f32,
        duration_ms: u32,
    ) -> Result<()> {
        let (width, height) = self.device_dimensions(&device_id).await?;
        let (from_x, from_y, to_x, to_y) =
            vertical_scroll_coordinates(width, height, direction, distance_ratio)?;
        self.mirror_swipe(MirrorSwipeRequest {
            device_id,
            from_x,
            from_y,
            to_x,
            to_y,
            duration_ms,
        })
        .await
    }

    pub async fn type_text(&self, device_id: String, text: String) -> Result<()> {
        let segments = split_text_for_injection(&text);
        for step in segments {
            match step {
                TextInjectionStep::Text(segment) => {
                    if segment.is_empty() {
                        continue;
                    }
                    if self.send_text(&device_id, &segment).await.is_ok() {
                        continue;
                    }
                    self.adb_input_text(&device_id, &segment).await?;
                }
                TextInjectionStep::Enter => {
                    self.send_or_adb_keycode(&device_id, 66, "KEYCODE_ENTER")
                        .await?;
                }
            }
        }
        Ok(())
    }

    async fn send_touch_sequence(&self, device_id: &str, events: &[TouchEvent]) -> Result<()> {
        let (screen_width, screen_height, control_writer) = {
            let runtime = self.mirror_runtime.lock();
            let runtime = runtime
                .as_ref()
                .filter(|runtime| runtime.device_id == device_id)
                .ok_or_else(|| anyhow!("mirror control channel is not available"))?;
            let width = runtime
                .session_width
                .ok_or_else(|| anyhow!("device width is unknown"))?;
            let height = runtime
                .session_height
                .ok_or_else(|| anyhow!("device height is unknown"))?;
            (width, height, runtime.control_writer.clone())
        };

        let mut writer = control_writer.lock().await;
        for event in events {
            writer
                .write_all(&serialize_touch_event(*event, screen_width, screen_height))
                .await
                .context("failed to write touch event to scrcpy control socket")?;
        }
        writer
            .flush()
            .await
            .context("failed to flush scrcpy touch events")?;
        Ok(())
    }

    async fn send_touch_swipe(
        &self,
        device_id: &str,
        from_x: u32,
        from_y: u32,
        to_x: u32,
        to_y: u32,
        duration_ms: u32,
    ) -> Result<()> {
        let steps = (duration_ms / 16).clamp(4, 24);
        let mut events = Vec::with_capacity(steps as usize + 2);
        events.push(TouchEvent::down(from_x, from_y));
        for step in 1..steps {
            let progress = step as f32 / steps as f32;
            let x = interpolate_u32(from_x, to_x, progress);
            let y = interpolate_u32(from_y, to_y, progress);
            events.push(TouchEvent::move_to(x, y));
        }
        events.push(TouchEvent::up(to_x, to_y));
        self.send_touch_sequence(device_id, &events).await
    }

    async fn send_text(&self, device_id: &str, text: &str) -> Result<()> {
        let control_writer = {
            let runtime = self.mirror_runtime.lock();
            runtime
                .as_ref()
                .filter(|runtime| runtime.device_id == device_id)
                .map(|runtime| runtime.control_writer.clone())
                .ok_or_else(|| anyhow!("mirror control channel is not available"))?
        };

        let payload = serialize_text_event(text);
        let mut writer = control_writer.lock().await;
        writer
            .write_all(&payload)
            .await
            .context("failed to write text event to scrcpy control socket")?;
        writer
            .flush()
            .await
            .context("failed to flush scrcpy text event")?;
        Ok(())
    }

    async fn send_keycode(&self, device_id: &str, keycode: u32) -> Result<()> {
        let control_writer = {
            let runtime = self.mirror_runtime.lock();
            runtime
                .as_ref()
                .filter(|runtime| runtime.device_id == device_id)
                .map(|runtime| runtime.control_writer.clone())
                .ok_or_else(|| anyhow!("mirror control channel is not available"))?
        };

        let mut writer = control_writer.lock().await;
        writer
            .write_all(&serialize_keycode_event(KEY_ACTION_DOWN, keycode))
            .await
            .context("failed to write key down event to scrcpy control socket")?;
        writer
            .write_all(&serialize_keycode_event(KEY_ACTION_UP, keycode))
            .await
            .context("failed to write key up event to scrcpy control socket")?;
        writer
            .flush()
            .await
            .context("failed to flush scrcpy key events")?;
        Ok(())
    }

    async fn send_or_adb_keycode(
        &self,
        device_id: &str,
        keycode: u32,
        key_name: &str,
    ) -> Result<()> {
        if self.send_keycode(device_id, keycode).await.is_ok() {
            return Ok(());
        }

        let result = self
            .run_adb_command(AdbCommandRequest {
                command: "shell".to_owned(),
                args: vec![
                    "input".to_owned(),
                    "keyevent".to_owned(),
                    key_name.to_owned(),
                ],
                device_id: Some(device_id.to_owned()),
            })
            .await?;
        if result.success {
            Ok(())
        } else {
            Err(anyhow!(compact_output(
                &result.stdout,
                &result.stderr,
                "adb input keyevent failed"
            )))
        }
    }

    async fn adb_input_text(&self, device_id: &str, text: &str) -> Result<()> {
        let escaped = escape_adb_input_text(text);
        if escaped.is_empty() {
            return Ok(());
        }
        let result = self
            .run_adb_command(AdbCommandRequest {
                command: "shell".to_owned(),
                args: vec!["input".to_owned(), "text".to_owned(), escaped],
                device_id: Some(device_id.to_owned()),
            })
            .await?;
        if result.success {
            Ok(())
        } else {
            Err(anyhow!(compact_output(
                &result.stdout,
                &result.stderr,
                "adb input text failed"
            )))
        }
    }

    pub async fn device_dimensions(&self, device_id: &str) -> Result<(u32, u32)> {
        let (width, height) = self.device_screen_size(device_id).await?;
        match (width, height) {
            (Some(width), Some(height)) if width > 0 && height > 0 => Ok((width, height)),
            _ => Err(anyhow!("device {device_id} did not report a screen size")),
        }
    }

    async fn device_screen_size(&self, device_id: &str) -> Result<(Option<u32>, Option<u32>)> {
        let result = self
            .run_adb_command(AdbCommandRequest {
                command: "shell".to_owned(),
                args: vec!["wm".to_owned(), "size".to_owned()],
                device_id: Some(device_id.to_owned()),
            })
            .await?;
        if !result.success {
            return Err(anyhow!(compact_output(
                &result.stdout,
                &result.stderr,
                "adb shell wm size failed"
            )));
        }
        Ok(parse_screen_size(&result.stdout).unwrap_or((None, None)))
    }

    async fn devices_from_adb(&self) -> Result<Vec<AndroidDevice>> {
        let result = self
            .run_adb_command(AdbCommandRequest {
                command: "devices".to_owned(),
                args: vec!["-l".to_owned()],
                device_id: None,
            })
            .await?;

        if !result.success {
            return Err(anyhow!(compact_output(
                &result.stdout,
                &result.stderr,
                "adb devices failed"
            )));
        }

        Ok(result
            .stdout
            .lines()
            .skip(1)
            .filter_map(parse_adb_device_line)
            .collect())
    }

    async fn running_avd_names(
        &self,
        devices: &[AndroidDevice],
    ) -> std::collections::HashMap<String, String> {
        let mut running = std::collections::HashMap::new();
        for device in devices
            .iter()
            .filter(|device| matches!(device.kind, AndroidDeviceKind::Emulator))
        {
            let result = self
                .run_adb_command(AdbCommandRequest {
                    command: "emu".to_owned(),
                    args: vec!["avd".to_owned(), "name".to_owned()],
                    device_id: Some(device.id.clone()),
                })
                .await;
            if let Ok(result) = result {
                if result.success {
                    let name = result.stdout.trim();
                    if !name.is_empty() {
                        running.insert(name.to_owned(), device.id.clone());
                    }
                }
            }
        }
        running
    }
}

fn resolve_tool_path(
    explicit_env: &str,
    sdk_relative_path: &str,
    binary_name: &str,
    extra_relative_paths: &[&str],
) -> Result<PathBuf> {
    if let Some(path) = env::var_os(explicit_env)
        .map(PathBuf::from)
        .filter(|path| path.exists())
    {
        return Ok(path);
    }

    for root_env in ["ANDROID_SDK_ROOT", "ANDROID_HOME"] {
        if let Some(root) = env::var_os(root_env).map(PathBuf::from) {
            let candidate = root.join(sdk_relative_path);
            if candidate.exists() {
                return Ok(candidate);
            }
            for relative in extra_relative_paths {
                let nested = root.join(relative);
                if nested.exists() {
                    return Ok(nested);
                }
            }
        }
    }

    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        let sdk_root = home.join("Android").join("Sdk");
        let candidate = sdk_root.join(sdk_relative_path);
        if candidate.exists() {
            return Ok(candidate);
        }
        for relative in extra_relative_paths {
            let nested = sdk_root.join(relative);
            if nested.exists() {
                return Ok(nested);
            }
        }
    }

    if let Some(path) = find_in_path(binary_name) {
        return Ok(path);
    }

    Err(anyhow!(
        "{binary_name} was not found. Install Android platform-tools / emulator tools or configure ANDROID_SDK_ROOT."
    ))
}

fn resolve_scrcpy_path() -> Result<PathBuf> {
    for env_name in ["SCRCPY", "SCRCPY_PATH"] {
        if let Some(path) = env::var_os(env_name)
            .map(PathBuf::from)
            .filter(|path| path.exists())
        {
            return Ok(path);
        }
    }

    if let Some(path) = find_in_path("scrcpy") {
        return Ok(path);
    }

    Err(anyhow!(
        "scrcpy was not found. Install scrcpy or set SCRCPY_PATH to the scrcpy binary."
    ))
}

const REMOTE_SCRCPY_SERVER_PATH: &str = "/data/local/tmp/butter-scrcpy-server.jar";

fn resolve_scrcpy_server_path() -> Result<PathBuf> {
    for env_name in ["SCRCPY_SERVER", "SCRCPY_SERVER_PATH"] {
        if let Some(path) = env::var_os(env_name)
            .map(PathBuf::from)
            .filter(|path| path.exists())
        {
            return Ok(path);
        }
    }

    let packaged = PathBuf::from("/usr/share/scrcpy/scrcpy-server");
    if packaged.exists() {
        return Ok(packaged);
    }

    Err(anyhow!(
        "scrcpy-server was not found. Install the scrcpy-server package or set SCRCPY_SERVER_PATH."
    ))
}

fn resolve_scrcpy_version() -> Result<String> {
    let scrcpy = resolve_scrcpy_path()?;
    let output = std::process::Command::new(scrcpy)
        .arg("--version")
        .output()
        .context("failed to read scrcpy version")?;
    if !output.status.success() {
        return Err(anyhow!(compact_output(
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
            "scrcpy --version failed"
        )));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .find_map(|line| line.strip_prefix("scrcpy ").map(str::trim))
        .map(|line| {
            line.split_whitespace()
                .next()
                .unwrap_or_default()
                .to_owned()
        })
        .filter(|line| !line.is_empty())
        .ok_or_else(|| anyhow!("unable to parse scrcpy version"))
}

fn resolve_ffmpeg_path() -> Result<PathBuf> {
    if let Some(path) = find_in_path("ffmpeg") {
        return Ok(path);
    }

    Err(anyhow!(
        "ffmpeg was not found. Install ffmpeg to decode the embedded scrcpy stream."
    ))
}

fn screenshot_dir() -> PathBuf {
    env::var_os("XDG_PICTURES_DIR")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join("Pictures")))
        .unwrap_or_else(|| env::temp_dir())
        .join("Butter")
}

fn fit_preview_size(
    target: Option<MirrorEmbedTarget>,
    content_width: Option<u32>,
    content_height: Option<u32>,
) -> MirrorEmbedTarget {
    let fallback = MirrorEmbedTarget {
        width: 960,
        height: 1600,
    };
    let Some(target) = target else {
        return fallback;
    };
    let (Some(content_width), Some(content_height)) = (content_width, content_height) else {
        return target;
    };
    if content_width == 0 || content_height == 0 || target.width == 0 || target.height == 0 {
        return target;
    }

    let width_scale = target.width as f64 / content_width as f64;
    let height_scale = target.height as f64 / content_height as f64;
    let scale = width_scale.min(height_scale);
    if !scale.is_finite() || scale <= 0.0 {
        return target;
    }

    MirrorEmbedTarget {
        width: ((content_width as f64 * scale).round() as u32).clamp(1, target.width),
        height: ((content_height as f64 * scale).round() as u32).clamp(1, target.height),
    }
}

fn sanitize_filename(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '-'
            }
        })
        .collect()
}

async fn reserve_local_port() -> Result<u16> {
    let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
        .await
        .context("failed to reserve a local TCP port for scrcpy")?;
    Ok(listener.local_addr()?.port())
}

async fn push_scrcpy_server(adb_binary: &Path, device_id: &str, local_path: &Path) -> Result<()> {
    let output = Command::new(adb_binary)
        .arg("-s")
        .arg(device_id)
        .arg("push")
        .arg(local_path)
        .arg(REMOTE_SCRCPY_SERVER_PATH)
        .output()
        .await
        .with_context(|| format!("failed to push scrcpy server to {device_id}"))?;
    if !output.status.success() {
        return Err(anyhow!(compact_output(
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
            "adb push scrcpy-server failed"
        )));
    }
    Ok(())
}

async fn configure_scrcpy_forward(adb_binary: &Path, device_id: &str, port: u16) -> Result<()> {
    let output = Command::new(adb_binary)
        .arg("-s")
        .arg(device_id)
        .arg("forward")
        .arg(format!("tcp:{port}"))
        .arg("localabstract:scrcpy")
        .output()
        .await
        .with_context(|| format!("failed to forward scrcpy socket for {device_id}"))?;
    if !output.status.success() {
        return Err(anyhow!(compact_output(
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
            "adb forward failed"
        )));
    }
    Ok(())
}

async fn remove_scrcpy_forward(device_id: &str, port: u16) -> Result<()> {
    let adb_binary =
        resolve_tool_path("ADB", "platform-tools/adb", "adb", &["platform-tools/adb"])?;
    let output = Command::new(&adb_binary)
        .arg("-s")
        .arg(device_id)
        .arg("forward")
        .arg("--remove")
        .arg(format!("tcp:{port}"))
        .output()
        .await
        .with_context(|| format!("failed to remove scrcpy forward for {device_id}"))?;
    if !output.status.success() {
        return Err(anyhow!(compact_output(
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
            "adb forward --remove failed"
        )));
    }
    Ok(())
}

async fn connect_scrcpy_forward(port: u16) -> Result<TcpStream> {
    let started_at = std::time::Instant::now();
    loop {
        match TcpStream::connect(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)).await {
            Ok(stream) => return Ok(stream),
            Err(error) => {
                if started_at.elapsed() >= Duration::from_secs(5) {
                    return Err(anyhow!(
                        "failed to connect to the forwarded scrcpy socket on port {port}: {error}"
                    ));
                }
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
        }
    }
}

fn spawn_video_pipeline(
    video_socket: TcpStream,
    ffmpeg_binary: PathBuf,
    device_id: String,
    session_width: Option<u32>,
    session_height: Option<u32>,
    latest_frame: Arc<Mutex<Option<CachedMirrorFrame>>>,
    frame_tx: broadcast::Sender<Arc<[u8]>>,
) -> (JoinHandle<()>, JoinHandle<()>) {
    let mut ffmpeg = match Command::new(&ffmpeg_binary)
        .arg("-loglevel")
        .arg("error")
        .arg("-fflags")
        .arg("nobuffer")
        .arg("-flags")
        .arg("low_delay")
        .arg("-analyzeduration")
        .arg("0")
        .arg("-probesize")
        .arg("32")
        .arg("-f")
        .arg("h264")
        .arg("-i")
        .arg("pipe:0")
        .arg("-fflags")
        .arg("nobuffer")
        .arg("-fps_mode")
        .arg("passthrough")
        .arg("-f")
        .arg("image2pipe")
        .arg("-vcodec")
        .arg("mjpeg")
        .arg("-q:v")
        .arg("5")
        .arg("pipe:1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => {
            let failed_task = tokio::spawn(async {});
            return (failed_task, tokio::spawn(async {}));
        }
    };

    let mut ffmpeg_stdin = match ffmpeg.stdin.take() {
        Some(stdin) => stdin,
        None => {
            let failed_task = tokio::spawn(async {});
            return (failed_task, tokio::spawn(async {}));
        }
    };
    let mut ffmpeg_stdout = match ffmpeg.stdout.take() {
        Some(stdout) => stdout,
        None => {
            let failed_task = tokio::spawn(async {});
            return (failed_task, tokio::spawn(async {}));
        }
    };

    let video_task = tokio::spawn(async move {
        let mut socket = video_socket;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let bytes_read = match socket.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(bytes_read) => bytes_read,
            };
            if ffmpeg_stdin.write_all(&buffer[..bytes_read]).await.is_err() {
                break;
            }
        }
        let _ = ffmpeg_stdin.shutdown().await;
    });

    let decode_task = tokio::spawn(async move {
        let mut jpeg_buffer = Vec::new();
        let mut read_buffer = vec![0; 64 * 1024];
        loop {
            let bytes_read = match ffmpeg_stdout.read(&mut read_buffer).await {
                Ok(0) | Err(_) => break,
                Ok(bytes_read) => bytes_read,
            };
            jpeg_buffer.extend_from_slice(&read_buffer[..bytes_read]);
            while let Some(frame_bytes) = take_jpeg_frame(&mut jpeg_buffer) {
                let captured_at_ms = now_ms();
                let (width, height) =
                    parse_jpeg_dimensions(&frame_bytes).unwrap_or((session_width, session_height));
                let shared_bytes: Arc<[u8]> = Arc::from(frame_bytes);
                *latest_frame.lock() = Some(CachedMirrorFrame {
                    device_id: device_id.clone(),
                    mime_type: "image/jpeg",
                    bytes: shared_bytes.clone(),
                    width,
                    height,
                    rotation: 0,
                    captured_at_ms,
                });
                let _ = frame_tx.send(shared_bytes);
            }
        }
    });

    (video_task, decode_task)
}

fn spawn_control_drain(mut control_reader: tokio::net::tcp::OwnedReadHalf) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut buffer = [0u8; 1024];
        loop {
            match control_reader.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    })
}

fn take_jpeg_frame(buffer: &mut Vec<u8>) -> Option<Vec<u8>> {
    let start = find_marker(buffer, &[0xFF, 0xD8])?;
    if start > 0 {
        buffer.drain(0..start);
    }
    let end = find_marker(&buffer[2..], &[0xFF, 0xD9])?;
    let frame_len = end + 4;
    Some(buffer.drain(0..frame_len).collect())
}

fn find_marker(haystack: &[u8], marker: &[u8; 2]) -> Option<usize> {
    haystack.windows(2).position(|window| window == marker)
}

fn parse_jpeg_dimensions(bytes: &[u8]) -> Option<(Option<u32>, Option<u32>)> {
    if bytes.len() < 4 || bytes[0..2] != [0xFF, 0xD8] {
        return None;
    }
    let mut cursor = 2;
    while cursor + 9 < bytes.len() {
        if bytes[cursor] != 0xFF {
            cursor += 1;
            continue;
        }
        let marker = bytes[cursor + 1];
        cursor += 2;
        if matches!(marker, 0xD8 | 0xD9) {
            continue;
        }
        if cursor + 2 > bytes.len() {
            return None;
        }
        let segment_len = u16::from_be_bytes([bytes[cursor], bytes[cursor + 1]]) as usize;
        if segment_len < 2 || cursor + segment_len > bytes.len() {
            return None;
        }
        if matches!(
            marker,
            0xC0 | 0xC1
                | 0xC2
                | 0xC3
                | 0xC5
                | 0xC6
                | 0xC7
                | 0xC9
                | 0xCA
                | 0xCB
                | 0xCD
                | 0xCE
                | 0xCF
        ) {
            if cursor + 7 >= bytes.len() {
                return None;
            }
            let height = u16::from_be_bytes([bytes[cursor + 3], bytes[cursor + 4]]) as u32;
            let width = u16::from_be_bytes([bytes[cursor + 5], bytes[cursor + 6]]) as u32;
            return Some((Some(width), Some(height)));
        }
        cursor += segment_len;
    }
    None
}

async fn capture_screencap_frame(
    device_id: &str,
    session_width: Option<u32>,
    session_height: Option<u32>,
) -> Result<CachedMirrorFrame> {
    let adb_binary =
        resolve_tool_path("ADB", "platform-tools/adb", "adb", &["platform-tools/adb"])?;
    let output = Command::new(&adb_binary)
        .arg("-s")
        .arg(device_id)
        .arg("exec-out")
        .arg("screencap")
        .arg("-p")
        .output()
        .await
        .with_context(|| format!("failed to capture initial mirror frame for {device_id}"))?;
    if !output.status.success() {
        return Err(anyhow!(compact_output(
            "",
            &String::from_utf8_lossy(&output.stderr),
            "adb exec-out screencap failed"
        )));
    }
    Ok(CachedMirrorFrame {
        device_id: device_id.to_owned(),
        mime_type: "image/png",
        bytes: Arc::from(output.stdout),
        width: session_width,
        height: session_height,
        rotation: 0,
        captured_at_ms: now_ms(),
    })
}

fn mirror_frame_response(frame: CachedMirrorFrame) -> MirrorFrame {
    MirrorFrame {
        device_id: frame.device_id,
        data_url: format!(
            "data:{};base64,{}",
            frame.mime_type,
            base64::engine::general_purpose::STANDARD.encode(frame.bytes.as_ref())
        ),
        width: frame.width,
        height: frame.height,
        rotation: frame.rotation,
        captured_at_ms: frame.captured_at_ms,
    }
}

const CONTROL_MSG_TYPE_INJECT_KEYCODE: u8 = 0;
const CONTROL_MSG_TYPE_INJECT_TEXT: u8 = 1;
const CONTROL_MSG_TYPE_INJECT_TOUCH_EVENT: u8 = 2;
const KEY_ACTION_DOWN: u8 = 0;
const KEY_ACTION_UP: u8 = 1;
const TOUCH_ACTION_DOWN: u8 = 0;
const TOUCH_ACTION_UP: u8 = 1;
const TOUCH_ACTION_MOVE: u8 = 2;
const PRIMARY_POINTER_ID: u64 = 1;
const PRIMARY_BUTTON: u32 = 1;
const MAX_PRESSURE: u16 = u16::MAX;

#[derive(Clone, Copy)]
struct TouchEvent {
    action: u8,
    x: u32,
    y: u32,
    pressure: u16,
    action_button: u32,
    buttons: u32,
}

impl TouchEvent {
    fn down(x: u32, y: u32) -> Self {
        Self {
            action: TOUCH_ACTION_DOWN,
            x,
            y,
            pressure: MAX_PRESSURE,
            action_button: PRIMARY_BUTTON,
            buttons: PRIMARY_BUTTON,
        }
    }

    fn move_to(x: u32, y: u32) -> Self {
        Self {
            action: TOUCH_ACTION_MOVE,
            x,
            y,
            pressure: MAX_PRESSURE,
            action_button: 0,
            buttons: PRIMARY_BUTTON,
        }
    }

    fn up(x: u32, y: u32) -> Self {
        Self {
            action: TOUCH_ACTION_UP,
            x,
            y,
            pressure: 0,
            action_button: PRIMARY_BUTTON,
            buttons: 0,
        }
    }
}

fn serialize_keycode_event(action: u8, keycode: u32) -> [u8; 14] {
    let mut bytes = [0u8; 14];
    bytes[0] = CONTROL_MSG_TYPE_INJECT_KEYCODE;
    bytes[1] = action;
    bytes[2..6].copy_from_slice(&keycode.to_be_bytes());
    bytes[6..10].copy_from_slice(&0u32.to_be_bytes());
    bytes[10..14].copy_from_slice(&0u32.to_be_bytes());
    bytes
}

fn serialize_text_event(text: &str) -> Vec<u8> {
    let text_bytes = text.as_bytes();
    let mut bytes = Vec::with_capacity(1 + 4 + text_bytes.len());
    bytes.push(CONTROL_MSG_TYPE_INJECT_TEXT);
    bytes.extend_from_slice(&(text_bytes.len() as u32).to_be_bytes());
    bytes.extend_from_slice(text_bytes);
    bytes
}

fn serialize_touch_event(event: TouchEvent, screen_width: u32, screen_height: u32) -> [u8; 32] {
    let mut bytes = [0u8; 32];
    bytes[0] = CONTROL_MSG_TYPE_INJECT_TOUCH_EVENT;
    bytes[1] = event.action;
    bytes[2..10].copy_from_slice(&PRIMARY_POINTER_ID.to_be_bytes());
    bytes[10..14].copy_from_slice(&event.x.to_be_bytes());
    bytes[14..18].copy_from_slice(&event.y.to_be_bytes());
    bytes[18..20].copy_from_slice(&(screen_width as u16).to_be_bytes());
    bytes[20..22].copy_from_slice(&(screen_height as u16).to_be_bytes());
    bytes[22..24].copy_from_slice(&event.pressure.to_be_bytes());
    bytes[24..28].copy_from_slice(&event.action_button.to_be_bytes());
    bytes[28..32].copy_from_slice(&event.buttons.to_be_bytes());
    bytes
}

fn interpolate_u32(from: u32, to: u32, progress: f32) -> u32 {
    (from as f32 + (to as f32 - from as f32) * progress).round() as u32
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default()
}

fn find_in_path(binary_name: &str) -> Option<PathBuf> {
    let paths = env::var_os("PATH")?;
    for entry in env::split_paths(&paths) {
        let candidate = entry.join(binary_name);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

fn display_command(binary: &Path, request: &AdbCommandRequest) -> String {
    let mut parts = vec![binary.display().to_string()];
    if let Some(device_id) = request
        .device_id
        .as_deref()
        .filter(|device_id| !device_id.is_empty())
    {
        parts.push("-s".to_owned());
        parts.push(device_id.to_owned());
    }
    parts.push(request.command.clone());
    parts.extend(request.args.clone());
    parts.join(" ")
}

fn compact_output(stdout: &str, stderr: &str, fallback: &str) -> String {
    let combined = [stderr.trim(), stdout.trim()]
        .into_iter()
        .find(|text| !text.is_empty())
        .unwrap_or(fallback);
    combined.to_owned()
}

fn parse_adb_version(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        line.strip_prefix("Android Debug Bridge version ")
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToOwned::to_owned)
    })
}

fn parse_screen_size(output: &str) -> Option<(Option<u32>, Option<u32>)> {
    for line in output.lines() {
        let Some(size) = line.split(':').nth(1).map(str::trim) else {
            continue;
        };
        let Some((width, height)) = size.split_once('x') else {
            continue;
        };
        let width = width.trim().parse::<u32>().ok()?;
        let height = height.trim().parse::<u32>().ok()?;
        return Some((Some(width), Some(height)));
    }
    None
}

fn vertical_scroll_coordinates(
    width: u32,
    height: u32,
    direction: &str,
    distance_ratio: f32,
) -> Result<(u32, u32, u32, u32)> {
    if width == 0 || height == 0 {
        return Err(anyhow!("device screen size is invalid"));
    }

    let distance_ratio = distance_ratio.clamp(0.1, 0.9);
    let center_x = width / 2;
    let half_distance = ((height as f32 * distance_ratio) / 2.0).round() as u32;
    let center_y = height / 2;
    let top = center_y.saturating_sub(half_distance).max(1);
    let bottom = center_y
        .saturating_add(half_distance)
        .min(height.saturating_sub(1));

    match direction {
        "up" => Ok((center_x, bottom, center_x, top)),
        "down" => Ok((center_x, top, center_x, bottom)),
        other => Err(anyhow!("unsupported scroll direction: {other}")),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TextInjectionStep {
    Text(String),
    Enter,
}

fn split_text_for_injection(text: &str) -> Vec<TextInjectionStep> {
    if text.is_empty() {
        return Vec::new();
    }

    let mut steps = Vec::new();
    for (index, segment) in text.split('\n').enumerate() {
        if !segment.is_empty() {
            steps.push(TextInjectionStep::Text(segment.to_owned()));
        }
        if index + 1 < text.split('\n').count() {
            steps.push(TextInjectionStep::Enter);
        }
    }
    steps
}

fn escape_adb_input_text(text: &str) -> String {
    let mut escaped = String::new();
    for character in text.chars() {
        match character {
            ' ' => escaped.push_str("%s"),
            '"' => escaped.push_str("\\\""),
            '\'' => escaped.push_str("\\'"),
            '\\' => escaped.push_str("\\\\"),
            '&' | '|' | ';' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | '$' | '*' | '?'
            | '!' | '#' => {
                escaped.push('\\');
                escaped.push(character);
            }
            _ => escaped.push(character),
        }
    }
    escaped
}

fn parse_adb_device_line(line: &str) -> Option<AndroidDevice> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }

    let mut parts = line.split_whitespace();
    let id = parts.next()?.to_owned();
    let state = parts.next().unwrap_or("unknown").to_owned();
    let mut model = None;
    let mut product = None;

    for part in parts {
        if let Some(value) = part.strip_prefix("model:") {
            model = Some(value.to_owned());
        } else if let Some(value) = part.strip_prefix("product:") {
            product = Some(value.to_owned());
        }
    }

    let kind =
        if id.starts_with("emulator-") || product.as_deref().is_some_and(|p| p.contains("sdk")) {
            AndroidDeviceKind::Emulator
        } else if state == "device" {
            AndroidDeviceKind::Physical
        } else {
            AndroidDeviceKind::Unknown
        };

    Some(AndroidDevice {
        id,
        state,
        kind,
        model,
        product,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adb_device_line() {
        let parsed = parse_adb_device_line(
            "emulator-5554 device product:sdk_gphone64_x86_64 model:sdk_gphone64_x86_64",
        )
        .expect("line should parse");

        assert_eq!(parsed.id, "emulator-5554");
        assert!(matches!(parsed.kind, AndroidDeviceKind::Emulator));
        assert_eq!(parsed.model.as_deref(), Some("sdk_gphone64_x86_64"));
    }

    #[test]
    fn parses_adb_version_output() {
        let version =
            parse_adb_version("Android Debug Bridge version 1.0.41\nVersion 35.0.2-12147458\n");

        assert_eq!(version.as_deref(), Some("1.0.41"));
    }

    #[test]
    fn parses_screen_size_output() {
        let parsed = parse_screen_size("Physical size: 1080x2400\nOverride size: 720x1600\n");

        assert_eq!(parsed, Some((Some(1080), Some(2400))));
    }

    #[test]
    fn parses_jpeg_dimensions_from_sof0() {
        let jpeg = vec![
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0x01, 0x02, 0x00,
            0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x04, 0x38, 0x07,
            0x80, 0x03, 0x01, 0x11, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9,
        ];

        assert_eq!(parse_jpeg_dimensions(&jpeg), Some((Some(1920), Some(1080))));
    }

    #[test]
    fn computes_vertical_scroll_coordinates() {
        let coords =
            vertical_scroll_coordinates(1080, 2400, "up", 0.6).expect("coords should build");
        assert_eq!(coords, (540, 1920, 540, 480));
    }

    #[test]
    fn escapes_adb_text_input() {
        assert_eq!(escape_adb_input_text("hello world"), "hello%sworld");
        assert_eq!(escape_adb_input_text("quote\"$"), "quote\\\"\\$");
    }

    #[test]
    fn splits_multiline_text_for_injection() {
        assert_eq!(
            split_text_for_injection("hello\nworld"),
            vec![
                TextInjectionStep::Text("hello".to_owned()),
                TextInjectionStep::Enter,
                TextInjectionStep::Text("world".to_owned()),
            ]
        );
    }
}
