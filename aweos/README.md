# AWEOS Operating System — Host Runtime

**A complete, integrated, CELLKERNEL-powered operating system.**

AWEOS is a real operating system environment where every application operates
through a central kernel (CELLKERNEL), every data point reflects actual system
state, and every user action produces real effects on the host system.

## What Makes This Real

| Requirement | How It's Met |
|---|---|
| CELLKERNEL as foundation | Every app/service communicates through the kernel IPC bus |
| Real filesystem | File Manager operates on actual OS files via `os`/`shutil` |
| Real processes | Terminal executes real shell commands via PTY; Task Manager reads real processes via psutil |
| Real hardware | System Monitor detects actual CPU/memory/storage/network from `/proc`, `/sys`, psutil |
| Real networking | Browser fetches real HTTP(S) pages; Network Service enumerates real interfaces |
| Real security | Capability enforcement, sandboxed app installs, signed manifests, audit log |
| No mockups | Every API endpoint returns live data from the running kernel |
| i18n | 13 languages with RTL support, no hardcoded user-facing strings |
| Integrated desktop | Window manager, taskbar, launcher, notifications — all state in kernel |

## Quick Start

```bash
# 1. Install dependencies
cd aweos
python3 -m venv .venv
source .venv/bin/activate
pip install -r requirements.txt

# 2. Run tests (98 tests)
python -m pytest tests/ -v

# 3. Start the desktop
python run_aweos.py --host 0.0.0.0 --port 5173
# Open http://localhost:5173
```

## Architecture

```
┌─────────────────────────────────────────────────┐
│              Desktop Shell (Web UI)              │
│  Taskbar · Launcher · Windows · Notifications   │
├─────────────────────────────────────────────────┤
│              Flask API + SSE Events              │
├─────────────────────────────────────────────────┤
│              CELLKERNEL (kernel/)                │
│  EventBus · IPCBus · ProcessManager · Memory    │
│  HardwareManager · SecurityManager · Config     │
│  Logger                                        │
├─────────────────────────────────────────────────┤
│           System Services (services/)            │
│  ServiceManager · Filesystem · Network · Terminal│
│  WindowManager · Notifications · AppStore       │
│  Settings · Display                              │
├─────────────────────────────────────────────────┤
│         Applications (apps/) — 13 apps           │
│  Files · Terminal · Settings · Browser · Tasks   │
│  Sysmon · Control · Security · DevStudio · Calc  │
│  Editor · Recovery · Store                       │
└─────────────────────────────────────────────────┘
```

## Applications

| App | Functionality | Real Data Source |
|-----|--------------|-----------------|
| **File Manager** | Browse, create, delete, rename, copy, search files | Real filesystem |
| **Terminal** | Execute commands, real shell output | Real PTY via `pty.fork()` |
| **Settings** | Theme, language, accent, wallpaper, scale | Kernel config store |
| **Browser** | Navigate URLs, bookmarks, history | Real HTTP(S) via `urllib` |
| **Task Manager** | View/end processes, CPU/RAM metrics | psutil process iteration |
| **System Monitor** | Hardware info, kernel status, metrics | psutil + /proc + /sys |
| **Control Center** | Wi-Fi, BT, volume, brightness, firewall | Network + settings services |
| **Security Center** | Capabilities, audit log, sandbox policies | Kernel security manager |
| **Developer Studio** | Code editor, file explorer, terminal, git | Real shell + filesystem |
| **Calculator** | Safe arithmetic evaluation | AST-based evaluator |
| **Text Editor** | Open, edit, save text files | Real filesystem |
| **Recovery** | System diagnostics, recovery actions | Kernel subsystem state |
| **App Center** | Discover, install, remove packages | Local registry + sandboxed installs |

## Keyboard Shortcuts

| Shortcut | Action |
|----------|--------|
| `Alt+F4` | Close focused window |
| `Alt+Tab` | Switch between windows |
| `Super+←` | Snap window left |
| `Super+→` | Snap window right |
| `Super+↑` | Maximize window |
| `Super+↓` | Minimize window |
| `Ctrl+Alt+1-4` | Switch virtual desktop |
| `Escape` | Close launcher/panels |

## Internationalization

13 languages with native names in the language picker:
English, Armenian (Հայերեն), Russian (Русский), French (Français),
German (Deutsch), Spanish (Español), Arabic (العربية — RTL),
Chinese (中文), Japanese (日本語), Korean (한국어),
Portuguese (Português), Italian (Italiano), Hindi (हिन्दी)

All user-facing text is resolved through the translation system. No strings
are hardcoded in application source code.

## Security Model

- **Capabilities**: Every privileged operation checks `cap.*` permissions
- **Sandboxing**: Each installed app gets an isolated filesystem root
- **Package signing**: HMAC-SHA256 signed manifests verify integrity
- **Audit log**: All security-relevant operations are logged
- **Fail-closed boot**: Subsystem failures degrade the kernel state visibly

## Testing

```bash
python -m pytest tests/ -v
# 98 tests covering:
# - Kernel core (event bus, IPC, config, memory, security)
# - Services (filesystem, network, terminal, window manager, notifications, app store, settings)
# - Applications (all 13 apps)
# - Integration (kernel↔service↔app communication, real data verification)
```

## Known Limitations

- Browser displays text content (no HTML rendering engine)
- GPU rendering uses software compositing
- No bare-metal boot in this runtime (host-runnable Python implementation)
- Bluetooth/audio device control is detection-only
- Secure boot is reported honestly as "not provisioned" on host runtime
