import MonacoEditor from "@monaco-editor/react";
import {
  ArrowLeft,
  Bot,
  Bug,
  Camera,
  ChevronDown,
  ChevronRight,
  Crosshair,
  File,
  FileCode2,
  FileJson2,
  FileText,
  FolderOpen,
  GitBranch,
  Github,
  Home,
  Image,
  MessageSquare,
  MessageSquarePlus,
  Pencil,
  Palette,
  Play,
  Plus,
  Minus,
  Moon,
  RefreshCcw,
  Search,
  Send,
  Settings2,
  Sun,
  Square,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { Channel } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { editor as MonacoEditorApi } from "monaco-editor";
import { api } from "./api";
import type {
  AdbCommandRequest,
  AdbServerStatus,
  CodexInputItem,
  CodexModelInfo,
  CodexReasoningEffort,
  CodexSandboxMode,
  ChatContext,
  CodexEvent,
  CodexSessionInfo,
  CodexThreadMessage,
  CommandOutput,
  FileEntry,
  FlutterRuntimeStatus,
  GitOverview,
  InspectorWidgetPayload,
  AndroidDevice,
  AndroidVirtualDevice,
  MirrorBounds,
  MirrorFrame,
  MirrorNavRequest,
  MirrorSession,
  RuntimeLogLine,
  SavedCodexThread,
  SavedProject,
  WorkspaceSnapshot,
} from "./types";

type AdbCommandPresetId =
  | "state"
  | "model"
  | "androidVersion"
  | "screenSize"
  | "ipAddress"
  | "reboot";

type ActiveFlyout = "adb" | "git" | null;
type ComposerMenu = "tools" | "model" | "effort" | null;
type ThemeMode = "dark" | "light";
type ActiveScreen = "project" | "chat" | "settings";

type AppSettings = {
  themeMode: ThemeMode;
  defaultModel: string;
  defaultReasoningEffort: CodexReasoningEffort;
  defaultIncludeIdeContext: boolean;
  defaultPlanMode: boolean;
  codexSandboxMode: CodexSandboxMode;
};

type ComposerAttachment =
  | {
      id: string;
      kind: "image";
      name: string;
      url: string;
    }
  | {
      id: string;
      kind: "file";
      name: string;
      text: string;
    };

type SidebarContextMenu =
  | {
      kind: "project";
      project: SavedProject;
      x: number;
      y: number;
    }
  | {
      kind: "thread";
      thread: SavedCodexThread;
      x: number;
      y: number;
    };

type SidebarContextMenuTarget =
  | {
      kind: "project";
      project: SavedProject;
    }
  | {
      kind: "thread";
      thread: SavedCodexThread;
    };

const ADB_COMMAND_PRESETS: {
  id: AdbCommandPresetId;
  label: string;
  command: string;
  args: string[];
  requiresDevice: boolean;
  refreshAfterRun?: boolean;
}[] = [
  {
    id: "state",
    label: "Read selected device state",
    command: "get-state",
    args: [],
    requiresDevice: true,
  },
  {
    id: "model",
    label: "Read selected device model",
    command: "shell",
    args: ["getprop", "ro.product.model"],
    requiresDevice: true,
  },
  {
    id: "androidVersion",
    label: "Read Android version",
    command: "shell",
    args: ["getprop", "ro.build.version.release"],
    requiresDevice: true,
  },
  {
    id: "screenSize",
    label: "Read screen size",
    command: "shell",
    args: ["wm", "size"],
    requiresDevice: true,
  },
  {
    id: "ipAddress",
    label: "Read Wi-Fi IP address",
    command: "shell",
    args: ["ip", "addr", "show", "wlan0"],
    requiresDevice: true,
  },
  {
    id: "reboot",
    label: "Reboot selected device",
    command: "reboot",
    args: [],
    requiresDevice: true,
    refreshAfterRun: true,
  },
];

const APP_SETTINGS_STORAGE_KEY = "butter.app-settings.v1";
const SIDEBAR_COLLAPSED_WIDTH = 76;
const SIDEBAR_SNAP_THRESHOLD = 150;
const SIDEBAR_MIN_WIDTH = 220;
const SIDEBAR_MAX_WIDTH = 460;
const SIDEBAR_EXPANDED_WIDTH = 300;
const EDITOR_PANE_MIN_WIDTH = 320;
const EDITOR_PANE_MAX_WIDTH = 1600;
const DEFAULT_APP_SETTINGS: AppSettings = {
  themeMode: "dark",
  defaultModel: "gpt-5.4",
  defaultReasoningEffort: "high",
  defaultIncludeIdeContext: false,
  defaultPlanMode: false,
  codexSandboxMode: "danger-full-access",
};

export default function App() {
  const [appSettings, setAppSettings] = useState<AppSettings>(() => loadAppSettings());
  const [workspace, setWorkspace] = useState<WorkspaceSnapshot | null>(null);
  const [activeScreen, setActiveScreen] = useState<ActiveScreen>("project");
  const [sidebarQuery, setSidebarQuery] = useState("");
  const [activeProject, setActiveProject] = useState<SavedProject | null>(null);
  const [activeThread, setActiveThread] = useState<SavedCodexThread | null>(null);
  const [chatSession, setChatSession] = useState<CodexSessionInfo | null>(null);
  const [messages, setMessages] = useState<CodexThreadMessage[]>([]);
  const [events, setEvents] = useState<CodexEvent[]>([]);
  const [liveAssistantText, setLiveAssistantText] = useState("");
  const [prompt, setPrompt] = useState("");
  const [status, setStatus] = useState("Starting Butter");
  const [files, setFiles] = useState<FileEntry[]>([]);
  const [openFile, setOpenFile] = useState<string | null>(null);
  const [sourceText, setSourceText] = useState("");
  const [editorDirty, setEditorDirty] = useState(false);
  const [editorSaving, setEditorSaving] = useState(false);
  const [selectedWidget, setSelectedWidget] = useState<InspectorWidgetPayload | null>(null);
  const [runtime, setRuntime] = useState<FlutterRuntimeStatus>({ running: false });
  const [logs, setLogs] = useState<RuntimeLogLine[]>([]);
  const [devices, setDevices] = useState<AndroidDevice[]>([]);
  const [selectedDevice, setSelectedDevice] = useState("");
  const [inspectMode, setInspectMode] = useState(false);
  const [adbServer, setAdbServer] = useState<AdbServerStatus | null>(null);
  const [virtualDevices, setVirtualDevices] = useState<AndroidVirtualDevice[]>([]);
  const [selectedVirtualDevice, setSelectedVirtualDevice] = useState("");
  const [adbOutput, setAdbOutput] = useState<CommandOutput | null>(null);
  const [activeFlyout, setActiveFlyout] = useState<ActiveFlyout>(null);
  const [adbBusy, setAdbBusy] = useState(false);
  const [gitOverview, setGitOverview] = useState<GitOverview | null>(null);
  const [gitBusy, setGitBusy] = useState(false);
  const [gitOutput, setGitOutput] = useState<CommandOutput | null>(null);
  const [runBusy, setRunBusy] = useState(false);
  const [turnState, setTurnState] = useState<"idle" | "starting" | "running" | "interrupting">("idle");
  const [activeTurnId, setActiveTurnId] = useState<string | null>(null);
  const [includeIdeContext, setIncludeIdeContext] = useState(appSettings.defaultIncludeIdeContext);
  const [includeCurrentWidget, setIncludeCurrentWidget] = useState(false);
  const [planModeEnabled, setPlanModeEnabled] = useState(appSettings.defaultPlanMode);
  const [reasoningEffort, setReasoningEffort] = useState<CodexReasoningEffort>(appSettings.defaultReasoningEffort);
  const [availableModels, setAvailableModels] = useState<CodexModelInfo[]>([]);
  const [selectedModel, setSelectedModel] = useState(appSettings.defaultModel);
  const [composerAttachments, setComposerAttachments] = useState<ComposerAttachment[]>([]);
  const [sidebarWidth, setSidebarWidth] = useState(300);
  const [sidebarContextMenu, setSidebarContextMenu] = useState<SidebarContextMenu | null>(null);
  const [editorPaneWidth, setEditorPaneWidth] = useState(460);
  const [devicePaneWidth, setDevicePaneWidth] = useState(360);
  const [mirrorPaneOpen, setMirrorPaneOpen] = useState(false);
  const [mirrorSession, setMirrorSession] = useState<MirrorSession | null>(null);
  const [mirrorFrame, setMirrorFrame] = useState<MirrorFrame | null>(null);
  const [mirrorBusy, setMirrorBusy] = useState(false);
  const [mirrorError, setMirrorError] = useState<string | null>(null);
  const [mirrorBounds, setMirrorBounds] = useState<MirrorBounds | null>(null);
  const [threadScreenBusy, setThreadScreenBusy] = useState(false);
  const resizeStateRef = useRef<
    | {
        pane: "sidebar" | "editor" | "device";
        pointerX: number;
        startWidth: number;
      }
    | null
  >(null);
  const processedEventCountRef = useRef(0);
  const sidebarContextMenuRef = useRef<HTMLDivElement | null>(null);
  const mirrorSessionRef = useRef<MirrorSession | null>(null);
  const mirrorBlobUrlRef = useRef<string | null>(null);
  const lastMirrorStreamAtRef = useRef(0);
  const sidebarCollapsed = sidebarWidth <= SIDEBAR_COLLAPSED_WIDTH + 4;

  const revokeMirrorBlobUrl = useCallback(() => {
    if (!mirrorBlobUrlRef.current) {
      return;
    }
    URL.revokeObjectURL(mirrorBlobUrlRef.current);
    mirrorBlobUrlRef.current = null;
  }, []);

  const updateAppSettings = useCallback((updater: (current: AppSettings) => AppSettings) => {
    setAppSettings((current) => {
      const next = updater(current);
      persistAppSettings(next);
      return next;
    });
  }, []);

  const refreshWorkspace = useCallback(async (preserveStatus = true) => {
    const snapshot = await api.workspaceSnapshot();
    setWorkspace(snapshot);
    if (!preserveStatus) {
      setStatus("Workspace ready");
    }
    return snapshot;
  }, []);

  const refreshGitOverview = useCallback(async (project?: SavedProject | null) => {
    const targetProject = project ?? activeProject;
    if (!targetProject) {
      setGitOverview(null);
      return null;
    }
    const next = await api.gitOverview(targetProject.root);
    setGitOverview(next);
    return next;
  }, [activeProject]);

  const resetChatState = useCallback(() => {
    setActiveThread(null);
    setChatSession(null);
    setMessages([]);
    setEvents([]);
    setLiveAssistantText("");
    setPrompt("");
    setComposerAttachments([]);
    setActiveTurnId(null);
    setTurnState("idle");
    processedEventCountRef.current = 0;
  }, []);

  const applyDefaultComposerPreferences = useCallback(
    (models: CodexModelInfo[] = availableModels, nextSettings: AppSettings = appSettings) => {
      const preferredModel = resolveModelInfo(models, nextSettings.defaultModel)?.model ?? nextSettings.defaultModel;
      const preferredEffort = resolveReasoningEffort(
        resolveModelInfo(models, preferredModel),
        nextSettings.defaultReasoningEffort,
      );
      setSelectedModel(preferredModel);
      setReasoningEffort(preferredEffort);
      setIncludeIdeContext(nextSettings.defaultIncludeIdeContext);
      setPlanModeEnabled(nextSettings.defaultPlanMode);
    },
    [appSettings, availableModels],
  );

  useEffect(() => {
    void refreshWorkspace(false);
  }, [refreshWorkspace]);

  useEffect(() => {
    document.documentElement.dataset.theme = appSettings.themeMode;
  }, [appSettings.themeMode]);

  useEffect(() => {
    void api
      .listCodexModels()
      .then((models) => {
        setAvailableModels(models);
        const defaultModel = resolveModelInfo(models, appSettings.defaultModel);
        if (!defaultModel) return;
        setSelectedModel((current) => (models.some((model) => model.model === current) ? current : defaultModel.model));
        setReasoningEffort((current) => {
          if (defaultModel.supportedReasoningEfforts.some((entry) => entry.reasoningEffort === current)) {
            return current;
          }
          return resolveReasoningEffort(defaultModel, appSettings.defaultReasoningEffort);
        });
      })
      .catch(() => undefined);
  }, [appSettings.defaultModel, appSettings.defaultReasoningEffort]);

  useEffect(() => {
    if (!workspace) return;

    const activeProjectEntry = activeProject
      ? workspace.projects.find((entry) => entry.project.id === activeProject.id)
      : undefined;
    if (activeProjectEntry) {
      setActiveProject(activeProjectEntry.project);
      return;
    }

    const selectedProject =
      workspace.projects.find((entry) => entry.project.id === workspace.selectedProjectId)?.project ?? null;
    if (selectedProject) {
      setActiveProject(selectedProject);
    }
  }, [activeProject?.id, workspace]);

  useEffect(() => {
    if (!workspace || !activeThread) return;

    const nextThread = workspace.projects
      .flatMap((entry) => entry.threads)
      .find((thread) => thread.id === activeThread.id);

    if (nextThread) {
      setActiveThread(nextThread);
      return;
    }

    setActiveScreen("project");
    resetChatState();
  }, [activeThread, resetChatState, workspace]);

  const selectedModelInfo = useMemo(
    () => availableModels.find((model) => model.model === selectedModel) ?? null,
    [availableModels, selectedModel],
  );

  const availableEfforts = useMemo(
    () => selectedModelInfo?.supportedReasoningEfforts.map((entry) => entry.reasoningEffort) ?? [],
    [selectedModelInfo],
  );

  useEffect(() => {
    if (!selectedModelInfo) return;
    setReasoningEffort((current) =>
      selectedModelInfo.supportedReasoningEfforts.some((entry) => entry.reasoningEffort === current)
        ? current
        : resolveReasoningEffort(selectedModelInfo, appSettings.defaultReasoningEffort),
    );
  }, [appSettings.defaultReasoningEffort, selectedModelInfo]);

  useEffect(() => {
    const timer = window.setInterval(() => {
      void api.flutterStatus().then(setRuntime).catch(() => undefined);
      void api.runtimeLogs().then(setLogs).catch(() => undefined);
      void api.codexEvents().then(setEvents).catch(() => undefined);
    }, 1200);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    if (!activeProject) {
      setFiles([]);
      setGitOverview(null);
      return;
    }

    void api
      .listProjectFiles(activeProject.root)
      .then((next) => {
        setFiles(next);
      })
      .catch(() => undefined);
    void api.startDartLsp(activeProject.root).catch(() => undefined);
    void refreshGitOverview(activeProject).catch(() => {
      setGitOverview(null);
    });
  }, [activeProject, refreshGitOverview]);

  useEffect(() => {
    setOpenFile(null);
    setSourceText("");
    setEditorDirty(false);
    setIncludeCurrentWidget(false);
    setSelectedWidget(null);
  }, [activeProject?.root]);

  const syncThreadMessages = useCallback(
    async (threadId: string, options?: { completed?: boolean }) => {
      try {
        const next = await api.readCodexThread(threadId);
        setActiveThread((current) => (current?.id === threadId ? next.thread : current));
        setChatSession(next.session);
        if (next.session.model) {
          setSelectedModel(next.session.model);
        }
        setMessages(next.messages);
        setLiveAssistantText("");
        setActiveTurnId(null);
        setTurnState("idle");
        if (options?.completed) {
          setStatus("Codex turn completed");
        }
        await refreshWorkspace();
      } catch (error) {
        setLiveAssistantText("");
        setActiveTurnId(null);
        setTurnState("idle");
        setStatus(describeError(error, "Failed to refresh the active thread."));
      }
    },
    [refreshWorkspace],
  );

  useEffect(() => {
    if (events.length < processedEventCountRef.current) {
      processedEventCountRef.current = 0;
      setLiveAssistantText("");
      setActiveTurnId(null);
      setTurnState("idle");
    }

    const nextEvents = events.slice(processedEventCountRef.current);
    if (nextEvents.length === 0) return;

    let nextDelta = "";
    let completed = false;

    for (const event of nextEvents) {
      if (event.method === "item/agentMessage/delta" && event.textDelta) {
        nextDelta += event.textDelta;
      }
      if (event.method === "turn/started") {
        const nextTurnId = readTurnIdFromEvent(event);
        if (nextTurnId) {
          setActiveTurnId(nextTurnId);
        }
        setTurnState((current) => (current === "interrupting" ? current : "running"));
      }
      if (event.method === "turn/completed") {
        completed = true;
      }
    }

    if (completed) {
      if (nextDelta) {
        setLiveAssistantText((current) => current + nextDelta);
      }
      if (activeThread) {
        void syncThreadMessages(activeThread.id, { completed: true });
      } else {
        setLiveAssistantText("");
        setActiveTurnId(null);
        setTurnState("idle");
        setStatus("Codex turn completed");
      }
    } else if (nextDelta) {
      setLiveAssistantText((current) => current + nextDelta);
    }

    processedEventCountRef.current = events.length;
  }, [activeThread, events, syncThreadMessages]);

  const refreshVirtualDevices = useCallback(async () => {
    try {
      const next = await api.listVirtualDevices();
      setVirtualDevices(next);
      const preferredVirtualDevice =
        (selectedVirtualDevice && next.some((device) => device.name === selectedVirtualDevice)
          ? selectedVirtualDevice
          : next[0]?.name) ?? "";
      setSelectedVirtualDevice(preferredVirtualDevice);
      return next;
    } catch {
      setVirtualDevices([]);
      setSelectedVirtualDevice("");
      return [];
    }
  }, [selectedVirtualDevice]);

  const refreshDevices = useCallback(async () => {
    const next = await api.listDevices();
    setDevices(next);
    const preferredDeviceId =
      (selectedDevice && next.some((device) => device.id === selectedDevice) ? selectedDevice : next[0]?.id) ?? null;
    setSelectedDevice(preferredDeviceId ?? "");
    return preferredDeviceId;
  }, [selectedDevice]);

  const refreshAdbState = useCallback(async (options?: { ensureServer?: boolean }) => {
    const nextStatus = options?.ensureServer ? await api.ensureAdbServer() : await api.adbServerStatus();
    setAdbServer(nextStatus);

    if (nextStatus.running || options?.ensureServer) {
      await refreshDevices().catch(() => {
        setDevices([]);
        setSelectedDevice("");
      });
    } else {
      setDevices([]);
      setSelectedDevice("");
    }

    await refreshVirtualDevices();
    return nextStatus;
  }, [refreshDevices, refreshVirtualDevices]);

  useEffect(() => {
    void refreshAdbState();
  }, [refreshAdbState]);

  useEffect(() => {
    void api.setActiveDevice(selectedDevice || null).catch(() => undefined);
  }, [selectedDevice]);

  useEffect(() => {
    void api.mirrorSessionStatus().then(setMirrorSession).catch(() => undefined);
  }, []);

  useEffect(() => {
    mirrorSessionRef.current = mirrorSession;
  }, [mirrorSession]);

  useEffect(() => {
    const channel = new Channel<ArrayBuffer>();
    channel.onmessage = (buffer) => {
      const session = mirrorSessionRef.current;
      if (!session) {
        return;
      }

      const nextUrl = URL.createObjectURL(new Blob([buffer], { type: "image/jpeg" }));
      lastMirrorStreamAtRef.current = Date.now();
      setMirrorError(null);
      setMirrorFrame((current) => {
        const previousUrl = mirrorBlobUrlRef.current;
        mirrorBlobUrlRef.current = nextUrl;
        if (previousUrl) {
          URL.revokeObjectURL(previousUrl);
        }
        return {
          deviceId: session.deviceId,
          dataUrl: nextUrl,
          width: current?.width ?? session.width ?? null,
          height: current?.height ?? session.height ?? null,
          rotation: 0,
          capturedAtMs: Date.now(),
        };
      });
    };

    void api.subscribeMirrorFrames(channel).catch(() => undefined);

    return () => {
      revokeMirrorBlobUrl();
    };
  }, [revokeMirrorBlobUrl]);

  useEffect(() => {
    if (!mirrorPaneOpen || !mirrorSession?.embedded || !["streaming", "fallback"].includes(mirrorSession.status)) {
      return;
    }

    let cancelled = false;
    let fallbackTimer: number | undefined;

    async function refreshIfStale() {
      const lastFrameAge = Date.now() - lastMirrorStreamAtRef.current;
      if (lastMirrorStreamAtRef.current !== 0 && lastFrameAge < 650) {
        return;
      }

      try {
        const next = await api.mirrorFrame();
        if (!cancelled) {
          setMirrorFrame((current) => (current?.capturedAtMs === next.capturedAtMs ? current : next));
          setMirrorError(null);
        }
      } catch (error) {
        if (!cancelled) {
          const message = describeError(error, "Unable to refresh the device screen.");
          if (!message.includes("first frame is not ready yet")) {
            setMirrorError(message);
          }
        }
      }
    }

    fallbackTimer = window.setInterval(() => {
      void refreshIfStale();
    }, 450);

    void refreshIfStale();
    return () => {
      cancelled = true;
      if (fallbackTimer !== undefined) {
        window.clearInterval(fallbackTimer);
      }
    };
  }, [mirrorPaneOpen, mirrorSession?.deviceId, mirrorSession?.embedded, mirrorSession?.status]);

  useEffect(() => {
    if (!mirrorPaneOpen || !mirrorSession?.embedded || !mirrorBounds) {
      return;
    }

    let cancelled = false;
    const timer = window.setTimeout(() => {
      void api
        .syncMirrorEmbed(mirrorBounds)
        .then((next) => {
          if (!cancelled) {
            setMirrorSession(next);
          }
        })
        .catch((error) => {
          if (!cancelled) {
            setMirrorError(describeError(error, "Unable to resize the device screen."));
          }
        });
    }, 140);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [
    mirrorBounds?.height,
    mirrorBounds?.width,
    mirrorPaneOpen,
    mirrorSession?.deviceId,
    mirrorSession?.embedded,
  ]);

  const ensureAdbServer = useCallback(async () => {
    const nextStatus = await refreshAdbState({ ensureServer: true });
    if (!nextStatus.running) {
      throw new Error(nextStatus.error ?? "ADB server is not running.");
    }
    return nextStatus;
  }, [refreshAdbState]);

  const ensureFlutterRunning = useCallback(async () => {
    if (!activeProject) {
      throw new Error("Select a project to run Flutter.");
    }

    await ensureAdbServer();
    let next = await api.flutterStatus();
    setRuntime(next);
    if (next.running) {
      return next;
    }

    const deviceId = await refreshDevices();
    if (!deviceId) {
      throw new Error("No Android devices or emulators are available.");
    }
    setStatus("Starting Flutter run");
    next = await api.startFlutterProject(activeProject.root, deviceId);
    setRuntime(next);
    setSelectedWidget(null);
    return next;
  }, [activeProject, ensureAdbServer, refreshDevices]);

  const waitForVmService = useCallback(async () => {
    const uri = await api.waitForVmService(90_000);
    const next = await api.flutterStatus();
    setRuntime(next);
    return uri;
  }, []);

  const ensureInspectorReady = useCallback(async () => {
    await ensureFlutterRunning();
    setStatus("Connecting Flutter inspector");
    await waitForVmService();
    await api.enableInspectMode();
    await api.enableFlutterInspector();
    setInspectMode(true);
  }, [ensureFlutterRunning, waitForVmService]);

  const openProjectFile = useCallback(
    async (path: string) => {
      if (!activeProject) return;
      if (editorDirty && openFile && openFile !== path) {
        const shouldDiscard = window.confirm(`Discard unsaved changes in ${openFile}?`);
        if (!shouldDiscard) {
          return;
        }
      }
      const content = await api.readProjectFile(activeProject.root, path);
      setOpenFile(path);
      setSourceText(content);
      setEditorDirty(false);
      setStatus(path);
    },
    [activeProject, editorDirty, openFile],
  );

  const saveOpenFile = useCallback(async () => {
    if (!activeProject || !openFile || editorSaving || !editorDirty) return;
    setEditorSaving(true);
    try {
      await api.saveProjectFile(activeProject.root, openFile, sourceText);
      setEditorDirty(false);
      setStatus(`Saved ${openFile}`);
      await refreshWorkspace();
    } catch (error) {
      setStatus(describeError(error, `Failed to save ${openFile}.`));
    } finally {
      setEditorSaving(false);
    }
  }, [activeProject, editorDirty, editorSaving, openFile, refreshWorkspace, sourceText]);

  const handleRefreshGit = useCallback(async () => {
    try {
      const next = await refreshGitOverview();
      if (!activeProject) {
        setStatus("Select a project first.");
      } else if (next?.isRepo) {
        setStatus(`Git: ${next.currentBranch ?? "detached HEAD"}`);
      } else {
        setStatus("Git repository not initialized.");
      }
    } catch (error) {
      setStatus(describeError(error, "Failed to refresh Git state."));
    }
  }, [activeProject, refreshGitOverview]);

  const handleSwitchGitBranch = useCallback(
    async (branch: string) => {
      if (!activeProject) {
        setStatus("Select a project first.");
        return;
      }
      if (editorDirty && openFile) {
        const shouldDiscard = window.confirm(`Discard unsaved changes in ${openFile} before switching branches?`);
        if (!shouldDiscard) {
          return;
        }
      }
      setGitBusy(true);
      try {
        const result = await api.gitSwitchBranch(activeProject.root, branch);
        setGitOutput(result);
        setOpenFile(null);
        setSourceText("");
        setEditorDirty(false);
        const nextFiles = await api.listProjectFiles(activeProject.root);
        setFiles(nextFiles);
        await refreshGitOverview(activeProject);
        setStatus(`Switched to ${branch}`);
      } catch (error) {
        setStatus(describeError(error, `Failed to switch to ${branch}.`));
      } finally {
        setGitBusy(false);
      }
    },
    [activeProject, editorDirty, openFile, refreshGitOverview],
  );

  const handleGitInit = useCallback(async () => {
    if (!activeProject) {
      setStatus("Select a project first.");
      return;
    }
    setGitBusy(true);
    try {
      const result = await api.gitInitRepository(activeProject.root);
      setGitOutput(result);
      await refreshGitOverview(activeProject);
      setStatus("Git repository initialized");
    } catch (error) {
      setStatus(describeError(error, "Failed to initialize Git."));
    } finally {
      setGitBusy(false);
    }
  }, [activeProject, refreshGitOverview]);

  const handleGitCommit = useCallback(async () => {
    if (!activeProject) {
      setStatus("Select a project first.");
      return;
    }
    const message = window.prompt("Commit message");
    if (!message || !message.trim()) {
      return;
    }
    setGitBusy(true);
    try {
      const result = await api.gitCommitRepository(activeProject.root, message.trim());
      setGitOutput(result);
      await refreshGitOverview(activeProject);
      setStatus(`Committed: ${message.trim()}`);
    } catch (error) {
      setStatus(describeError(error, "Failed to commit changes."));
    } finally {
      setGitBusy(false);
    }
  }, [activeProject, refreshGitOverview]);

  const handleGitPush = useCallback(async () => {
    if (!activeProject) {
      setStatus("Select a project first.");
      return;
    }
    setGitBusy(true);
    try {
      const result = await api.gitPushRepository(activeProject.root);
      setGitOutput(result);
      await refreshGitOverview(activeProject);
      setStatus("Pushed current branch");
    } catch (error) {
      setStatus(describeError(error, "Failed to push the current branch."));
    } finally {
      setGitBusy(false);
    }
  }, [activeProject, refreshGitOverview]);

  const handleGithubPublish = useCallback(async (privateRepo: boolean) => {
    if (!activeProject) {
      setStatus("Select a project first.");
      return;
    }
    const suggestedName = activeProject.name
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9._-]+/g, "-")
      .replace(/^-+|-+$/g, "");
    const repoName = window.prompt("GitHub repository name", suggestedName || undefined);
    if (!repoName || !repoName.trim()) {
      return;
    }
    setGitBusy(true);
    try {
      const result = await api.githubPublishRepository(activeProject.root, repoName.trim(), privateRepo);
      setGitOutput(result);
      await refreshGitOverview(activeProject);
      setStatus(`Published to GitHub: ${repoName.trim()}`);
    } catch (error) {
      setStatus(describeError(error, "Failed to publish to GitHub."));
    } finally {
      setGitBusy(false);
    }
  }, [activeProject, refreshGitOverview]);

  useEffect(() => {
    if (!activeProject || files.length === 0 || openFile) return;
    const preferredFile =
      files.find((entry) => !entry.isDir && entry.path === "lib/main.dart") ??
      files.find((entry) => !entry.isDir && entry.path.endsWith(".dart")) ??
      files.find((entry) => !entry.isDir);
    if (!preferredFile) return;
    void openProjectFile(preferredFile.path);
  }, [activeProject, files, openFile, openProjectFile]);

  const selectProject = useCallback(
    async (projectId: string) => {
      const project = await api.selectProject(projectId);
      setActiveProject(project);
      setActiveScreen("project");
      resetChatState();
      applyDefaultComposerPreferences();
      setStatus(project.root);
      await refreshWorkspace();
    },
    [applyDefaultComposerPreferences, refreshWorkspace, resetChatState],
  );

  const saveProjectAtPath = useCallback(async (path: string) => {
    const project = await api.saveProject(path);
    setSidebarQuery("");
    setActiveProject(project);
    setActiveScreen("project");
    resetChatState();
    applyDefaultComposerPreferences();
    await refreshWorkspace();
    setStatus(`Added ${project.name}`);
    return project;
  }, [applyDefaultComposerPreferences, refreshWorkspace, resetChatState]);

  const submitSidebarQuery = useCallback(async () => {
    const trimmed = sidebarQuery.trim();
    if (!trimmed.startsWith("/")) return;
    try {
      await saveProjectAtPath(trimmed);
    } catch (error) {
      setStatus(describeError(error, "Failed to add the project."));
    }
  }, [saveProjectAtPath, sidebarQuery]);

  const createProjectFromSidebar = useCallback(async () => {
    const trimmed = sidebarQuery.trim();
    try {
      if (trimmed.startsWith("/")) {
        await saveProjectAtPath(trimmed);
        return;
      }

      const pickedPath = await api.pickProjectDirectory();
      if (!pickedPath) {
        return;
      }
      await saveProjectAtPath(pickedPath);
    } catch (error) {
      setStatus(describeError(error, "Failed to add the project."));
    }
  }, [saveProjectAtPath, sidebarQuery]);

  const handleSidebarRefresh = useCallback(async () => {
    try {
      await refreshWorkspace(false);
      setStatus("Workspace refreshed");
    } catch (error) {
      setStatus(describeError(error, "Failed to refresh the workspace."));
    }
  }, [refreshWorkspace]);

  const handleResumeThread = useCallback(
    async (thread: SavedCodexThread) => {
      setActiveScreen("chat");
      setThreadScreenBusy(true);
      try {
        const project =
          workspace?.projects.find((entry) => entry.project.id === thread.projectId)?.project ??
          (await api.selectProject(thread.projectId));
        setActiveProject(project);
        setActiveThread(thread);
        setChatSession(null);
        setMessages([]);
        setEvents([]);
        setLiveAssistantText("");
        setPrompt("");
        setComposerAttachments([]);
        setActiveTurnId(null);
        setTurnState("idle");
        processedEventCountRef.current = 0;

        const next = await api.resumeCodexThread(thread.id, appSettings.codexSandboxMode);
        const resumedProject =
          workspace?.projects.find((entry) => entry.project.id === next.thread.projectId)?.project ??
          project;
        setActiveProject(resumedProject);
        setActiveThread(next.thread);
        setChatSession(next.session);
        if (next.session.model) {
          setSelectedModel(next.session.model);
        }
        setMessages(next.messages);
        setEvents([]);
        setLiveAssistantText("");
        setPrompt("");
        setComposerAttachments([]);
        setActiveTurnId(null);
        setTurnState("idle");
        processedEventCountRef.current = 0;
        setStatus(`Resumed ${next.thread.title}`);
        await refreshWorkspace();
      } catch {
        setStatus(`Opened ${thread.title}. Codex will reconnect when you send a message.`);
      } finally {
        setThreadScreenBusy(false);
      }
    },
    [appSettings.codexSandboxMode, refreshWorkspace, workspace?.projects],
  );

  const startThread = useCallback(async (project?: SavedProject | null) => {
    const targetProject = project ?? activeProject;
    if (!targetProject) return;
    setActiveScreen("chat");
    setThreadScreenBusy(true);
    resetChatState();
    setActiveProject(targetProject);
    const model = resolveModelInfo(availableModels, selectedModel)?.model ?? selectedModel;
    try {
      const next = await api.startCodexThread(targetProject.id, model, appSettings.codexSandboxMode);
      setActiveProject(targetProject);
      setActiveThread(next.thread);
      setChatSession(next.session);
      if (next.session.model) {
        setSelectedModel(next.session.model);
      }
      setMessages(next.messages);
      setEvents([]);
      setLiveAssistantText("");
      setPrompt("");
      setComposerAttachments([]);
      setActiveTurnId(null);
      setTurnState("idle");
      processedEventCountRef.current = 0;
      setStatus(`Started ${next.thread.title}`);
      await refreshWorkspace();
    } finally {
      setThreadScreenBusy(false);
    }
  }, [activeProject, appSettings.codexSandboxMode, availableModels, refreshWorkspace, resetChatState, selectedModel]);

  const openSidebarContextMenu = useCallback(
    (event: React.MouseEvent, target: SidebarContextMenuTarget) => {
      event.preventDefault();
      const menuWidth = 196;
      const menuHeight = 108;
      const x = clamp(event.clientX, 12, window.innerWidth - menuWidth);
      const y = clamp(event.clientY, 12, window.innerHeight - menuHeight);
      setSidebarContextMenu(
        target.kind === "project"
          ? { kind: "project", project: target.project, x, y }
          : { kind: "thread", thread: target.thread, x, y },
      );
    },
    [],
  );

  useEffect(() => {
    if (!sidebarContextMenu) return;

    const handleWindowMouseDown = (event: MouseEvent) => {
      if (!sidebarContextMenuRef.current?.contains(event.target as Node)) {
        setSidebarContextMenu(null);
      }
    };

    const handleWindowKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setSidebarContextMenu(null);
      }
    };

    const closeMenu = () => setSidebarContextMenu(null);

    window.addEventListener("mousedown", handleWindowMouseDown);
    window.addEventListener("keydown", handleWindowKeyDown);
    window.addEventListener("resize", closeMenu);
    window.addEventListener("blur", closeMenu);
    return () => {
      window.removeEventListener("mousedown", handleWindowMouseDown);
      window.removeEventListener("keydown", handleWindowKeyDown);
      window.removeEventListener("resize", closeMenu);
      window.removeEventListener("blur", closeMenu);
    };
  }, [sidebarContextMenu]);

  const handleRenameProject = useCallback(
    async (project: SavedProject) => {
      setSidebarContextMenu(null);
      const nextName = window.prompt("Rename project", project.name)?.trim();
      if (!nextName || nextName === project.name) return;

      try {
        const renamed = await api.renameProject(project.id, nextName);
        if (activeProject?.id === renamed.id) {
          setActiveProject(renamed);
        }
        await refreshWorkspace();
        setStatus(`Renamed project to ${renamed.name}`);
      } catch (error) {
        setStatus(describeError(error, "Failed to rename the project."));
      }
    },
    [activeProject?.id, refreshWorkspace],
  );

  const handleDeleteProject = useCallback(
    async (project: SavedProject) => {
      setSidebarContextMenu(null);
      if (!window.confirm(`Delete project "${project.name}" and all of its threads?`)) {
        return;
      }

      try {
        await api.deleteProject(project.id);
        if (activeProject?.id === project.id) {
          setActiveProject(null);
          setActiveScreen("project");
          resetChatState();
        }
        await refreshWorkspace();
        setStatus(`Deleted ${project.name}`);
      } catch (error) {
        setStatus(describeError(error, "Failed to delete the project."));
      }
    },
    [activeProject?.id, refreshWorkspace, resetChatState],
  );

  const handleRenameThreadAction = useCallback(
    async (thread: SavedCodexThread) => {
      setSidebarContextMenu(null);
      const nextTitle = window.prompt("Rename thread", thread.title)?.trim();
      if (!nextTitle || nextTitle === thread.title) return;

      try {
        const renamed = await api.renameThread(thread.id, nextTitle);
        if (activeThread?.id === renamed.id) {
          setActiveThread(renamed);
        }
        await refreshWorkspace();
        setStatus(`Renamed thread to ${renamed.title}`);
      } catch (error) {
        setStatus(describeError(error, "Failed to rename the thread."));
      }
    },
    [activeThread?.id, refreshWorkspace],
  );

  const handleDeleteThreadAction = useCallback(
    async (thread: SavedCodexThread) => {
      setSidebarContextMenu(null);
      if (!window.confirm(`Delete thread "${thread.title}"?`)) {
        return;
      }

      try {
        await api.deleteThread(thread.id);
        if (activeThread?.id === thread.id) {
          setActiveScreen("project");
          resetChatState();
          applyDefaultComposerPreferences();
        }
        await refreshWorkspace();
        setStatus(`Deleted ${thread.title}`);
      } catch (error) {
        setStatus(describeError(error, "Failed to delete the thread."));
      }
    },
    [activeThread?.id, applyDefaultComposerPreferences, refreshWorkspace, resetChatState],
  );

  const startFlutter = useCallback(async () => {
    setRunBusy(true);
    try {
      await ensureFlutterRunning();
      setStatus("Flutter run started");
    } catch (error) {
      setStatus(describeError(error, "Failed to start Flutter run."));
    } finally {
      setRunBusy(false);
    }
  }, [ensureFlutterRunning]);

  const hotReload = useCallback(async () => {
    try {
      await ensureFlutterRunning();
      await api.hotReload();
      setStatus("Hot reload sent");
    } catch (error) {
      setStatus(describeError(error, "Hot reload failed."));
    }
  }, [ensureFlutterRunning]);

  const toggleInspect = useCallback(async () => {
    try {
      if (inspectMode) {
        await api.disableFlutterInspector().catch(() => undefined);
        await api.disableInspectMode();
        setInspectMode(false);
        setStatus("Inspect mode off");
        return;
      }

      await ensureInspectorReady();
      setStatus("Inspect mode on");
    } catch (error) {
      setStatus(describeError(error, "Failed to enable inspect mode."));
    }
  }, [ensureInspectorReady, inspectMode]);

  const ensureThreadSession = useCallback(
    async (thread: SavedCodexThread) => {
      if (chatSession?.providerThreadId === thread.providerThreadId) {
        return chatSession;
      }

      const next = await api.resumeCodexThread(thread.id, appSettings.codexSandboxMode);
      const project =
        workspace?.projects.find((entry) => entry.project.id === next.thread.projectId)?.project ??
        activeProject;
      if (project) {
        setActiveProject(project);
      }
      setActiveThread(next.thread);
      setChatSession(next.session);
      if (next.session.model) {
        setSelectedModel(next.session.model);
      }
      setMessages(next.messages);
      setEvents([]);
      setLiveAssistantText("");
      setActiveTurnId(null);
      setTurnState("idle");
      processedEventCountRef.current = 0;
      await refreshWorkspace();
      return next.session;
    },
    [activeProject, appSettings.codexSandboxMode, chatSession, refreshWorkspace, workspace?.projects],
  );

  const sendTurn = useCallback(async () => {
    if (!activeThread) return;

    const hasPrompt = prompt.trim().length > 0;
    const context: ChatContext | null = includeIdeContext
      ? {
          adbServer,
          selectedDeviceId: selectedDevice || null,
          connectedDevices: devices,
          virtualDevices,
          flutterRuntime: runtime,
          selectedWidget,
          inspectMode,
          runState: runBusy ? "starting" : runtime.running ? "running" : "idle",
        }
      : null;
    const inputItems = buildCodexInputItems(composerAttachments);
    const selectedWidgetInputItem = includeCurrentWidget ? buildSelectedWidgetInputItem(selectedWidget) : null;
    if (selectedWidgetInputItem) {
      inputItems.push(selectedWidgetInputItem);
    }

    if (!hasPrompt && inputItems.length === 0 && !context) {
      return;
    }

    try {
      await ensureThreadSession(activeThread);
    } catch (error) {
      setStatus(describeError(error, "Failed to resume the selected thread."));
      return;
    }

    const nextPrompt = prompt;
    setPrompt("");
    setTurnState("starting");
    setMessages((current) => [
      ...current,
      {
        id: `user-${Date.now()}`,
        role: "user",
        text: buildOptimisticUserMessage(
          nextPrompt,
          composerAttachments,
          includeIdeContext,
          includeCurrentWidget,
          selectedWidget,
        ),
      },
    ]);

    try {
      setStatus("Codex turn started");
      const next = await api.sendCodexTurn(activeThread.id, nextPrompt, context, selectedModel, {
        effort: reasoningEffort,
        planMode: planModeEnabled,
        inputItems,
        sandboxMode: appSettings.codexSandboxMode,
      });
      setChatSession(next.session);
      setActiveThread(next.thread);
      if (next.session.model) {
        setSelectedModel(next.session.model);
      }
      setComposerAttachments([]);
      setStatus("Codex turn running");
      await refreshWorkspace();
    } catch (error) {
      setActiveTurnId(null);
      setTurnState("idle");
      setStatus(describeError(error, "Codex turn failed."));
    }
  }, [
    activeThread,
    adbServer,
    appSettings.codexSandboxMode,
    composerAttachments,
    devices,
    includeCurrentWidget,
    includeIdeContext,
    inspectMode,
    planModeEnabled,
    prompt,
    reasoningEffort,
    refreshWorkspace,
    runBusy,
    selectedModel,
    selectedDevice,
    selectedWidget,
    runtime,
    virtualDevices,
    ensureThreadSession,
  ]);

  const interruptTurn = useCallback(async () => {
    if (!activeThread?.providerThreadId || !activeTurnId) return;
    setTurnState("interrupting");
    try {
      await api.interruptCodexTurn(activeThread.providerThreadId, activeTurnId);
      setStatus("Interrupt requested");
    } catch (error) {
      setTurnState("running");
      setStatus(describeError(error, "Failed to interrupt the current turn."));
    }
  }, [activeThread?.providerThreadId, activeTurnId]);

  const handleAttachFiles = useCallback(async (nextFiles: FileList | null) => {
    if (!nextFiles || nextFiles.length === 0) return;

    const attachments = await Promise.all(
      Array.from(nextFiles).map(async (file) => ({
        id: crypto.randomUUID(),
        kind: "file" as const,
        name: file.name,
        text: `[Attached file: ${file.name}]\n\n\`\`\`\n${truncateAttachmentText(await file.text())}\n\`\`\``,
      })),
    );

    setComposerAttachments((current) => [...current, ...attachments]);
  }, []);

  const handleAttachImages = useCallback(async (nextFiles: FileList | null) => {
    if (!nextFiles || nextFiles.length === 0) return;

    const imageFiles = Array.from(nextFiles).filter((file) => file.type.startsWith("image/"));
    if (imageFiles.length === 0) return;

    const attachments = await Promise.all(
      imageFiles.map(async (file) => ({
        id: crypto.randomUUID(),
        kind: "image" as const,
        name: file.name,
        url: await readFileAsDataUrl(file),
      })),
    );

    setComposerAttachments((current) => [...current, ...attachments]);
  }, []);

  const handlePasteAttachments = useCallback(async (event: React.ClipboardEvent<HTMLTextAreaElement>) => {
    const imageItems = Array.from(event.clipboardData.items).filter((item) => item.type.startsWith("image/"));
    if (imageItems.length === 0) return;

    event.preventDefault();
    const files = imageItems.map((item) => item.getAsFile()).filter((file): file is File => file !== null);
    if (files.length === 0) return;

    const attachments = await Promise.all(
      files.map(async (file, index) => ({
        id: crypto.randomUUID(),
        kind: "image" as const,
        name: file.name || `pasted-image-${index + 1}.png`,
        url: await readFileAsDataUrl(file),
      })),
    );

    setComposerAttachments((current) => [...current, ...attachments]);
  }, []);

  const handleRemoveAttachment = useCallback((attachmentId: string) => {
    setComposerAttachments((current) => current.filter((attachment) => attachment.id !== attachmentId));
  }, []);

  const toggleAdbMenu = useCallback(async () => {
    const next = activeFlyout === "adb" ? null : "adb";
    setActiveFlyout(next);
    if (next) {
      try {
        await refreshAdbState();
      } catch (error) {
        setStatus(describeError(error, "Unable to inspect ADB."));
      }
    }
  }, [activeFlyout, refreshAdbState]);

  const handleStartAdbServer = useCallback(async () => {
    setAdbBusy(true);
    try {
      const nextStatus = await ensureAdbServer();
      setStatus(nextStatus.running ? "ADB server started" : "ADB server unavailable");
      setActiveFlyout("adb");
    } catch (error) {
      setStatus(describeError(error, "Failed to start the ADB server."));
    } finally {
      setAdbBusy(false);
    }
  }, [ensureAdbServer]);

  const handleKillAdbServer = useCallback(async () => {
    setAdbBusy(true);
    try {
      const result = await api.killAdbServer();
      setAdbOutput(result);
      await refreshAdbState();
      setStatus(result.success ? "ADB server stopped" : "Failed to stop the ADB server.");
      setActiveFlyout("adb");
    } catch (error) {
      setStatus(describeError(error, "Failed to stop the ADB server."));
    } finally {
      setAdbBusy(false);
    }
  }, [refreshAdbState]);

  const handleRefreshAdb = useCallback(async () => {
    setAdbBusy(true);
    try {
      await refreshAdbState();
      setStatus("ADB state refreshed");
    } catch (error) {
      setStatus(describeError(error, "Failed to refresh ADB state."));
    } finally {
      setAdbBusy(false);
    }
  }, [refreshAdbState]);

  const handleRunAdbCommand = useCallback(async (presetId: AdbCommandPresetId) => {
    const preset = ADB_COMMAND_PRESETS.find((entry) => entry.id === presetId);
    if (!preset) return;
    if (preset.requiresDevice && !selectedDevice) {
      setStatus("Select a device before running this ADB command.");
      setActiveFlyout("adb");
      return;
    }

    const request: AdbCommandRequest = {
      command: preset.command,
      args: preset.args,
      deviceId: preset.requiresDevice ? selectedDevice : null,
    };

    setAdbBusy(true);
    try {
      const result = await api.runAdbCommand(request);
      setAdbOutput(result);
      setStatus(result.success ? `Ran ${preset.label}` : `ADB command failed: ${preset.label}`);
      setActiveFlyout("adb");
      if (preset.refreshAfterRun) {
        await refreshAdbState();
      }
    } catch (error) {
      setStatus(describeError(error, "Failed to run the ADB command."));
    } finally {
      setAdbBusy(false);
    }
  }, [refreshAdbState, selectedDevice]);

  const handleLaunchVirtualDevice = useCallback(async (avdName?: string) => {
    const targetDevice = avdName ?? selectedVirtualDevice;
    if (!targetDevice) {
      setStatus("Select an Android Virtual Device first.");
      setActiveFlyout("adb");
      return;
    }

    setAdbBusy(true);
    try {
      if (avdName) {
        setSelectedVirtualDevice(avdName);
      }
      const result = await api.launchVirtualDevice(targetDevice);
      setAdbOutput(result);
      setStatus(`Launching emulator ${targetDevice}`);
      setActiveFlyout("adb");
      await delay(1800);
      await refreshAdbState();
    } catch (error) {
      setStatus(describeError(error, "Failed to launch the Android emulator."));
    } finally {
      setAdbBusy(false);
    }
  }, [refreshAdbState, selectedVirtualDevice]);

  const handleSelectDevice = useCallback(
    (deviceId: string) => {
      setSelectedDevice(deviceId);
      setActiveFlyout("adb");
      const device = devices.find((entry) => entry.id === deviceId);
      if (device) {
        setStatus(`Selected ${formatDeviceLabel(device)}`);
      }
    },
    [devices],
  );

  const startMirror = useCallback(async (deviceId?: string) => {
    const targetDevice = deviceId ?? selectedDevice;
    if (!targetDevice) {
      setMirrorPaneOpen(true);
      setMirrorError("Select a connected device or launch an emulator to start the screen.");
      return;
    }

    setMirrorPaneOpen(true);
    setMirrorBusy(true);
    setMirrorError(null);
    revokeMirrorBlobUrl();
    setMirrorFrame(null);
    lastMirrorStreamAtRef.current = 0;
    try {
      await ensureAdbServer();
      const next = await api.startMirrorSession(targetDevice, mirrorBounds);
      const firstFrame = await api.mirrorFrame().catch(() => null);
      setMirrorSession(next);
      setMirrorFrame(firstFrame);
      setSelectedDevice(targetDevice);
      setStatus(`Mirroring ${targetDevice}`);
    } catch (error) {
      setMirrorSession(null);
      setMirrorFrame(null);
      setMirrorError(describeError(error, "Failed to start the device screen."));
    } finally {
      setMirrorBusy(false);
    }
  }, [ensureAdbServer, mirrorBounds, revokeMirrorBlobUrl, selectedDevice]);

  const openMirrorPane = useCallback(async () => {
    setMirrorPaneOpen(true);
    setMirrorError(null);
  }, []);

  useEffect(() => {
    if (!mirrorPaneOpen || mirrorSession || mirrorBusy || !selectedDevice || !mirrorBounds) {
      return;
    }

    void startMirror(selectedDevice);
  }, [mirrorBounds, mirrorBusy, mirrorPaneOpen, mirrorSession, selectedDevice, startMirror]);

  const closeMirrorPane = useCallback(async () => {
    setMirrorPaneOpen(false);
    setMirrorBusy(true);
    lastMirrorStreamAtRef.current = 0;
    try {
      await api.stopMirrorSession();
      setMirrorSession(null);
      revokeMirrorBlobUrl();
      setMirrorFrame(null);
      setMirrorError(null);
    } catch (error) {
      setMirrorError(describeError(error, "Failed to stop the device screen."));
    } finally {
      setMirrorBusy(false);
    }
  }, [revokeMirrorBlobUrl]);

  const stopMirror = useCallback(async () => {
    setMirrorBusy(true);
    lastMirrorStreamAtRef.current = 0;
    try {
      await api.stopMirrorSession();
      setMirrorSession(null);
      revokeMirrorBlobUrl();
      setMirrorFrame(null);
      setMirrorError(null);
      setStatus("Device screen stopped");
    } catch (error) {
      setMirrorError(describeError(error, "Failed to stop the device screen."));
    } finally {
      setMirrorBusy(false);
    }
  }, [revokeMirrorBlobUrl]);

  const sendMirrorTap = useCallback(async (x: number, y: number) => {
    if (!mirrorSession) return;
    try {
      if (inspectMode) {
        const widget = await api.inspectTap(mirrorSession.deviceId, Math.round(x), Math.round(y));
        setSelectedWidget(widget);
        setStatus(`Selected ${widget.widgetType}`);

        if (activeProject && widget.file) {
          const relative = normalizeWidgetPath(widget.file, activeProject.root);
          if (relative) {
            await openProjectFile(relative);
          }
        }
        return;
      }

      await api.sendMirrorTap({ deviceId: mirrorSession.deviceId, x: Math.round(x), y: Math.round(y) });
    } catch (error) {
      setMirrorError(describeError(error, "Failed to send tap to the device."));
    }
  }, [activeProject, inspectMode, mirrorSession, openProjectFile]);

  const sendMirrorSwipe = useCallback(async (fromX: number, fromY: number, toX: number, toY: number) => {
    if (!mirrorSession) return;
    try {
      await api.sendMirrorSwipe({
        deviceId: mirrorSession.deviceId,
        fromX: Math.round(fromX),
        fromY: Math.round(fromY),
        toX: Math.round(toX),
        toY: Math.round(toY),
        durationMs: 220,
      });
    } catch (error) {
      setMirrorError(describeError(error, "Failed to send swipe to the device."));
    }
  }, [mirrorSession]);

  const sendMirrorNav = useCallback(async (action: MirrorNavRequest["action"]) => {
    if (!mirrorSession) return;
    try {
      await api.sendMirrorNav({ deviceId: mirrorSession.deviceId, action });
    } catch (error) {
      setMirrorError(describeError(error, "Failed to send navigation to the device."));
    }
  }, [mirrorSession]);

  const takeMirrorScreenshot = useCallback(async () => {
    if (!mirrorSession) return;
    try {
      const screenshot = await api.takeMirrorScreenshot({ deviceId: mirrorSession.deviceId });
      setMirrorError(null);
      setStatus(`Screenshot saved to ${screenshot.path}`);
    } catch (error) {
      setMirrorError(describeError(error, "Failed to take a screenshot."));
    }
  }, [mirrorSession]);

  const handleMinimizeWindow = useCallback(() => {
    void getCurrentWindow().minimize();
  }, []);

  const handleStartWindowDrag = useCallback((event: React.MouseEvent<HTMLElement>) => {
    if (event.button !== 0) return;
    if (event.target !== event.currentTarget) return;
    event.preventDefault();
    void getCurrentWindow().startDragging();
  }, []);

  const handleToggleMaximizeWindow = useCallback(() => {
    void getCurrentWindow().toggleMaximize();
  }, []);

  const handleCloseWindow = useCallback(() => {
    void getCurrentWindow().close();
  }, []);

  useEffect(() => {
    const handlePointerMove = (event: PointerEvent) => {
      const resizeState = resizeStateRef.current;
      if (!resizeState) return;
      if (resizeState.pane === "sidebar") {
        const delta = event.clientX - resizeState.pointerX;
        setSidebarWidth(clamp(resizeState.startWidth + delta, SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_MAX_WIDTH));
      } else if (resizeState.pane === "editor") {
        const delta = resizeState.pointerX - event.clientX;
        setEditorPaneWidth(clamp(resizeState.startWidth + delta, EDITOR_PANE_MIN_WIDTH, EDITOR_PANE_MAX_WIDTH));
      } else {
        const delta = resizeState.pointerX - event.clientX;
        setDevicePaneWidth(clamp(resizeState.startWidth + delta, 280, 520));
      }
    };

    const handlePointerUp = () => {
      if (resizeStateRef.current?.pane === "sidebar") {
        setSidebarWidth((current) => snapSidebarWidth(current));
      }
      resizeStateRef.current = null;
      document.body.classList.remove("is-resizing-pane");
    };

    window.addEventListener("pointermove", handlePointerMove);
    window.addEventListener("pointerup", handlePointerUp);
    return () => {
      window.removeEventListener("pointermove", handlePointerMove);
      window.removeEventListener("pointerup", handlePointerUp);
      document.body.classList.remove("is-resizing-pane");
    };
  }, []);

  const startPaneResize = useCallback(
    (pane: "sidebar" | "editor" | "device") => (event: React.PointerEvent<HTMLDivElement>) => {
      if (event.button !== 0) return;
      resizeStateRef.current = {
        pane,
        pointerX: event.clientX,
        startWidth:
          pane === "sidebar" ? sidebarWidth : pane === "editor" ? editorPaneWidth : devicePaneWidth,
      };
      document.body.classList.add("is-resizing-pane");
      event.preventDefault();
    },
    [devicePaneWidth, editorPaneWidth, sidebarWidth],
  );

  const toggleSidebarCollapse = useCallback(() => {
    setSidebarWidth((current) => (current <= SIDEBAR_SNAP_THRESHOLD ? SIDEBAR_EXPANDED_WIDTH : SIDEBAR_COLLAPSED_WIDTH));
  }, []);

  const filteredProjects = useMemo(() => {
    const projects = workspace?.projects ?? [];
    const query = sidebarQuery.trim().toLowerCase();
    if (!query || query.startsWith("/")) {
      return projects;
    }

    return projects
      .map((entry) => {
        const matchingThreads = entry.threads.filter((thread) =>
          [thread.title, thread.summary ?? "", thread.model ?? ""].some((value) =>
            value.toLowerCase().includes(query),
          ),
        );
        const projectMatches = [entry.project.name, entry.project.root].some((value) =>
          value.toLowerCase().includes(query),
        );
        return projectMatches || matchingThreads.length > 0
          ? {
              project: entry.project,
              threads: projectMatches ? entry.threads : matchingThreads,
            }
          : null;
      })
      .filter((entry): entry is NonNullable<typeof entry> => entry !== null);
  }, [sidebarQuery, workspace?.projects]);

  const pendingRequests = events.filter((event) => event.kind === "request" && event.requestId && event.method);
  const handleResolveRequest = useCallback(
    async (event: CodexEvent, accept: boolean) => {
      if (!event.requestId || !event.method) {
        return;
      }
      try {
        await api.resolveCodexRequest(event.requestId, event.method, accept);
        setEvents((current) =>
          current.filter(
            (entry) => !(entry.requestId === event.requestId && entry.method === event.method && entry.kind === "request"),
          ),
        );
      } catch (error) {
        setStatus(describeError(error, `Failed to ${accept ? "approve" : "cancel"} the request.`));
      }
    },
    [],
  );
  const sourcePreview = useMemo(
    () => buildSourcePreview(sourceText, selectedWidget?.line ?? null),
    [selectedWidget?.line, sourceText],
  );
  const selectedWidgetKey = useMemo(
    () =>
      selectedWidget
        ? [
            selectedWidget.widgetType,
            selectedWidget.file ?? "",
            selectedWidget.line ?? "",
            selectedWidget.column ?? "",
            selectedWidget.parentPath.join(">"),
          ].join("|")
        : null,
    [selectedWidget],
  );
  const runButtonTitle = useMemo(
    () =>
      [
        activeProject ? `Project: ${activeProject.name}` : "No project selected",
        runBusy ? "Launch status: starting" : runtime.running ? "Launch status: running" : "Launch status: idle",
        selectedDevice ? `Target: ${selectedDevice}` : "Target: auto-select",
        runtime.pid ? `Process ID: ${runtime.pid}` : "Process ID: unavailable",
        runtime.vmServiceUri ? "VM service: connected" : "VM service: not available",
      ].join("\n"),
    [activeProject, runBusy, runtime.pid, runtime.running, runtime.vmServiceUri, selectedDevice],
  );

  const settingsModelInfo = useMemo(
    () => resolveModelInfo(availableModels, appSettings.defaultModel) ?? selectedModelInfo,
    [appSettings.defaultModel, availableModels, selectedModelInfo],
  );

  const settingsEfforts = useMemo(
    () => settingsModelInfo?.supportedReasoningEfforts.map((entry) => entry.reasoningEffort) ?? [],
    [settingsModelInfo],
  );

  const handleThemeChange = useCallback(
    (themeMode: ThemeMode) => {
      updateAppSettings((current) => ({ ...current, themeMode }));
    },
    [updateAppSettings],
  );

  const handleDefaultModelChange = useCallback(
    (defaultModel: string) => {
      const nextModelInfo = resolveModelInfo(availableModels, defaultModel);
      const nextSettings = {
        ...appSettings,
        defaultModel: nextModelInfo?.model ?? defaultModel,
        defaultReasoningEffort: resolveReasoningEffort(nextModelInfo, appSettings.defaultReasoningEffort),
      };
      updateAppSettings(() => nextSettings);
      applyDefaultComposerPreferences(availableModels, nextSettings);
    },
    [appSettings, applyDefaultComposerPreferences, availableModels, updateAppSettings],
  );

  const handleDefaultReasoningEffortChange = useCallback(
    (defaultReasoningEffort: CodexReasoningEffort) => {
      const nextSettings = { ...appSettings, defaultReasoningEffort };
      updateAppSettings(() => nextSettings);
      applyDefaultComposerPreferences(availableModels, nextSettings);
    },
    [appSettings, applyDefaultComposerPreferences, availableModels, updateAppSettings],
  );

  const handleDefaultIdeContextChange = useCallback(
    (defaultIncludeIdeContext: boolean) => {
      const nextSettings = { ...appSettings, defaultIncludeIdeContext };
      updateAppSettings(() => nextSettings);
      applyDefaultComposerPreferences(availableModels, nextSettings);
    },
    [appSettings, applyDefaultComposerPreferences, availableModels, updateAppSettings],
  );

  const handleDefaultPlanModeChange = useCallback(
    (defaultPlanMode: boolean) => {
      const nextSettings = { ...appSettings, defaultPlanMode };
      updateAppSettings(() => nextSettings);
      applyDefaultComposerPreferences(availableModels, nextSettings);
    },
    [appSettings, applyDefaultComposerPreferences, availableModels, updateAppSettings],
  );

  const handleCodexSandboxModeChange = useCallback(
    (codexSandboxMode: CodexSandboxMode) => {
      updateAppSettings((current) => ({ ...current, codexSandboxMode }));
    },
    [updateAppSettings],
  );

  const openSettingsScreen = useCallback(() => {
    setActiveFlyout(null);
    setActiveScreen("settings");
    setStatus("Settings");
  }, []);

  return (
    <main className="butter-shell">
      <MenuBar
        adbBusy={adbBusy}
        adbServer={adbServer}
        activeFlyout={activeFlyout}
        activeScreen={activeScreen}
        activeProject={activeProject}
        devices={devices}
        selectedDevice={selectedDevice}
        virtualDevices={virtualDevices}
        selectedVirtualDevice={selectedVirtualDevice}
        adbOutput={adbOutput}
        gitBusy={gitBusy}
        gitOverview={gitOverview}
        gitOutput={gitOutput}
        appSettings={appSettings}
        availableModels={availableModels}
        availableEfforts={settingsEfforts}
        onToggleAdbMenu={() => void toggleAdbMenu()}
        onToggleGitMenu={() => setActiveFlyout((current) => (current === "git" ? null : "git"))}
        onOpenSettings={openSettingsScreen}
        onThemeChange={handleThemeChange}
        onDefaultModelChange={handleDefaultModelChange}
        onDefaultReasoningEffortChange={handleDefaultReasoningEffortChange}
        onDefaultIdeContextChange={handleDefaultIdeContextChange}
        onDefaultPlanModeChange={handleDefaultPlanModeChange}
        onStartAdbServer={() => void handleStartAdbServer()}
        onKillAdbServer={() => void handleKillAdbServer()}
        onRefreshAdb={() => void handleRefreshAdb()}
        onRunAdbCommand={(presetId) => void handleRunAdbCommand(presetId)}
        onRefreshGit={() => void handleRefreshGit()}
        onGitInit={() => void handleGitInit()}
        onGitCommit={() => void handleGitCommit()}
        onGitPush={() => void handleGitPush()}
        onGithubPublishPrivate={() => void handleGithubPublish(true)}
        onGithubPublishPublic={() => void handleGithubPublish(false)}
        onSelectDevice={handleSelectDevice}
        onSelectVirtualDevice={setSelectedVirtualDevice}
        onLaunchVirtualDevice={(avdName) => void handleLaunchVirtualDevice(avdName)}
        onStartWindowDrag={handleStartWindowDrag}
        onMinimizeWindow={handleMinimizeWindow}
        onToggleMaximizeWindow={handleToggleMaximizeWindow}
        onCloseWindow={handleCloseWindow}
      />

      <div className="workspace-shell">
        <WorkspaceSidebar
          width={sidebarWidth}
          collapsed={sidebarCollapsed}
          settingsOpen={activeScreen === "settings"}
          projects={filteredProjects}
          activeProjectId={activeProject?.id ?? null}
          activeThreadId={activeThread?.id ?? null}
          query={sidebarQuery}
          setQuery={setSidebarQuery}
          onSubmitQuery={() => void submitSidebarQuery()}
          onCreateProject={() => void createProjectFromSidebar()}
          onSelectProject={(projectId) => void selectProject(projectId)}
          onCreateThread={(project) => void startThread(project)}
          onResumeThread={(thread) => void handleResumeThread(thread)}
          onRefresh={() => void handleSidebarRefresh()}
          onToggleCollapse={toggleSidebarCollapse}
          onToggleSettings={openSettingsScreen}
          onOpenProjectMenu={(event, project) => openSidebarContextMenu(event, { kind: "project", project })}
          onOpenThreadMenu={(event, thread) => openSidebarContextMenu(event, { kind: "thread", thread })}
        />

        <div className="pane-resizer" onPointerDown={startPaneResize("sidebar")} role="separator" aria-orientation="vertical" />

        <section className="thread-shell">
          <ThreadHeader
            activeScreen={activeScreen}
            activeProject={activeProject}
            activeThread={activeThread}
            status={status}
            inspectMode={inspectMode}
            screenOpen={mirrorPaneOpen}
            screenActive={Boolean(mirrorSession)}
            runBusy={runBusy}
            runtimeRunning={runtime.running}
            runButtonTitle={runButtonTitle}
            onStartFlutter={() => void startFlutter()}
            onHotReload={() => void hotReload()}
            onToggleInspect={() => void toggleInspect()}
            onToggleScreen={() => void openMirrorPane()}
          />

          <div className="thread-workspace">
            <div className="thread-main-pane">
              {activeScreen === "settings" ? (
                <SettingsScreen
                  settings={appSettings}
                  availableModels={availableModels}
                  availableEfforts={settingsEfforts}
                  onThemeChange={handleThemeChange}
                  onDefaultModelChange={handleDefaultModelChange}
                  onDefaultReasoningEffortChange={handleDefaultReasoningEffortChange}
                  onDefaultIdeContextChange={handleDefaultIdeContextChange}
                  onDefaultPlanModeChange={handleDefaultPlanModeChange}
                  onCodexSandboxModeChange={handleCodexSandboxModeChange}
                />
              ) : activeScreen === "project" ? (
                <ProjectScreen
                  activeProject={activeProject}
                  busy={threadScreenBusy}
                  onStartThread={() => void startThread()}
                />
              ) : !activeThread ? (
                <EmptyThreadState
                  activeProject={activeProject}
                  busy={threadScreenBusy}
                  onStartThread={() => void startThread()}
                />
              ) : (
                <ThreadCanvas
                  messages={messages}
                  liveAssistantText={liveAssistantText}
                  pendingRequests={pendingRequests}
                  selectedWidget={selectedWidget}
                  openFile={openFile}
                  sourcePreview={sourcePreview}
                  runtime={runtime}
                  project={activeProject}
                  session={chatSession}
                  prompt={prompt}
                  setPrompt={setPrompt}
                  turnInProgress={turnState !== "idle"}
                  includeIdeContext={includeIdeContext}
                  includeCurrentWidget={includeCurrentWidget}
                  planModeEnabled={planModeEnabled}
                  reasoningEffort={reasoningEffort}
                  attachments={composerAttachments}
                  selectedModel={selectedModel}
                  availableModels={availableModels}
                  availableEfforts={availableEfforts}
                  gitOverview={gitOverview}
                  gitBusy={gitBusy}
                  onSend={() => void sendTurn()}
                  onInterrupt={() => void interruptTurn()}
                  onToggleIdeContext={() => setIncludeIdeContext((current) => !current)}
                  onToggleCurrentWidget={() => setIncludeCurrentWidget((current) => !current)}
                  onTogglePlanMode={() => setPlanModeEnabled((current) => !current)}
                  onSetModel={setSelectedModel}
                  onSetReasoningEffort={setReasoningEffort}
                  onAttachFiles={(value) => void handleAttachFiles(value)}
                  onAttachImages={(value) => void handleAttachImages(value)}
                  onPasteAttachments={(event) => void handlePasteAttachments(event)}
                  onRemoveAttachment={handleRemoveAttachment}
                  onResolve={(event, accept) => void handleResolveRequest(event, accept)}
                  onSelectBranch={(branch) => void handleSwitchGitBranch(branch)}
                  onRefreshGit={() => void handleRefreshGit()}
                />
              )}
            </div>

            {activeScreen !== "settings" ? (
              <>
                <div className="pane-resizer" onPointerDown={startPaneResize("editor")} role="separator" aria-orientation="vertical" />
                <ProjectEditorPane
                  width={editorPaneWidth}
                  themeMode={appSettings.themeMode}
                  project={activeProject}
                  files={files}
                  openFile={openFile}
                  sourceText={sourceText}
                  selectedWidget={selectedWidget}
                  selectedWidgetKey={selectedWidgetKey}
                  dirty={editorDirty}
                  saving={editorSaving}
                  onOpenFile={(path) => void openProjectFile(path)}
                  onChangeSource={(value) => {
                    setSourceText(value);
                    setEditorDirty(true);
                  }}
                  onSave={() => void saveOpenFile()}
                />
              </>
            ) : null}
          </div>
        </section>

        {mirrorPaneOpen ? (
          <>
            <div className="pane-resizer" onPointerDown={startPaneResize("device")} role="separator" aria-orientation="vertical" />
            <DeviceMirrorPane
              width={devicePaneWidth}
            devices={devices}
            virtualDevices={virtualDevices}
            selectedDevice={selectedDevice}
            selectedVirtualDevice={selectedVirtualDevice}
            session={mirrorSession}
            frame={mirrorFrame}
            busy={mirrorBusy}
            error={mirrorError}
            onClose={() => void closeMirrorPane()}
            onRefresh={() => void refreshAdbState()}
            onStart={(deviceId) => void startMirror(deviceId)}
            onStop={() => void stopMirror()}
            onSelectDevice={handleSelectDevice}
            onSelectVirtualDevice={setSelectedVirtualDevice}
            onLaunchVirtualDevice={(avdName) => void handleLaunchVirtualDevice(avdName)}
            onBoundsChange={setMirrorBounds}
            onTap={(x, y) => void sendMirrorTap(x, y)}
            onSwipe={(fromX, fromY, toX, toY) => void sendMirrorSwipe(fromX, fromY, toX, toY)}
            onNav={(action) => void sendMirrorNav(action)}
            onScreenshot={() => void takeMirrorScreenshot()}
            />
          </>
        ) : null}
      </div>

      {sidebarContextMenu ? (
        <SidebarContextMenuPopover
          menuRef={sidebarContextMenuRef}
          menu={sidebarContextMenu}
          onRenameProject={(project) => void handleRenameProject(project)}
          onDeleteProject={(project) => void handleDeleteProject(project)}
          onRenameThread={(thread) => void handleRenameThreadAction(thread)}
          onDeleteThread={(thread) => void handleDeleteThreadAction(thread)}
        />
      ) : null}
    </main>
  );
}

