export interface AndroidDevice {
  id: string;
  state: string;
  kind: "emulator" | "physical" | "unknown";
  model?: string | null;
  product?: string | null;
}

export interface AndroidVirtualDevice {
  name: string;
  deviceId?: string | null;
  running: boolean;
}

export interface AdbServerStatus {
  installed: boolean;
  running: boolean;
  version?: string | null;
  binaryPath?: string | null;
  emulatorPath?: string | null;
  error?: string | null;
}

export interface AdbCommandRequest {
  command: string;
  args: string[];
  deviceId?: string | null;
}

export interface CommandOutput {
  success: boolean;
  commandLine: string;
  stdout: string;
  stderr: string;
  exitCode?: number | null;
}

export interface MirrorSession {
  deviceId: string;
  pid?: number | null;
  windowTitle: string;
  embedded: boolean;
  source: string;
  status: string;
  streamUrl?: string | null;
  width?: number | null;
  height?: number | null;
  rotation: number;
  title: string;
  error?: string | null;
}

export interface MirrorFrame {
  deviceId: string;
  dataUrl: string;
  width?: number | null;
  height?: number | null;
  rotation: number;
  capturedAtMs: number;
}

export interface MirrorBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface MirrorStartRequest {
  deviceId: string;
  bounds?: MirrorBounds | null;
}

export interface MirrorEmbedRequest {
  bounds: MirrorBounds;
}

export interface MirrorScreenshotRequest {
  deviceId: string;
}

export interface MirrorScreenshot {
  deviceId: string;
  path: string;
  capturedAtMs: number;
}

export interface MirrorTapRequest {
  deviceId: string;
  x: number;
  y: number;
}

export interface MirrorSwipeRequest {
  deviceId: string;
  fromX: number;
  fromY: number;
  toX: number;
  toY: number;
  durationMs: number;
}

export interface MirrorNavRequest {
  deviceId: string;
  action: "back" | "home" | "recent";
}

export interface FlutterRuntimeStatus {
  running: boolean;
  pid?: number | null;
  vmServiceUri?: string | null;
}

export interface RuntimeLogLine {
  stream: string;
  line: string;
  parsed?: unknown;
}

export interface FileEntry {
  path: string;
  name: string;
  isDir: boolean;
}

export interface GitOverview {
  gitAvailable: boolean;
  githubAvailable: boolean;
  isRepo: boolean;
  currentBranch?: string | null;
  branches: string[];
  hasChanges: boolean;
  hasRemoteOrigin: boolean;
}

export interface InspectorWidgetPayload {
  widgetType: string;
  file?: string | null;
  line?: number | null;
  column?: number | null;
  parentPath: string[];
  layoutMetadata?: unknown;
  raw: unknown;
}

export interface ChatContext {
  adbServer?: AdbServerStatus | null;
  selectedDeviceId?: string | null;
  connectedDevices: AndroidDevice[];
  virtualDevices: AndroidVirtualDevice[];
  flutterRuntime: FlutterRuntimeStatus;
  selectedWidget?: InspectorWidgetPayload | null;
  inspectMode: boolean;
  runState: string;
}

export type CodexReasoningEffort = "none" | "minimal" | "low" | "medium" | "high" | "xhigh";
export type CodexSandboxMode = "danger-full-access" | "workspace-write";

export interface CodexReasoningEffortOption {
  reasoningEffort: CodexReasoningEffort;
  description: string;
}

export interface CodexModelInfo {
  id: string;
  model: string;
  displayName: string;
  description: string;
  hidden: boolean;
  defaultReasoningEffort: CodexReasoningEffort;
  supportedReasoningEfforts: CodexReasoningEffortOption[];
  isDefault: boolean;
}

export type CodexInputItem =
  | {
      type: "text";
      text: string;
      textElements?: unknown[];
    }
  | {
      type: "image";
      url: string;
    }
  | {
      type: "localImage";
      path: string;
    }
  | {
      type: "skill";
      name: string;
      path: string;
    }
  | {
      type: "mention";
      name: string;
      path: string;
    };

export interface SavedProject {
  id: string;
  name: string;
  root: string;
  createdAtMs: number;
  lastOpenedAtMs: number;
}

export interface SavedCodexThread {
  id: string;
  projectId: string;
  providerThreadId: string;
  title: string;
  summary?: string | null;
  model?: string | null;
  createdAtMs: number;
  updatedAtMs: number;
}

export interface ProjectWorkspaceEntry {
  project: SavedProject;
  threads: SavedCodexThread[];
}

export interface WorkspaceSnapshot {
  projects: ProjectWorkspaceEntry[];
  selectedProjectId?: string | null;
  selectedThreadId?: string | null;
  appServerReady: boolean;
}

export interface CodexSessionInfo {
  threadId: string;
  providerThreadId?: string | null;
  cwd: string;
  model?: string | null;
  status: string;
}

export interface CodexEvent {
  kind: string;
  method?: string | null;
  textDelta?: string | null;
  requestId?: string | null;
  payload: unknown;
}

export interface CodexThreadMessage {
  id: string;
  role: string;
  text: string;
  phase?: string | null;
}

export interface CodexThreadState {
  session: CodexSessionInfo;
  thread: SavedCodexThread;
  messages: CodexThreadMessage[];
}
