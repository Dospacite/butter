import { Channel, invoke } from "@tauri-apps/api/core";
import type {
  AdbCommandRequest,
  AdbServerStatus,
  AndroidDevice,
  AndroidVirtualDevice,
  ChatContext,
  CodexInputItem,
  CodexModelInfo,
  CodexReasoningEffort,
  CodexSandboxMode,
  CodexEvent,
  CodexThreadState,
  CommandOutput,
  FileEntry,
  FlutterRuntimeStatus,
  GitOverview,
  InspectorWidgetPayload,
  MirrorBounds,
  MirrorEmbedRequest,
  MirrorFrame,
  MirrorNavRequest,
  MirrorScreenshot,
  MirrorScreenshotRequest,
  MirrorSession,
  MirrorStartRequest,
  MirrorSwipeRequest,
  MirrorTapRequest,
  RuntimeLogLine,
  SavedCodexThread,
  SavedProject,
  WorkspaceSnapshot,
} from "./types";

export const api = {
  workspaceSnapshot: () => invoke<WorkspaceSnapshot>("workspace_snapshot"),
  saveProject: (path: string) => invoke<SavedProject>("save_project", { path }),
  pickProjectDirectory: () => invoke<string | null>("pick_project_directory"),
  selectProject: (projectId: string) => invoke<SavedProject>("select_project", { projectId }),
  renameProject: (projectId: string, name: string) =>
    invoke<SavedProject>("rename_project", { projectId, name }),
  deleteProject: (projectId: string) => invoke<void>("delete_project", { projectId }),
  renameThread: (threadId: string, title: string) =>
    invoke<SavedCodexThread>("rename_thread", { threadId, title }),
  deleteThread: (threadId: string) => invoke<void>("delete_thread", { threadId }),
  adbServerStatus: () => invoke<AdbServerStatus>("adb_server_status"),
  ensureAdbServer: () => invoke<AdbServerStatus>("ensure_adb_server"),
  killAdbServer: () => invoke<CommandOutput>("kill_adb_server"),
  runAdbCommand: (request: AdbCommandRequest) => invoke<CommandOutput>("run_adb_command", { request }),
  listVirtualDevices: () => invoke<AndroidVirtualDevice[]>("list_virtual_devices"),
  launchVirtualDevice: (avdName: string) => invoke<CommandOutput>("launch_virtual_device", { avdName }),
  listDevices: () => invoke<AndroidDevice[]>("list_devices"),
  launchScrcpy: (deviceId: string) => invoke<MirrorSession>("launch_scrcpy", { deviceId }),
  stopScrcpy: () => invoke<void>("stop_scrcpy"),
  setActiveDevice: (deviceId?: string | null) => invoke<void>("set_active_device", { deviceId: deviceId ?? null }),
  startMirrorSession: (deviceId: string, bounds?: MirrorBounds | null) =>
    invoke<MirrorSession>("start_mirror_session", {
      request: { deviceId, bounds: bounds ?? null } satisfies MirrorStartRequest,
    }),
  stopMirrorSession: () => invoke<void>("stop_mirror_session"),
  mirrorSessionStatus: () => invoke<MirrorSession | null>("mirror_session_status"),
  mirrorFrame: () => invoke<MirrorFrame>("mirror_frame"),
  subscribeMirrorFrames: (channel: Channel<ArrayBuffer>) =>
    invoke<void>("subscribe_mirror_frames", { channel }),
  syncMirrorEmbed: (bounds: MirrorBounds) =>
    invoke<MirrorSession>("sync_mirror_embed", { request: { bounds } satisfies MirrorEmbedRequest }),
  takeMirrorScreenshot: (request: MirrorScreenshotRequest) =>
    invoke<MirrorScreenshot>("take_mirror_screenshot", { request }),
  sendMirrorTap: (request: MirrorTapRequest) => invoke<void>("send_mirror_tap", { request }),
  sendMirrorSwipe: (request: MirrorSwipeRequest) => invoke<void>("send_mirror_swipe", { request }),
  sendMirrorNav: (request: MirrorNavRequest) => invoke<void>("send_mirror_nav", { request }),
  enableInspectMode: () => invoke<void>("enable_inspect_mode"),
  disableInspectMode: () => invoke<void>("disable_inspect_mode"),
  startFlutterProject: (path: string, deviceId?: string | null) =>
    invoke<FlutterRuntimeStatus>("start_flutter_project", {
      request: { path, deviceId },
    }),
  hotReload: () => invoke<void>("hot_reload"),
  hotRestart: () => invoke<void>("hot_restart"),
  stopApp: () => invoke<void>("stop_app"),
  flutterStatus: () => invoke<FlutterRuntimeStatus>("flutter_status"),
  waitForVmService: (timeoutMs?: number) => invoke<string>("wait_for_vm_service", { timeoutMs }),
  runtimeLogs: () => invoke<RuntimeLogLine[]>("runtime_logs"),
  syncInspectorFromRuntime: () => invoke<string | null>("sync_inspector_from_runtime"),
  setVmServiceUri: (uri: string) => invoke<void>("set_vm_service_uri", { uri }),
  enableFlutterInspector: () => invoke<void>("enable_flutter_inspector"),
  disableFlutterInspector: () => invoke<void>("disable_flutter_inspector"),
  selectedWidget: () => invoke<InspectorWidgetPayload>("selected_widget"),
  inspectTap: (deviceId: string, x: number, y: number) =>
    invoke<InspectorWidgetPayload>("inspect_tap", { deviceId, x, y }),
  listProjectFiles: (root: string) => invoke<FileEntry[]>("list_project_files", { root }),
  readProjectFile: (root: string, path: string) => invoke<string>("read_project_file", { root, path }),
  saveProjectFile: (root: string, path: string, content: string) =>
    invoke<void>("save_project_file", { root, path, content }),
  startDartLsp: (root: string) => invoke<void>("start_dart_lsp", { root }),
  stopDartLsp: () => invoke<void>("stop_dart_lsp"),
  gitOverview: (root: string) => invoke<GitOverview>("git_overview", { root }),
  gitSwitchBranch: (root: string, branch: string) => invoke<CommandOutput>("git_switch_branch", { root, branch }),
  gitInitRepository: (root: string) => invoke<CommandOutput>("git_init_repository", { root }),
  gitCommitRepository: (root: string, message: string) =>
    invoke<CommandOutput>("git_commit_repository", { root, message }),
  gitPushRepository: (root: string) => invoke<CommandOutput>("git_push_repository", { root }),
  githubPublishRepository: (root: string, repoName: string, privateRepo: boolean) =>
    invoke<CommandOutput>("github_publish_repository", { root, repoName, private: privateRepo }),
  startCodexThread: (projectId: string, model?: string | null, sandboxMode?: CodexSandboxMode | null) =>
    invoke<CodexThreadState>("start_codex_thread", { projectId, model, sandboxMode }),
  resumeCodexThread: (threadId: string, sandboxMode?: CodexSandboxMode | null) =>
    invoke<CodexThreadState>("resume_codex_thread", { threadId, sandboxMode }),
  readCodexThread: (threadId: string) => invoke<CodexThreadState>("read_codex_thread", { threadId }),
  listCodexModels: () => invoke<CodexModelInfo[]>("list_codex_models"),
  sendCodexTurn: (
    threadId: string | null,
    prompt: string,
    context: ChatContext | null,
    model?: string | null,
    options?: {
      effort?: CodexReasoningEffort | null;
      planMode?: boolean;
      inputItems?: CodexInputItem[];
      sandboxMode?: CodexSandboxMode | null;
    },
  ) =>
    invoke<CodexThreadState>("send_codex_turn", {
      request: {
        threadId,
        prompt,
        context,
        model,
        effort: options?.effort ?? null,
        planMode: options?.planMode ?? false,
        inputItems: options?.inputItems ?? [],
        sandboxMode: options?.sandboxMode ?? null,
      },
    }),
  codexEvents: () => invoke<CodexEvent[]>("codex_events"),
  resolveCodexRequest: (requestId: string, method: string, accept: boolean) =>
    invoke<void>("resolve_codex_request", { requestId, method, accept }),
  interruptCodexTurn: (threadId: string, turnId: string) =>
    invoke<void>("interrupt_codex_turn", { threadId, turnId }),
  stopCodex: () => invoke<void>("stop_codex"),
};