function MenuBar(props: {
  adbBusy: boolean;
  adbServer: AdbServerStatus | null;
  activeFlyout: ActiveFlyout;
  activeScreen: ActiveScreen;
  activeProject: SavedProject | null;
  devices: AndroidDevice[];
  selectedDevice: string;
  virtualDevices: AndroidVirtualDevice[];
  selectedVirtualDevice: string;
  adbOutput: CommandOutput | null;
  gitBusy: boolean;
  gitOverview: GitOverview | null;
  gitOutput: CommandOutput | null;
  appSettings: AppSettings;
  availableModels: CodexModelInfo[];
  availableEfforts: CodexReasoningEffort[];
  onToggleAdbMenu: () => void;
  onToggleGitMenu: () => void;
  onOpenSettings: () => void;
  onThemeChange: (value: ThemeMode) => void;
  onDefaultModelChange: (value: string) => void;
  onDefaultReasoningEffortChange: (value: CodexReasoningEffort) => void;
  onDefaultIdeContextChange: (value: boolean) => void;
  onDefaultPlanModeChange: (value: boolean) => void;
  onStartAdbServer: () => void;
  onKillAdbServer: () => void;
  onRefreshAdb: () => void;
  onRunAdbCommand: (presetId: AdbCommandPresetId) => void;
  onRefreshGit: () => void;
  onGitInit: () => void;
  onGitCommit: () => void;
  onGitPush: () => void;
  onGithubPublishPrivate: () => void;
  onGithubPublishPublic: () => void;
  onSelectDevice: (deviceId: string) => void;
  onSelectVirtualDevice: (value: string) => void;
  onLaunchVirtualDevice: (avdName?: string) => void;
  onStartWindowDrag: (event: React.MouseEvent<HTMLElement>) => void;
  onMinimizeWindow: () => void;
  onToggleMaximizeWindow: () => void;
  onCloseWindow: () => void;
}) {
  const [submenu, setSubmenu] = useState<"devices" | "emulators" | "output" | null>(null);
  const [submenuTop, setSubmenuTop] = useState(0);
  const flyoutRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (props.activeFlyout !== "adb") {
      setSubmenu(null);
    }
  }, [props.activeFlyout]);

  const openSubmenu = useCallback(
    (next: "devices" | "emulators" | "output", event: React.MouseEvent<HTMLDivElement>) => {
      const flyoutRect = flyoutRef.current?.getBoundingClientRect();
      const rowRect = event.currentTarget.getBoundingClientRect();
      setSubmenuTop(Math.max(0, rowRect.top - (flyoutRect?.top ?? 0) - 3));
      setSubmenu(next);
    },
    [],
  );

  return (
    <header className="menu-bar">
      <div
        className="menu-bar-drag-surface"
        data-tauri-drag-region
        onMouseDown={props.onStartWindowDrag}
      />
      <div className="menu-bar-leading">
        <nav className="menu-bar-nav">
          {["File", "Edit", "Selection", "View", "Go", "Run", "Terminal"].map((item) => (
            <button key={item} className="menu-text-button">
              {item}
            </button>
          ))}
          <button
            className={props.activeFlyout === "adb" ? "menu-text-button active" : "menu-text-button"}
            onClick={props.onToggleAdbMenu}
          >
            ADB
          </button>
          <button
            className={props.activeFlyout === "git" ? "menu-text-button active" : "menu-text-button"}
            onClick={props.onToggleGitMenu}
          >
            Git
          </button>
        </nav>
      </div>

      <div className="menu-bar-spacer" />

      <div className="menu-bar-tools">
        <button
          className={props.activeScreen === "settings" ? "menu-icon-button active" : "menu-icon-button"}
          onClick={props.onOpenSettings}
          title="App settings"
        >
          <Settings2 size={14} />
        </button>
      </div>

      <div className="window-controls">
        <button className="window-control-button" onClick={props.onMinimizeWindow} title="Minimize">
          <Minus size={14} />
        </button>
        <button className="window-control-button" onClick={props.onToggleMaximizeWindow} title="Maximize">
          <Square size={12} />
        </button>
        <button className="window-control-button danger" onClick={props.onCloseWindow} title="Close">
          <X size={14} />
        </button>
      </div>

      {props.activeFlyout === "adb" ? (
        <ActionFlyout align="menu" flyoutRef={flyoutRef}>
          <div className="adb-menu-status">
            <span>ADB Server</span>
            <span className="adb-menu-shortcut">{props.adbServer?.running ? "Running" : "Stopped"}</span>
          </div>
          {props.adbServer?.error ? <div className="adb-menu-note error">{props.adbServer.error}</div> : null}

          <div className="adb-menu-section">
            <button className="adb-menu-row" disabled={props.adbBusy} onClick={props.onStartAdbServer}>
              <span>Start ADB Server</span>
              <span className="adb-menu-shortcut">{props.adbServer?.version ?? ""}</span>
            </button>
            <button className="adb-menu-row" disabled={props.adbBusy} onClick={props.onKillAdbServer}>
              <span>Kill ADB Server</span>
            </button>
            <button className="adb-menu-row" disabled={props.adbBusy} onClick={props.onRefreshAdb}>
              <span>Refresh ADB State</span>
            </button>
          </div>

          <div className="adb-menu-section">
            <div
              className="adb-menu-submenu-wrap"
              onMouseEnter={(event) => openSubmenu("devices", event)}
            >
              <button className="adb-menu-row submenu-trigger">
                <span>Connected Devices</span>
                <span className="adb-menu-shortcut">{">"}</span>
              </button>
            </div>
            <div
              className="adb-menu-submenu-wrap"
              onMouseEnter={(event) => openSubmenu("emulators", event)}
            >
              <button className="adb-menu-row submenu-trigger">
                <span>Android SDK Emulators</span>
                <span className="adb-menu-shortcut">{">"}</span>
              </button>
            </div>
          </div>

          <div className="adb-menu-section">
            {ADB_COMMAND_PRESETS.map((preset) => (
              <button
                key={preset.id}
                className="adb-menu-row"
                disabled={props.adbBusy}
                onClick={() => props.onRunAdbCommand(preset.id)}
              >
                <span>{preset.label}</span>
              </button>
            ))}
          </div>

          <div className="adb-menu-section">
            <div
              className="adb-menu-submenu-wrap"
              onMouseEnter={(event) => openSubmenu("output", event)}
            >
              <button className="adb-menu-row submenu-trigger">
                <span>Last Output</span>
                <span className="adb-menu-shortcut">{">"}</span>
              </button>
            </div>
          </div>

          {submenu ? (
            <div
              className={submenu === "output" ? "adb-submenu-overlay adb-submenu-output" : "adb-submenu-overlay"}
              style={{ top: submenuTop }}
              onMouseLeave={() => setSubmenu(null)}
            >
              {submenu === "devices" ? (
                props.devices.length > 0 ? (
                  props.devices.map((device) => (
                    <button
                      key={device.id}
                      className={props.selectedDevice === device.id ? "adb-menu-row active" : "adb-menu-row"}
                      onClick={() => props.onSelectDevice(device.id)}
                    >
                      <span>{device.model ?? device.product ?? device.id}</span>
                      <span className="adb-menu-shortcut">{device.id}</span>
                    </button>
                  ))
                ) : (
                  <div className="adb-menu-note">No connected devices.</div>
                )
              ) : null}
              {submenu === "emulators" ? (
                props.virtualDevices.length > 0 ? (
                  props.virtualDevices.map((device) => (
                    <button
                      key={device.name}
                      className={props.selectedVirtualDevice === device.name ? "adb-menu-row active" : "adb-menu-row"}
                      disabled={props.adbBusy}
                      onClick={() => {
                        props.onSelectVirtualDevice(device.name);
                        props.onLaunchVirtualDevice(device.name);
                      }}
                    >
                      <span>{device.name}</span>
                      <span className="adb-menu-shortcut">
                        {device.running ? `Running${device.deviceId ? ` · ${device.deviceId}` : ""}` : "Launch"}
                      </span>
                    </button>
                  ))
                ) : (
                  <div className="adb-menu-note">No Android SDK emulators found.</div>
                )
              ) : null}
              {submenu === "output" ? (
                props.adbOutput ? (
                  <>
                    <div className="adb-menu-note">{props.adbOutput.commandLine}</div>
                    <pre className="adb-menu-output">
                      {props.adbOutput.stdout || props.adbOutput.stderr || "Command completed with no output."}
                    </pre>
                  </>
                ) : (
                  <div className="adb-menu-note">Run an ADB action to inspect its output.</div>
                )
              ) : null}
            </div>
          ) : null}
        </ActionFlyout>
      ) : null}

      {props.activeFlyout === "git" ? (
        <ActionFlyout align="menu" flyoutRef={flyoutRef}>
          <div className="adb-menu-status">
            <span>Git</span>
            <span className="adb-menu-shortcut">
              {props.gitOverview?.isRepo ? props.gitOverview.currentBranch ?? "detached" : "Not initialized"}
            </span>
          </div>
          {!props.activeProject ? (
            <div className="adb-menu-note">Select a project to use Git.</div>
          ) : null}
          {props.activeProject && props.gitOverview && !props.gitOverview.gitAvailable ? (
            <div className="adb-menu-note error">`git` is not available on this system.</div>
          ) : null}

          <div className="adb-menu-section">
            <button className="adb-menu-row" disabled={props.gitBusy || !props.activeProject} onClick={props.onRefreshGit}>
              <span>Refresh Git State</span>
            </button>
            <button className="adb-menu-row" disabled={props.gitBusy || !props.activeProject} onClick={props.onGitInit}>
              <span>Initialize Repository</span>
            </button>
            <button
              className="adb-menu-row"
              disabled={props.gitBusy || !props.activeProject || !props.gitOverview?.isRepo}
              onClick={props.onGitCommit}
            >
              <span>Commit All Changes</span>
            </button>
            <button
              className="adb-menu-row"
              disabled={props.gitBusy || !props.activeProject || !props.gitOverview?.isRepo}
              onClick={props.onGitPush}
            >
              <span>Push Current Branch</span>
            </button>
          </div>

          <div className="adb-menu-section">
            <button
              className="adb-menu-row"
              disabled={props.gitBusy || !props.activeProject || !props.gitOverview?.isRepo}
              onClick={props.onGithubPublishPrivate}
            >
              <span>Publish to GitHub</span>
              <span className="adb-menu-shortcut">Private</span>
            </button>
            <button
              className="adb-menu-row"
              disabled={props.gitBusy || !props.activeProject || !props.gitOverview?.isRepo}
              onClick={props.onGithubPublishPublic}
            >
              <span>Publish to GitHub</span>
              <span className="adb-menu-shortcut">Public</span>
            </button>
          </div>

          {props.gitOutput ? (
            <div className="adb-menu-section">
              <div className="adb-menu-note">{props.gitOutput.commandLine}</div>
              <pre className="adb-menu-output">
                {props.gitOutput.stdout || props.gitOutput.stderr || "Command completed with no output."}
              </pre>
            </div>
          ) : null}
        </ActionFlyout>
      ) : null}

    </header>
  );
}

