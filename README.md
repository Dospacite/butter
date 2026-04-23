# Butter

Butter is a production-oriented MVP for a Flutter-first desktop IDE. It is a Tauri app with a React/TypeScript frontend and isolated Rust service crates for device control, Flutter runtime control, VM-service inspector access, file editing, and Codex app-server chat.

## Workspace

```text
apps/desktop/src-tauri      Tauri desktop shell and typed IPC commands
frontend                    React, TypeScript, Monaco, Tailwind UI
crates/device-service       ADB detection, scrcpy process management, inspect taps
crates/flutter-service      flutter run --machine, hot reload/restart, runtime logs
crates/inspector-service    Flutter VM service and inspector extension bridge
crates/editor-service       File explorer, file read/write, Dart LSP process lifecycle
crates/chat-service         Codex app-server child process and JSON-RPC transport
crates/shared               IPC DTOs shared across services
```

## System Dependencies

Butter uses existing Flutter and Android tooling. Install these on the host:

```bash
flutter
adb
scrcpy
codex
dart
```

For Tauri on Linux, install the WebKitGTK/libsoup development packages as well. On Debian/Ubuntu-style systems this is typically:

```bash
sudo apt-get install -y build-essential pkg-config libwebkit2gtk-4.1-dev libjavascriptcoregtk-4.1-dev libsoup-3.0-dev libssl-dev
```

## Development

```bash
npm install --prefix frontend
npm install --prefix apps/desktop
cargo check --workspace --exclude butter-desktop
npm run build --prefix frontend
npm run dev --prefix apps/desktop
```

The desktop crate requires the Tauri Linux system packages above. The service crates can be checked independently with `cargo check --workspace --exclude butter-desktop`.

## Current MVP Behavior

- Device pane lists Android targets through `adb devices -l` and launches `scrcpy` as the low-latency mirror process.
- Flutter runtime starts `flutter run --machine`, captures runtime logs, discovers VM service URIs, and sends hot reload/restart commands.
- Inspect mode enables `ext.flutter.inspector.show`, reads the selected widget through Flutter inspector service extensions, resolves source location metadata, and jumps Monaco to the source line.
- Editor pane provides project indexing, file open/save, Monaco Dart tokenization, and Dart LSP process lifecycle hooks.
- AI chat launches `codex app-server` itself, speaks newline-delimited JSON-RPC over stdio, starts a thread, streams Codex notifications, and exposes approval requests back to the UI.