function ActionFlyout(props: {
  title?: string;
  children: ReactNode;
  align?: "left" | "right" | "menu";
  flyoutRef?: React.RefObject<HTMLDivElement | null>;
}) {
  return (
    <div
      ref={props.flyoutRef}
      className={
        props.align === "right"
          ? "activity-flyout align-right"
          : props.align === "menu"
            ? "activity-flyout align-menu"
            : "activity-flyout"
      }
    >
      {props.title ? <div className="activity-flyout-title">{props.title}</div> : null}
      <div className="activity-flyout-body">{props.children}</div>
    </div>
  );
}

function WorkspaceSidebar(props: {
  width: number;
  collapsed: boolean;
  settingsOpen: boolean;
  projects: WorkspaceSnapshot["projects"];
  activeProjectId: string | null;
  activeThreadId: string | null;
  query: string;
  setQuery: (value: string) => void;
  onSubmitQuery: () => void;
  onCreateProject: () => void;
  onSelectProject: (projectId: string) => void;
  onCreateThread: (project: SavedProject) => void;
  onResumeThread: (thread: SavedCodexThread) => void;
  onRefresh: () => void;
  onToggleCollapse: () => void;
  onToggleSettings: () => void;
  onOpenProjectMenu: (event: React.MouseEvent, project: SavedProject) => void;
  onOpenThreadMenu: (event: React.MouseEvent, thread: SavedCodexThread) => void;
}) {
  return (
    <aside
      className={props.collapsed ? "workspace-sidebar collapsed" : "workspace-sidebar"}
      style={{ width: props.width, flexBasis: props.width }}
    >
      <div className="workspace-sidebar-panel-header drag-region">
        {!props.collapsed ? <span className="workspace-sidebar-panel-title">Explorer</span> : null}
        <button
          className={props.collapsed ? "sidebar-icon-button sidebar-collapse-button collapsed" : "sidebar-icon-button sidebar-collapse-button"}
          onClick={props.onToggleCollapse}
          title={props.collapsed ? "Expand explorer" : "Collapse explorer"}
          aria-label={props.collapsed ? "Expand explorer" : "Collapse explorer"}
        >
          <ArrowLeft size={13} />
        </button>
      </div>

      {!props.collapsed ? (
        <div className="workspace-sidebar-search">
          <div className="sidebar-search-box">
            <Search size={14} />
            <input
              value={props.query}
              onChange={(event) => props.setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  props.onSubmitQuery();
                }
              }}
              placeholder="Search or paste /path/to/project"
            />
          </div>
        </div>
      ) : null}

      <div className="workspace-sidebar-section">
        <div className="workspace-sidebar-section-header">
          {!props.collapsed ? <span>Projects</span> : null}
          <div className="workspace-sidebar-actions">
            <button className="sidebar-icon-button" onClick={props.onRefresh} title="Refresh workspace">
              <RefreshCcw size={13} />
            </button>
            <button className="sidebar-icon-button" onClick={props.onCreateProject} title="Add project">
              <Plus size={13} />
            </button>
          </div>
        </div>

        <div className="workspace-project-list">
          {props.projects.length > 0 ? (
            props.projects.map((entry) => (
              <div key={entry.project.id} className="workspace-project-group">
                <div
                  className="project-row-shell"
                  onContextMenu={(event) => props.onOpenProjectMenu(event, entry.project)}
                >
                  <button
                    className={
                      props.activeProjectId === entry.project.id && props.activeThreadId === null
                        ? "project-row active"
                        : "project-row"
                    }
                    onClick={() => props.onSelectProject(entry.project.id)}
                    title={entry.project.name}
                  >
                    <div className="project-row-leading">
                      {!props.collapsed ? <ChevronDown size={12} /> : null}
                      <FolderOpen size={13} />
                      {!props.collapsed ? <span className="truncate">{entry.project.name}</span> : null}
                    </div>
                  </button>
                  {!props.collapsed ? (
                    <button
                      className="project-row-hover-action"
                      onClick={(event) => {
                        event.stopPropagation();
                        props.onCreateThread(entry.project);
                      }}
                      title={`Create thread in ${entry.project.name}`}
                    >
                      <MessageSquarePlus size={13} />
                    </button>
                  ) : null}
                </div>

                <div className="thread-list">
                  {entry.threads.length > 0 ? (
                    entry.threads.map((thread) => (
                      <button
                        key={thread.id}
                        className={props.activeThreadId === thread.id ? "thread-list-row active" : "thread-list-row"}
                        onClick={() => props.onResumeThread(thread)}
                        onContextMenu={(event) => props.onOpenThreadMenu(event, thread)}
                        title={thread.title}
                      >
                        <div className="thread-list-row-text">
                          <span className="truncate">
                            {props.collapsed ? <MessageSquare size={13} /> : thread.title}
                          </span>
                          {!props.collapsed ? <span className="thread-row-age">{formatRelativeTime(thread.updatedAtMs)}</span> : null}
                        </div>
                      </button>
                    ))
                  ) : (
                    <div className="thread-list-empty">{props.collapsed ? "..." : "No threads yet"}</div>
                  )}
                </div>
              </div>
            ))
          ) : (
            <div className="sidebar-empty-copy">Paste an absolute project path to start building a Butter workspace.</div>
          )}
        </div>
      </div>

      <div className="workspace-sidebar-footer">
        <button
          className={props.settingsOpen ? "workspace-sidebar-footer-button active" : "workspace-sidebar-footer-button"}
          onClick={props.onToggleSettings}
          title="App settings"
          aria-label="App settings"
        >
          <Settings2 size={14} />
          {!props.collapsed ? <span>Settings</span> : null}
        </button>
      </div>
    </aside>
  );
}

function SettingsPanel(props: {
  settings: AppSettings;
  availableModels: CodexModelInfo[];
  availableEfforts: CodexReasoningEffort[];
  onThemeChange: (value: ThemeMode) => void;
  onDefaultModelChange: (value: string) => void;
  onDefaultReasoningEffortChange: (value: CodexReasoningEffort) => void;
  onDefaultIdeContextChange: (value: boolean) => void;
  onDefaultPlanModeChange: (value: boolean) => void;
  onCodexSandboxModeChange: (value: CodexSandboxMode) => void;
}) {
  return (
    <div className="settings-panel">
      <div className="settings-panel-header">
        <span>Settings</span>
        <span className="settings-panel-note">Defaults persist across app launches.</span>
      </div>

      <div className="settings-section">
        <div className="settings-section-label">Theme</div>
        <div className="settings-theme-toggle">
          <button
            className={props.settings.themeMode === "dark" ? "settings-segment active" : "settings-segment"}
            onClick={() => props.onThemeChange("dark")}
          >
            <Moon size={13} />
            <span>Dark</span>
          </button>
          <button
            className={props.settings.themeMode === "light" ? "settings-segment active" : "settings-segment"}
            onClick={() => props.onThemeChange("light")}
          >
            <Sun size={13} />
            <span>Light</span>
          </button>
        </div>
      </div>

      <div className="settings-section">
        <label className="settings-section-label" htmlFor="default-model">
          Default model
        </label>
        <select
          id="default-model"
          className="settings-select"
          value={props.settings.defaultModel}
          onChange={(event) => props.onDefaultModelChange(event.target.value)}
        >
          {props.availableModels.map((model) => (
            <option key={model.id} value={model.model}>
              {model.displayName}
            </option>
          ))}
        </select>
      </div>

      <div className="settings-section">
        <label className="settings-section-label" htmlFor="default-effort">
          Default reasoning
        </label>
        <select
          id="default-effort"
          className="settings-select"
          value={props.settings.defaultReasoningEffort}
          onChange={(event) =>
            props.onDefaultReasoningEffortChange(event.target.value as CodexReasoningEffort)
          }
        >
          {props.availableEfforts.map((effort) => (
            <option key={effort} value={effort}>
              {capitalizeEffort(effort)}
            </option>
          ))}
        </select>
      </div>

      <div className="settings-section">
        <label className="settings-section-label" htmlFor="codex-sandbox-mode">
          Codex permissions
        </label>
        <select
          id="codex-sandbox-mode"
          className="settings-select"
          value={props.settings.codexSandboxMode}
          onChange={(event) => props.onCodexSandboxModeChange(event.target.value as CodexSandboxMode)}
        >
          <option value="danger-full-access">Full access</option>
          <option value="workspace-write">Workspace write</option>
        </select>
      </div>

      <div className="settings-section">
        <div className="settings-section-label">Composer defaults</div>
        <button
          className={
            props.settings.defaultIncludeIdeContext ? "settings-toggle-row active" : "settings-toggle-row"
          }
          onClick={() => props.onDefaultIdeContextChange(!props.settings.defaultIncludeIdeContext)}
        >
          <span>IDE context</span>
          <span>{props.settings.defaultIncludeIdeContext ? "On" : "Off"}</span>
        </button>
        <button
          className={props.settings.defaultPlanMode ? "settings-toggle-row active" : "settings-toggle-row"}
          onClick={() => props.onDefaultPlanModeChange(!props.settings.defaultPlanMode)}
        >
          <span>Plan mode</span>
          <span>{props.settings.defaultPlanMode ? "On" : "Off"}</span>
        </button>
      </div>
    </div>
  );
}

function SettingsScreen(props: {
  settings: AppSettings;
  availableModels: CodexModelInfo[];
  availableEfforts: CodexReasoningEffort[];
  onThemeChange: (value: ThemeMode) => void;
  onDefaultModelChange: (value: string) => void;
  onDefaultReasoningEffortChange: (value: CodexReasoningEffort) => void;
  onDefaultIdeContextChange: (value: boolean) => void;
  onDefaultPlanModeChange: (value: boolean) => void;
  onCodexSandboxModeChange: (value: CodexSandboxMode) => void;
}) {
  return (
    <div className="thread-empty-state settings-screen">
      <div className="thread-empty-card project-screen-card settings-screen-card">
        <SettingsPanel
          settings={props.settings}
          availableModels={props.availableModels}
          availableEfforts={props.availableEfforts}
          onThemeChange={props.onThemeChange}
          onDefaultModelChange={props.onDefaultModelChange}
          onDefaultReasoningEffortChange={props.onDefaultReasoningEffortChange}
          onDefaultIdeContextChange={props.onDefaultIdeContextChange}
          onDefaultPlanModeChange={props.onDefaultPlanModeChange}
          onCodexSandboxModeChange={props.onCodexSandboxModeChange}
        />
      </div>
    </div>
  );
}

function SidebarContextMenuPopover(props: {
  menuRef: RefObject<HTMLDivElement | null>;
  menu: SidebarContextMenu;
  onRenameProject: (project: SavedProject) => void;
  onDeleteProject: (project: SavedProject) => void;
  onRenameThread: (thread: SavedCodexThread) => void;
  onDeleteThread: (thread: SavedCodexThread) => void;
}) {
  if (props.menu.kind === "project") {
    const { project, x, y } = props.menu;
    return (
      <div className="sidebar-context-menu" ref={props.menuRef} style={{ left: x, top: y }}>
        <button className="sidebar-context-menu-item" onClick={() => props.onRenameProject(project)}>
          <Pencil size={13} />
          <span>Rename project</span>
        </button>
        <button className="sidebar-context-menu-item danger" onClick={() => props.onDeleteProject(project)}>
          <Trash2 size={13} />
          <span>Delete project</span>
        </button>
      </div>
    );
  }

  const { thread, x, y } = props.menu;
  return (
    <div className="sidebar-context-menu" ref={props.menuRef} style={{ left: x, top: y }}>
      <button className="sidebar-context-menu-item" onClick={() => props.onRenameThread(thread)}>
        <Pencil size={13} />
        <span>Rename thread</span>
      </button>
      <button className="sidebar-context-menu-item danger" onClick={() => props.onDeleteThread(thread)}>
        <Trash2 size={13} />
        <span>Delete thread</span>
      </button>
    </div>
  );
}

function DeviceMirrorPane(props: {
  width: number;
  devices: AndroidDevice[];
  virtualDevices: AndroidVirtualDevice[];
  selectedDevice: string;
  selectedVirtualDevice: string;
  session: MirrorSession | null;
  frame: MirrorFrame | null;
  busy: boolean;
  error: string | null;
  onClose: () => void;
  onRefresh: () => void;
  onStart: (deviceId?: string) => void;
  onStop: () => void;
  onSelectDevice: (deviceId: string) => void;
  onSelectVirtualDevice: (value: string) => void;
  onLaunchVirtualDevice: (avdName: string) => void;
  onBoundsChange: (bounds: MirrorBounds) => void;
  onTap: (x: number, y: number) => void;
  onSwipe: (fromX: number, fromY: number, toX: number, toY: number) => void;
  onNav: (action: MirrorNavRequest["action"]) => void;
  onScreenshot: () => void;
}) {
  const pointerStartRef = useRef<{ x: number; y: number } | null>(null);
  const stageRef = useRef<HTMLDivElement | null>(null);
  const frameSize = {
    width: props.frame?.width ?? props.session?.width ?? 0,
    height: props.frame?.height ?? props.session?.height ?? 0,
  };

  const mapPointerToFrame = useCallback(
    (event: React.PointerEvent<HTMLImageElement>) => {
      const rect = event.currentTarget.getBoundingClientRect();
      const width = frameSize.width || rect.width;
      const height = frameSize.height || rect.height;
      const x = ((event.clientX - rect.left) / rect.width) * width;
      const y = ((event.clientY - rect.top) / rect.height) * height;
      return {
        x: clamp(x, 0, width),
        y: clamp(y, 0, height),
      };
    },
    [frameSize.height, frameSize.width],
  );

  const reportBounds = useCallback(() => {
    const element = stageRef.current;
    if (!element) return;
    const rect = element.getBoundingClientRect();
    props.onBoundsChange({
      x: rect.left,
      y: rect.top,
      width: rect.width,
      height: rect.height,
    });
  }, [props.onBoundsChange]);

  useEffect(() => {
    reportBounds();
    const element = stageRef.current;
    if (!element) return;
    const observer = new ResizeObserver(reportBounds);
    observer.observe(element);
    window.addEventListener("resize", reportBounds);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", reportBounds);
    };
  }, [reportBounds]);

  return (
    <aside className="device-screen-pane" style={{ width: props.width, flexBasis: props.width }}>
      <header className="device-screen-header">
        <div className="device-screen-title-block">
          <span className="device-screen-eyebrow">Device Screen</span>
          <span className="device-screen-title">
            <span>{props.session?.title ?? "No active mirror"}</span>
            {props.session ? <span className="device-screen-serial">{props.session.deviceId}</span> : null}
          </span>
        </div>
        <div className="device-screen-actions">
          <button className="device-screen-icon-button" onClick={props.onRefresh} title="Refresh devices">
            <RefreshCcw size={13} />
          </button>
          <button className="device-screen-icon-button" onClick={props.onClose} title="Close screen">
            <X size={14} />
          </button>
        </div>
      </header>

      <div className="device-screen-body">
        {props.session ? (
          <>
            <div className="device-screen-session">
              <div className="device-screen-stage" ref={stageRef}>
                {props.frame ? (
                  <img
                    className="device-screen-frame"
                    src={props.frame.dataUrl}
                    alt={`Live screen for ${props.session.deviceId}`}
                    draggable={false}
                    onPointerDown={(event) => {
                      pointerStartRef.current = mapPointerToFrame(event);
                      event.currentTarget.setPointerCapture(event.pointerId);
                    }}
                    onPointerUp={(event) => {
                      const start = pointerStartRef.current;
                      pointerStartRef.current = null;
                      const end = mapPointerToFrame(event);
                      if (!start) return;
                      const distance = Math.hypot(end.x - start.x, end.y - start.y);
                      if (distance < 12) {
                        props.onTap(end.x, end.y);
                      } else {
                        props.onSwipe(start.x, start.y, end.x, end.y);
                      }
                    }}
                  />
                ) : (
                  <div className="device-screen-placeholder">
                    <RefreshCcw size={18} className={props.busy ? "spin-icon" : ""} />
                    <span>{props.busy ? "Starting mirror" : "Waiting for the stream"}</span>
                  </div>
                )}
              </div>
            </div>

            <div className="device-screen-control-row icon-row">
              <button className="device-screen-control-button" onClick={() => props.onNav("back")} title="Back">
                <ArrowLeft size={15} />
              </button>
              <button className="device-screen-control-button" onClick={() => props.onNav("home")} title="Home">
                <Home size={15} />
              </button>
              <button className="device-screen-control-button" onClick={() => props.onNav("recent")} title="Recent apps">
                <Square size={14} />
              </button>
              <button className="device-screen-control-button" onClick={props.onScreenshot} title="Take screenshot">
                <Camera size={15} />
              </button>
              <button
                className="device-screen-control-button"
                disabled={props.busy}
                onClick={() => props.onStart(props.session?.deviceId)}
                title="Reconnect mirror"
              >
                <RefreshCcw size={14} />
              </button>
              <button className="device-screen-control-button danger" disabled={props.busy} onClick={props.onStop} title="Stop mirror">
                <X size={15} />
              </button>
            </div>
          </>
        ) : (
          <div className="device-screen-empty">
            <div className="device-screen-stage setup" ref={stageRef}>
              <div className="device-screen-placeholder">
                <span>Native screen target ready.</span>
                <span className="device-screen-placeholder-note">
                  Select a device below to embed scrcpy into this area.
                </span>
              </div>
            </div>
            <p>Select a connected device or launch an Android SDK emulator to mirror it here.</p>
            <div className="device-screen-list">
              {props.devices.length > 0 ? (
                props.devices.map((device) => (
                  <button
                    key={device.id}
                    className={props.selectedDevice === device.id ? "device-screen-row active" : "device-screen-row"}
                    disabled={props.busy || device.state !== "device"}
                    onClick={() => {
                      props.onSelectDevice(device.id);
                      props.onStart(device.id);
                    }}
                  >
                    <span>{device.model ?? device.product ?? device.id}</span>
                    <span>{device.state}</span>
                  </button>
                ))
              ) : (
                <div className="device-screen-note">No connected devices.</div>
              )}
            </div>
            <div className="device-screen-list">
              {props.virtualDevices.length > 0 ? (
                props.virtualDevices.map((device) => (
                  <button
                    key={device.name}
                    className={props.selectedVirtualDevice === device.name ? "device-screen-row active" : "device-screen-row"}
                    disabled={props.busy}
                    onClick={() => {
                      props.onSelectVirtualDevice(device.name);
                      if (device.deviceId) {
                        props.onStart(device.deviceId);
                      } else {
                        props.onLaunchVirtualDevice(device.name);
                      }
                    }}
                  >
                    <span>{device.name}</span>
                    <span>{device.running ? "Running" : "Launch"}</span>
                  </button>
                ))
              ) : (
                <div className="device-screen-note">No Android SDK emulators found.</div>
              )}
            </div>
          </div>
        )}

        {props.error ? <div className="device-screen-error">{props.error}</div> : null}
      </div>
    </aside>
  );
}

function ThreadHeader(props: {
  activeScreen: ActiveScreen;
  activeProject: SavedProject | null;
  activeThread: SavedCodexThread | null;
  status: string;
  inspectMode: boolean;
  screenOpen: boolean;
  screenActive: boolean;
  runBusy: boolean;
  runtimeRunning: boolean;
  runButtonTitle: string;
  onStartFlutter: () => void;
  onHotReload: () => void;
  onToggleInspect: () => void;
  onToggleScreen: () => void;
}) {
  const showWorkspaceActions = props.activeScreen !== "settings" && props.activeProject !== null;
  const activeProjectName = props.activeProject?.name ?? "";

  return (
    <header className="thread-header drag-region">
      <div className="thread-header-leading">
        <div className="thread-header-title">
          {props.activeScreen === "settings" ? "Settings" : props.activeThread ? props.activeThread.title : "No active thread"}
        </div>
        {showWorkspaceActions ? <span className="project-badge">{activeProjectName}</span> : null}
      </div>

      <div className="thread-header-actions">
        {showWorkspaceActions ? (
          <>
            <button className={props.runtimeRunning ? "thread-action-button active" : "thread-action-button"} onClick={props.onStartFlutter} title={props.runButtonTitle}>
              {props.runBusy ? <RefreshCcw size={13} className="spin-icon" /> : <Play size={13} />}
              <span>{props.runBusy ? "Starting" : props.runtimeRunning ? "Running" : "Run"}</span>
            </button>
            <button className="thread-action-button" onClick={props.onHotReload}>
              <RefreshCcw size={13} />
              <span>Reload</span>
            </button>
            <button className={props.inspectMode ? "thread-action-button active" : "thread-action-button"} onClick={props.onToggleInspect}>
              <Crosshair size={13} />
              <span>{props.inspectMode ? "Inspecting" : "Inspect"}</span>
            </button>
          </>
        ) : null}
        {props.activeScreen !== "settings" ? (
          <button className={props.screenOpen || props.screenActive ? "thread-action-button active" : "thread-action-button"} onClick={props.onToggleScreen}>
            <Square size={12} />
            <span>Screen</span>
          </button>
        ) : null}
        <div className="thread-header-status">
          {props.status}
        </div>
      </div>
    </header>
  );
}

function EmptyThreadState(props: {
  activeProject: SavedProject | null;
  busy: boolean;
  onStartThread: () => void;
}) {
  return (
    <div className="thread-empty-state">
      <div className="thread-empty-card">
        <h2>Pick a thread to continue</h2>
        <p>
          {props.busy
            ? `Opening a new thread for ${props.activeProject?.name ?? "this project"}.`
            : props.activeProject
            ? `Create a new Codex thread for ${props.activeProject.name} or resume one from the sidebar.`
            : "Select an existing thread or add a Flutter project from the sidebar to get started."}
        </p>
        {props.activeProject ? (
          <button className="thread-empty-cta" onClick={props.onStartThread} disabled={props.busy}>
            {props.busy ? <RefreshCcw size={14} className="spin-icon" /> : <Sparkles size={14} />}
            <span>{props.busy ? "Opening thread" : "Start thread"}</span>
          </button>
        ) : null}
      </div>
    </div>
  );
}

function ProjectScreen(props: {
  activeProject: SavedProject | null;
  busy: boolean;
  onStartThread: () => void;
}) {
  return (
    <div className="thread-empty-state">
      <div className="thread-empty-card project-screen-card">
        <h2>{props.activeProject ? props.activeProject.name : "Select a project"}</h2>
        <p>
          {props.activeProject
            ? "Project loaded. Start a thread to move into the chat workspace, or resume an existing thread from the sidebar."
            : "Add or select a project from the sidebar to start working in Butter."}
        </p>
        {props.activeProject ? (
          <button className="thread-empty-cta" onClick={props.onStartThread} disabled={props.busy}>
            {props.busy ? <RefreshCcw size={14} className="spin-icon" /> : <MessageSquarePlus size={14} />}
            <span>{props.busy ? "Opening thread" : "New thread"}</span>
          </button>
        ) : null}
      </div>
    </div>
  );
}

function ProjectEditorPane(props: {
  width: number;
  themeMode: ThemeMode;
  project: SavedProject | null;
  files: FileEntry[];
  openFile: string | null;
  sourceText: string;
  selectedWidget: InspectorWidgetPayload | null;
  selectedWidgetKey: string | null;
  dirty: boolean;
  saving: boolean;
  onOpenFile: (path: string) => void;
  onChangeSource: (value: string) => void;
  onSave: () => void;
}) {
  const editorRef = useRef<MonacoEditorApi.IStandaloneCodeEditor | null>(null);
  const decorationIdsRef = useRef<string[]>([]);
  const fileTree = useMemo(() => buildFileTree(props.files), [props.files]);
  const widgetFile =
    props.project && props.selectedWidget?.file
      ? normalizeWidgetPath(props.selectedWidget.file, props.project.root)
      : null;
  const focusedLine = widgetFile === props.openFile ? props.selectedWidget?.line ?? null : null;
  const focusedColumn = widgetFile === props.openFile ? props.selectedWidget?.column ?? null : null;

  useEffect(() => {
    function handleSaveShortcut(event: KeyboardEvent) {
      if (!(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== "s") {
        return;
      }
      event.preventDefault();
      props.onSave();
    }

    window.addEventListener("keydown", handleSaveShortcut);
    return () => window.removeEventListener("keydown", handleSaveShortcut);
  }, [props.onSave]);

  useEffect(() => {
    const editor = editorRef.current;
    if (!editor) return;
    if (!focusedLine) {
      decorationIdsRef.current = editor.deltaDecorations(decorationIdsRef.current, []);
      return;
    }

    const model = editor.getModel();
    if (!model) return;

    const lineNumber = Math.max(1, focusedLine);
    const startColumn = Math.max(1, focusedColumn ?? 1);
    const endColumn = model.getLineMaxColumn(lineNumber);
    const range = {
      startLineNumber: lineNumber,
      startColumn,
      endLineNumber: lineNumber,
      endColumn,
    };

    editor.focus();
    editor.revealRangeInCenter(range);
    editor.setSelection(range);
    decorationIdsRef.current = editor.deltaDecorations(decorationIdsRef.current, [
      {
        range,
        options: {
          isWholeLine: true,
          className: "project-editor-widget-highlight",
          linesDecorationsClassName: "project-editor-widget-gutter",
        },
      },
    ]);
  }, [focusedColumn, focusedLine, props.openFile, props.selectedWidgetKey]);

  return (
    <aside className="project-editor-pane" style={{ width: props.width, flexBasis: props.width }}>
      <div className="project-editor-body">
        <div className="project-file-tree">
          {props.project ? (
            fileTree.length > 0 ? (
              fileTree.map((node) => (
                <FileTreeNode
                  key={node.path}
                  node={node}
                  activePath={props.openFile}
                  selectedPath={widgetFile}
                  depth={0}
                  onOpenFile={props.onOpenFile}
                />
              ))
            ) : (
              <div className="project-file-tree-empty">No files found.</div>
            )
          ) : (
            <div className="project-file-tree-empty">Select a project to browse files.</div>
          )}
        </div>

        <div className="project-editor-main">
          <div className="project-editor-tabbar">
            <span className="project-editor-tab">
              {props.openFile ?? "No file open"}
              {props.dirty ? <span className="project-editor-tab-dot" aria-label="Unsaved changes" /> : null}
            </span>
            {focusedLine ? <span className="project-editor-line-hint">Line {focusedLine}</span> : null}
          </div>

          <div className="project-editor-surface">
            {props.project && props.openFile ? (
              <MonacoEditor
                path={props.openFile}
                value={props.sourceText}
                language={languageFromPath(props.openFile)}
                theme={props.themeMode === "dark" ? "vs-dark" : "vs"}
                onChange={(value) => props.onChangeSource(value ?? "")}
                onMount={(editor) => {
                  editorRef.current = editor;
                }}
                options={{
                  automaticLayout: true,
                  fontSize: 13,
                  minimap: { enabled: false },
                  scrollBeyondLastLine: false,
                  scrollBeyondLastColumn: 6,
                  roundedSelection: false,
                  padding: { top: 16, bottom: 16 },
                  renderWhitespace: "selection",
                  scrollbar: {
                    horizontal: "auto",
                    horizontalScrollbarSize: 12,
                    alwaysConsumeMouseWheel: false,
                  },
                  wordWrap: "off",
                }}
              />
            ) : (
              <div className="project-editor-empty">
                <span>Open a file from the project tree to edit it here.</span>
              </div>
            )}
          </div>
        </div>
      </div>
    </aside>
  );
}

function FileTreeNode(props: {
  node: ProjectFileNode;
  activePath: string | null;
  selectedPath: string | null;
  depth: number;
  onOpenFile: (path: string) => void;
}) {
  const containsActivePath = Boolean(
    props.activePath && (props.activePath === props.node.path || props.activePath.startsWith(`${props.node.path}/`)),
  );
  const containsSelectedPath = Boolean(
    props.selectedPath &&
      (props.selectedPath === props.node.path || props.selectedPath.startsWith(`${props.node.path}/`)),
  );
  const [expanded, setExpanded] = useState(
    props.node.isDir && (props.depth < 1 || containsActivePath || containsSelectedPath),
  );

  useEffect(() => {
    if (props.node.isDir && (containsActivePath || containsSelectedPath)) {
      setExpanded(true);
    }
  }, [containsActivePath, containsSelectedPath, props.node.isDir]);

  if (props.node.isDir) {
    return (
      <div className="project-file-node-group">
        <button
          className="project-file-node folder"
          style={{ paddingLeft: `${12 + props.depth * 14}px` }}
          onClick={() => setExpanded((current) => !current)}
          title={props.node.path}
        >
          {expanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
          <FolderOpen size={13} />
          <span className="project-file-node-label">{props.node.name}</span>
        </button>
        {expanded
          ? props.node.children.map((child) => (
              <FileTreeNode
                key={child.path}
                node={child}
                activePath={props.activePath}
                selectedPath={props.selectedPath}
                depth={props.depth + 1}
                onOpenFile={props.onOpenFile}
              />
            ))
          : null}
      </div>
    );
  }

  return (
    <button
      className={
        props.activePath === props.node.path || props.selectedPath === props.node.path
          ? "project-file-node file active"
          : "project-file-node file"
      }
      style={{ paddingLeft: `${12 + props.depth * 14}px` }}
      onClick={() => props.onOpenFile(props.node.path)}
      title={props.node.path}
    >
      {renderFileIcon(props.node.path)}
      <span className="project-file-node-label">{props.node.name}</span>
    </button>
  );
}

function ThreadCanvas(props: {
  messages: CodexThreadMessage[];
  liveAssistantText: string;
  pendingRequests: CodexEvent[];
  gitOverview: GitOverview | null;
  gitBusy: boolean;
  selectedWidget: InspectorWidgetPayload | null;
  openFile: string | null;
  sourcePreview: string | null;
  runtime: FlutterRuntimeStatus;
  project: SavedProject | null;
  session: CodexSessionInfo | null;
  prompt: string;
  setPrompt: (value: string) => void;
  turnInProgress: boolean;
  includeIdeContext: boolean;
  includeCurrentWidget: boolean;
  planModeEnabled: boolean;
  reasoningEffort: CodexReasoningEffort;
  attachments: ComposerAttachment[];
  selectedModel: string;
  availableModels: CodexModelInfo[];
  availableEfforts: CodexReasoningEffort[];
  onSend: () => void;
  onInterrupt: () => void;
  onToggleIdeContext: () => void;
  onToggleCurrentWidget: () => void;
  onTogglePlanMode: () => void;
  onSetModel: (value: string) => void;
  onSetReasoningEffort: (value: CodexReasoningEffort) => void;
  onAttachFiles: (value: FileList | null) => void;
  onAttachImages: (value: FileList | null) => void;
  onPasteAttachments: (event: React.ClipboardEvent<HTMLTextAreaElement>) => void;
  onRemoveAttachment: (attachmentId: string) => void;
  onResolve: (event: CodexEvent, accept: boolean) => void;
  onSelectBranch: (branch: string) => void;
  onRefreshGit: () => void;
}) {
  return (
    <div className="thread-canvas">
      <div className="thread-scroll">
        <div className="thread-column">
          <ContextShelf
            project={props.project}
            session={props.session}
            runtime={props.runtime}
            selectedWidget={props.selectedWidget}
            openFile={props.openFile}
          />

          {props.sourcePreview ? (
            <div className="source-preview-card">
              <div className="source-preview-title">{props.openFile ?? "Source context"}</div>
              <pre>{props.sourcePreview}</pre>
            </div>
          ) : null}

          {props.messages.map((message) => {
            const display = deriveMessageDisplay(message.text);
            return (
              <article key={message.id} className={`message-block ${message.role === "user" ? "user" : "assistant"}`}>
                <div className="message-meta">{message.role === "user" ? "You" : "Codex"}</div>
                {display.text ? <div className="message-copy">{display.text}</div> : null}
                {display.hasButterContext ? (
                  <div className="message-context-card">
                    <Sparkles size={13} />
                    <span>Butter Context</span>
                  </div>
                ) : null}
              </article>
            );
          })}

          {props.liveAssistantText ? (
            <article className="message-block assistant live">
              <div className="message-meta">Codex</div>
              <div className="message-copy">{props.liveAssistantText}</div>
            </article>
          ) : null}

          {props.pendingRequests.map((event) => (
            <div key={`${event.requestId}-${event.method}`} className="approval-card">
              <div className="approval-title">{event.method}</div>
              <div className="approval-actions">
                <button className="composer-chip accent" onClick={() => props.onResolve(event, true)}>
                  Approve
                </button>
                <button className="composer-chip" onClick={() => props.onResolve(event, false)}>
                  Cancel
                </button>
              </div>
            </div>
          ))}
        </div>
      </div>

      <Composer
        prompt={props.prompt}
        setPrompt={props.setPrompt}
        model={props.selectedModel}
        effort={props.reasoningEffort}
        availableModels={props.availableModels}
        availableEfforts={props.availableEfforts}
        includeIdeContext={props.includeIdeContext}
        includeCurrentWidget={props.includeCurrentWidget}
        selectedWidget={props.selectedWidget}
        planModeEnabled={props.planModeEnabled}
        turnInProgress={props.turnInProgress}
        attachments={props.attachments}
        onSend={props.onSend}
        onInterrupt={props.onInterrupt}
        onToggleIdeContext={props.onToggleIdeContext}
        onToggleCurrentWidget={props.onToggleCurrentWidget}
        onTogglePlanMode={props.onTogglePlanMode}
        onSetModel={props.onSetModel}
        onSetReasoningEffort={props.onSetReasoningEffort}
        onAttachFiles={props.onAttachFiles}
        onAttachImages={props.onAttachImages}
        onPasteAttachments={props.onPasteAttachments}
        onRemoveAttachment={props.onRemoveAttachment}
      />

      <GitBranchBar
        overview={props.gitOverview}
        busy={props.gitBusy}
        onSelectBranch={props.onSelectBranch}
        onRefresh={props.onRefreshGit}
      />
    </div>
  );
}

function GitBranchBar(props: {
  overview: GitOverview | null;
  busy: boolean;
  onSelectBranch: (branch: string) => void;
  onRefresh: () => void;
}) {
  return (
    <div className="git-branch-bar">
      <div className="git-branch-bar-inner">
        <div className="git-branch-bar-label">
          <GitBranch size={13} />
          <span>
            {props.overview?.isRepo
              ? props.overview.hasChanges
                ? "Git · Dirty"
                : "Git · Clean"
              : "Git"}
          </span>
        </div>

        {props.overview?.isRepo ? (
          <select
            className="git-branch-select"
            value={props.overview.currentBranch ?? ""}
            disabled={props.busy || props.overview.branches.length === 0}
            onChange={(event) => props.onSelectBranch(event.target.value)}
          >
            {props.overview.branches.map((branch) => (
              <option key={branch} value={branch}>
                {branch}
              </option>
            ))}
          </select>
        ) : (
          <span className="git-branch-bar-empty">No repository</span>
        )}

        <button className="git-branch-refresh" onClick={props.onRefresh} disabled={props.busy} title="Refresh Git state">
          <RefreshCcw size={13} className={props.busy ? "spin-icon" : undefined} />
        </button>
      </div>
    </div>
  );
}

function ContextShelf(props: {
  project: SavedProject | null;
  session: CodexSessionInfo | null;
  runtime: FlutterRuntimeStatus;
  selectedWidget: InspectorWidgetPayload | null;
  openFile: string | null;
}) {
  const chips = [
    props.project ? props.project.name : null,
    props.session?.model ?? null,
    props.runtime.running ? "Flutter running" : "Flutter idle",
    props.selectedWidget ? `Widget: ${props.selectedWidget.widgetType}` : null,
    props.openFile ? `Source: ${props.openFile}` : null,
  ].filter((value): value is string => Boolean(value));

  if (chips.length === 0) return null;

  return (
    <div className="context-shelf">
      {chips.map((chip) => (
        <span key={chip} className="context-chip">
          {chip}
        </span>
      ))}
    </div>
  );
}

function Composer(props: {
  prompt: string;
  setPrompt: (value: string) => void;
  model: string;
  effort: CodexReasoningEffort;
  availableModels: CodexModelInfo[];
  availableEfforts: CodexReasoningEffort[];
  includeIdeContext: boolean;
  includeCurrentWidget: boolean;
  selectedWidget: InspectorWidgetPayload | null;
  planModeEnabled: boolean;
  turnInProgress: boolean;
  attachments: ComposerAttachment[];
  onSend: () => void;
  onInterrupt: () => void;
  onToggleIdeContext: () => void;
  onToggleCurrentWidget: () => void;
  onTogglePlanMode: () => void;
  onSetModel: (value: string) => void;
  onSetReasoningEffort: (value: CodexReasoningEffort) => void;
  onAttachFiles: (value: FileList | null) => void;
  onAttachImages: (value: FileList | null) => void;
  onPasteAttachments: (event: React.ClipboardEvent<HTMLTextAreaElement>) => void;
  onRemoveAttachment: (attachmentId: string) => void;
}) {
  const [menuOpen, setMenuOpen] = useState<ComposerMenu>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const imageInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    function handleWindowPointerDown(event: MouseEvent) {
      if (!menuRef.current?.contains(event.target as Node)) {
        setMenuOpen(null);
      }
    }

    window.addEventListener("mousedown", handleWindowPointerDown);
    return () => window.removeEventListener("mousedown", handleWindowPointerDown);
  }, []);

  const canSend =
    props.prompt.trim().length > 0 ||
    props.attachments.length > 0 ||
    props.includeIdeContext ||
    (props.includeCurrentWidget && Boolean(props.selectedWidget));

  return (
    <div className="composer-wrap">
      <div className="composer-card">
        {props.attachments.length > 0 ? (
          <div className="composer-attachments">
            {props.attachments.map((attachment) => (
              <span key={attachment.id} className="composer-attachment-chip">
                <span>{attachment.name}</span>
                <button onClick={() => props.onRemoveAttachment(attachment.id)} title={`Remove ${attachment.name}`}>
                  <X size={12} />
                </button>
              </span>
            ))}
          </div>
        ) : null}

        <textarea
          value={props.prompt}
          onChange={(event) => props.setPrompt(event.target.value)}
          onPaste={props.onPasteAttachments}
          onKeyDown={(event) => {
            if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
              if (props.turnInProgress) {
                props.onInterrupt();
              } else {
                props.onSend();
              }
            }
          }}
          placeholder="Message Codex about this project"
        />
        <div className="composer-footer">
          <div className="composer-footer-left" ref={menuRef}>
            <div className="composer-plus-wrap">
              <button
                className={menuOpen === "tools" ? "composer-plus-button active" : "composer-plus-button"}
                onClick={() => setMenuOpen((current) => (current === "tools" ? null : "tools"))}
                title="Composer tools"
              >
                <Plus size={16} />
              </button>
              {menuOpen === "tools" ? (
                <div className="composer-plus-menu">
                  <button className={props.includeIdeContext ? "composer-menu-toggle active" : "composer-menu-toggle"} onClick={props.onToggleIdeContext}>
                    <span>IDE context</span>
                    <span>{props.includeIdeContext ? "On" : "Off"}</span>
                  </button>
                  <button
                    className={props.includeCurrentWidget ? "composer-menu-toggle active" : "composer-menu-toggle"}
                    onClick={props.onToggleCurrentWidget}
                    disabled={!props.selectedWidget}
                  >
                    <span>Current widget</span>
                    <span>
                      {!props.selectedWidget ? "None" : props.includeCurrentWidget ? "On" : "Off"}
                    </span>
                  </button>
                  <button className={props.planModeEnabled ? "composer-menu-toggle active" : "composer-menu-toggle"} onClick={props.onTogglePlanMode}>
                    <span>Plan mode</span>
                    <span>{props.planModeEnabled ? "On" : "Off"}</span>
                  </button>
                  <button className="composer-menu-toggle" onClick={() => imageInputRef.current?.click()}>
                    <span>Attach image</span>
                  </button>
                  <button className="composer-menu-toggle" onClick={() => fileInputRef.current?.click()}>
                    <span>Attach file</span>
                  </button>
                  <div className="composer-menu-note">Paste images directly into the message box.</div>
                </div>
              ) : null}
              <input
                ref={imageInputRef}
                type="file"
                accept="image/*"
                multiple
                className="hidden-input"
                onChange={(event) => {
                  props.onAttachImages(event.target.files);
                  event.currentTarget.value = "";
                }}
              />
              <input
                ref={fileInputRef}
                type="file"
                multiple
                className="hidden-input"
                onChange={(event) => {
                  props.onAttachFiles(event.target.files);
                  event.currentTarget.value = "";
                }}
              />
            </div>

            <div className="composer-meta">
              <button
                className={menuOpen === "model" ? "composer-chip active" : "composer-chip"}
                onClick={() => setMenuOpen((current) => (current === "model" ? null : "model"))}
                title="Select model"
              >
                <Bot size={13} />
                <span>{props.model}</span>
                <ChevronDown size={12} />
              </button>
              {menuOpen === "model" ? (
                <div className="composer-popover composer-popover-model">
                  {props.availableModels.map((model) => (
                    <button
                      key={model.id}
                      className={props.model === model.model ? "composer-menu-toggle active" : "composer-menu-toggle"}
                      onClick={() => {
                        setMenuOpen(null);
                        props.onSetModel(model.model);
                      }}
                      title={model.description}
                    >
                      <span>{model.displayName}</span>
                    </button>
                  ))}
                </div>
              ) : null}
              <button
                className={menuOpen === "effort" ? "composer-chip active" : "composer-chip"}
                onClick={() => setMenuOpen((current) => (current === "effort" ? null : "effort"))}
                title="Select reasoning effort"
              >
                <span>{capitalizeEffort(props.effort)}</span>
                <ChevronDown size={12} />
              </button>
              {menuOpen === "effort" ? (
                <div className="composer-popover composer-popover-effort">
                  {props.availableEfforts.map((effort) => (
                    <button
                      key={effort}
                      className={props.effort === effort ? "composer-menu-toggle active" : "composer-menu-toggle"}
                      onClick={() => {
                        setMenuOpen(null);
                        props.onSetReasoningEffort(effort);
                      }}
                    >
                      <span>{capitalizeEffort(effort)}</span>
                    </button>
                  ))}
                </div>
              ) : null}
              {props.includeIdeContext ? (
                <button className="composer-chip accent" onClick={props.onToggleIdeContext}>
                  <Sparkles size={13} />
                  <span>IDE context</span>
                </button>
              ) : null}
              {props.includeCurrentWidget && props.selectedWidget ? (
                <button className="composer-chip accent" onClick={props.onToggleCurrentWidget}>
                  <Crosshair size={13} />
                  <span>Current widget</span>
                </button>
              ) : null}
            </div>
          </div>

          <button
            className={props.turnInProgress ? "composer-send danger" : "composer-send"}
            onClick={props.turnInProgress ? props.onInterrupt : props.onSend}
            title={props.turnInProgress ? "Interrupt turn" : "Send message"}
            disabled={!props.turnInProgress && !canSend}
          >
            {props.turnInProgress ? <Square size={14} /> : <Send size={15} />}
          </button>
        </div>
      </div>
    </div>
  );
}

function normalizeWidgetPath(path: string, projectRoot: string) {
  const normalized = path.startsWith("file://") ? decodeURIComponent(path.slice(7)) : path;
  if (normalized.startsWith(projectRoot)) {
    return normalized.slice(projectRoot.length).replace(/^\/+/, "");
  }
  const libIndex = normalized.lastIndexOf("/lib/");
  return libIndex >= 0 ? normalized.slice(libIndex + 1) : normalized;
}

function buildSourcePreview(source: string, line: number | null) {
  if (!source.trim()) return null;

  const lines = source.split("\n");
  if (!line || line < 1 || line > lines.length) {
    return lines.slice(0, 12).join("\n");
  }

  const start = Math.max(0, line - 4);
  const end = Math.min(lines.length, line + 3);
  return lines
    .slice(start, end)
    .map((entry, index) => `${String(start + index + 1).padStart(3, " ")} ${entry}`)
    .join("\n");
}

type ProjectFileNode = {
  name: string;
  path: string;
  isDir: boolean;
  children: ProjectFileNode[];
};

function buildFileTree(entries: FileEntry[]) {
  const root: ProjectFileNode[] = [];

  for (const entry of entries) {
    const parts = entry.path.split("/").filter(Boolean);
    let level = root;

    for (let index = 0; index < parts.length; index += 1) {
      const part = parts[index];
      const path = parts.slice(0, index + 1).join("/");
      const isLeaf = index === parts.length - 1;
      const isDir = isLeaf ? entry.isDir : true;
      let node = level.find((candidate) => candidate.path === path);
      if (!node) {
        node = { name: part, path, isDir, children: [] };
        level.push(node);
        level.sort((left, right) => Number(right.isDir) - Number(left.isDir) || left.name.localeCompare(right.name));
      }
      if (isLeaf) {
        node.isDir = entry.isDir;
      }
      level = node.children;
    }
  }

  return root;
}

function renderFileIcon(path: string) {
  const extension = path.split(".").pop()?.toLowerCase();
  const fileName = path.split("/").pop()?.toLowerCase() ?? "";
  const Icon =
    extension === "json"
      ? FileJson2
      : ["md", "txt", "log"].includes(extension ?? "")
        ? FileText
        : ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp"].includes(extension ?? "")
          ? Image
          : ["css", "scss", "sass", "less"].includes(extension ?? "")
            ? Palette
            : ["yaml", "yml", "toml"].includes(extension ?? "") ||
                ["pubspec.yaml", "cargo.toml", "package.json", "tsconfig.json"].includes(fileName)
              ? Settings2
              : ["dart", "ts", "tsx", "js", "jsx", "rs", "java", "kt", "kts", "swift", "go", "py", "c", "cc", "cpp", "h", "hpp"].includes(extension ?? "")
                ? FileCode2
                : File;

  return <Icon size={13} className="project-file-node-icon" />;
}

function languageFromPath(path: string) {
  const extension = path.split(".").pop()?.toLowerCase();
  switch (extension) {
    case "dart":
      return "dart";
    case "ts":
    case "tsx":
      return "typescript";
    case "js":
    case "jsx":
      return "javascript";
    case "json":
      return "json";
    case "css":
      return "css";
    case "html":
      return "html";
    case "md":
      return "markdown";
    case "yaml":
    case "yml":
      return "yaml";
    case "rs":
      return "rust";
    case "toml":
      return "toml";
    default:
      return "plaintext";
  }
}

function deriveMessageDisplay(text: string) {
  const lines = text.split("\n");
  const visibleLines = lines.filter((line) => line.trim() !== "[Butter context]");
  return {
    text: visibleLines.join("\n").trim(),
    hasButterContext: lines.some((line) => line.trim() === "[Butter context]"),
  };
}

function readTurnIdFromEvent(event: CodexEvent) {
  if (!event.payload || typeof event.payload !== "object") return null;
  const payload = event.payload as { turn?: { id?: string } };
  return payload.turn?.id ?? null;
}

function buildCodexInputItems(attachments: ComposerAttachment[]): CodexInputItem[] {
  return attachments.map((attachment) =>
    attachment.kind === "image"
      ? {
          type: "image",
          url: attachment.url,
        }
      : {
          type: "text",
          text: attachment.text,
          textElements: [],
        },
  );
}

function buildSelectedWidgetInputItem(selectedWidget: InspectorWidgetPayload | null): CodexInputItem | null {
  if (!selectedWidget) return null;

  const widgetLocation = [
    selectedWidget.file ?? null,
    selectedWidget.line ? `line ${selectedWidget.line}` : null,
    selectedWidget.column ? `column ${selectedWidget.column}` : null,
  ]
    .filter((value): value is string => Boolean(value))
    .join(", ");

  return {
    type: "text",
    text: [
      "[Current widget]",
      `Type: ${selectedWidget.widgetType}`,
      widgetLocation ? `Location: ${widgetLocation}` : null,
      selectedWidget.parentPath.length > 0 ? `Parents: ${selectedWidget.parentPath.join(" > ")}` : null,
      "```json",
      JSON.stringify(selectedWidget.raw, null, 2),
      "```",
    ]
      .filter((value): value is string => Boolean(value))
      .join("\n"),
    textElements: [],
  };
}

function buildOptimisticUserMessage(
  prompt: string,
  attachments: ComposerAttachment[],
  includeIdeContext: boolean,
  includeCurrentWidget: boolean,
  selectedWidget: InspectorWidgetPayload | null,
) {
  const lines = [prompt.trim()].filter(Boolean);
  lines.push(
    ...attachments.map((attachment) =>
      attachment.kind === "image" ? `[image:${attachment.name}]` : `[Attached file: ${attachment.name}]`,
    ),
  );
  if (includeIdeContext) {
    lines.push("[Butter context]");
  }
  if (includeCurrentWidget && selectedWidget) {
    lines.push(`[Current widget: ${selectedWidget.widgetType}]`);
  }
  return lines.join("\n");
}

function truncateAttachmentText(text: string, maxChars = 16_000) {
  if (text.length <= maxChars) {
    return text;
  }
  return `${text.slice(0, maxChars)}\n\n[truncated]`;
}

function readFileAsDataUrl(file: Blob) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result ?? ""));
    reader.onerror = () => reject(reader.error ?? new Error("Unable to read file."));
    reader.readAsDataURL(file);
  });
}

function capitalizeEffort(value: CodexReasoningEffort) {
  return value === "xhigh" ? "X-High" : `${value.slice(0, 1).toUpperCase()}${value.slice(1)}`;
}

function clamp(value: number, min: number, max: number) {
  return Math.min(max, Math.max(min, value));
}

function delay(ms: number) {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

function formatDeviceLabel(device: AndroidDevice) {
  const kind = device.kind === "emulator" ? "Emulator" : device.kind === "physical" ? "Device" : "Target";
  const model = device.model ?? device.product ?? device.id;
  return `${model} · ${kind} · ${device.state}`;
}

function describeError(error: unknown, fallback: string) {
  if (error instanceof Error && error.message.trim()) {
    return error.message;
  }

  if (typeof error === "string" && error.trim()) {
    return error;
  }

  return fallback;
}

function loadAppSettings(): AppSettings {
  if (typeof window === "undefined") {
    return DEFAULT_APP_SETTINGS;
  }

  try {
    const raw = window.localStorage.getItem(APP_SETTINGS_STORAGE_KEY);
    if (!raw) {
      return DEFAULT_APP_SETTINGS;
    }
    return {
      ...DEFAULT_APP_SETTINGS,
      ...(JSON.parse(raw) as Partial<AppSettings>),
    };
  } catch {
    return DEFAULT_APP_SETTINGS;
  }
}

function persistAppSettings(settings: AppSettings) {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(APP_SETTINGS_STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // Ignore storage failures and keep the in-memory settings.
  }
}

function snapSidebarWidth(width: number) {
  if (width <= SIDEBAR_SNAP_THRESHOLD) {
    return SIDEBAR_COLLAPSED_WIDTH;
  }

  return clamp(width, SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
}

function resolveModelInfo(models: CodexModelInfo[], preferredModel: string) {
  return models.find((model) => model.model === preferredModel) ?? models.find((model) => model.isDefault) ?? models[0] ?? null;
}

function resolveReasoningEffort(
  modelInfo: CodexModelInfo | null,
  preferredEffort: CodexReasoningEffort,
): CodexReasoningEffort {
  if (!modelInfo) {
    return preferredEffort;
  }
  return modelInfo.supportedReasoningEfforts.some((entry) => entry.reasoningEffort === preferredEffort)
    ? preferredEffort
    : modelInfo.defaultReasoningEffort;
}

function formatRelativeTime(timestampMs: number) {
  const deltaMs = Date.now() - timestampMs;
  const minute = 60_000;
  const hour = 60 * minute;
  const day = 24 * hour;
  if (deltaMs < minute) return "just now";
  if (deltaMs < hour) return `${Math.max(1, Math.floor(deltaMs / minute))}m ago`;
  if (deltaMs < day) return `${Math.max(1, Math.floor(deltaMs / hour))}h ago`;
  return `${Math.max(1, Math.floor(deltaMs / day))}d ago`;
}
