# Minecraft Server Manager — User Guide

**English** | [繁體中文](USER_GUIDE.zh-TW.md)

> A concise reference covering all features, shortcuts, and workflows—also serving as an automated testing checklist.

## System Requirements & Environment

- **OS**: Windows 10 (2004+) or Windows 11 x64 (no runtime installation required).
- **Java**: Required versions are determined from official Mojang JSON metadata (Java 8 when unspecified). Missing runtimes can be installed via `winget` on the **Java Management** page.
- **Data Directory**: Standalone portable `.exe`. Normal mode never writes to `%TEMP%`; settings, caches, and logs live in `%LOCALAPPDATA%\Programs\MinecraftServerManager` (overridable via `MSM_USER_DATA_DIR`).
- **Networking**: Direct HTTPS (TLS 1.2/1.3) with system proxies disabled and per-hop public IP validation.

## First Launch

1. Place `MinecraftServerManager.exe` in a writable folder (such as `Downloads` or `Documents`; avoid `C:\Program Files`) and double-click to run.
2. Choose one of two modes on first launch:
   - **Normal Mode**: Pick a server root directory (`servers/` and `servers.json` are created automatically; you can relocate it later from **Manage Servers**).
   - **Trial Mode**: Runs inside an isolated `%TEMP%` directory (UI scaling changes that require a restart are disabled). On exit, choose **Clean Up & Exit**, **Keep & Exit**, or **Cancel**.

## Shortcuts & General Tips

- **Page Navigation**: `Ctrl+1` Create / `Ctrl+2` Manage / `Ctrl+3` Mods / `Ctrl+4` Java / `Ctrl+5` Import / `Ctrl+6` Settings; top-left `←` / `→` for history navigation.
- **Refresh**: Press **`F5`** on the Manage, Mods, Monitor, or Java page to refresh or rescan.
- **Close Dialogs**: Press **`Esc`** to dismiss dialogs or toast notifications.
- **Server List**: Left-click to select; **double-click a row to open Monitor**.
- **Monitor Page**: **Click an IP address to copy `IP:Port`**; press **`Ctrl + + / -`** in the console to adjust font size; press **`↑` / `↓`** in the command box to cycle command history; click a player name to copy it.

## Pages & Features

### 1. Create Server (`Ctrl+1`)
- Supports **Paper, Fabric, Quilt, Forge, and NeoForge**. Enter a server name and Minecraft version to auto-match Java and recommended JVM flags (ZGC/G1GC toggle).
- Cache-first loader versions: Paper, Fabric, and Quilt default to latest (click **Reload** to force-fetch); Forge and NeoForge allow manual version selection.
- Real-time memory validation (min cannot exceed max, warns above system RAM, recommends keeping allocation at or below half of system RAM).
- Creating a server accepts the Minecraft EULA by default (`eula=true`, with a prominent reminder to review Mojang's terms). Installers are cached with `.sha256` verification in `Cache\installers\` (keeping the latest 2 per loader). Supports **Reset Form** and runs an automatic first-launch verification upon creation.

### 2. Manage Servers (`Ctrl+2`)
- Servers are listed in **registration order**, showing structural integrity and Java readiness. Row actions: **Monitor**, **Rescan**, and **Open Folder**; top bar actions: **Relocate Root** and **Rescan**.
- **General & JVM**: Edit memory limits, JVM arguments, Java path, and backup directory; regenerate launch scripts, save settings, or delete servers (removes the server directory by default, with a toggle to unregister only). EULA status is highlighted prominently (still verified against `eula.txt` before launch).
- **`server.properties`**: Split into **Common** and **Advanced** tabs with category filtering, keyword search, input validation, and independent reload/save controls.
- **Backups & Restore**: Offline, live, and scheduled backups listed newest-first with timestamps (`YYYY/MM/DD hh:mm`) and sizes. Restores automatically preserve `logs/` and `crash-reports/` and roll back on failure.
- **Server Upgrades**: Upgrades only (downgrades blocked). Versions load automatically when entering the tab (switch away and back to retry on error). Automatically backs up before upgrading, verifies startup afterward, rolls back on failure, and prompts to check mod updates upon completion.

### 3. Import Server (`Ctrl+5`)
- Three import sources: **Folder**, **ZIP Archive** (auto-strips single wrapper directories), and **Modrinth `.mrpack`**. Folder and ZIP imports support **Copy** or **Move** mode.
- Auto-detects launch scripts (including Forge/NeoForge `run.sh`, dynamic `JAVA=`, and wrappers) and extracts safe JVM flags and memory values (converting K/M/G/T to MB).
- Cleans up redundant legacy launch scripts only after verifying parity with the new script (preserving helper scripts and leaving no `.bak` clutter). Prompts or skips initialization if EULA is not yet accepted; once accepted, automatically installs missing server binaries and verifies startup.
- Aborts and preserves source files if directory depth exceeds the 64-level safety limit.

### 4. Server Monitor (opened from Manage Servers)
- Start, stop, force-kill, and manually refresh the server while viewing real-time CPU usage, memory, uptime, and online player count.
- **Network Address & Port Probing**:
  - Prioritizes VPN (Radmin VPN, Tailscale, ZeroTier, Hamachi, etc.) → Public IP (parallel HTTPS race) → LAN. If `server-ip` is set in `server.properties`, only that address is probed and matched to its network adapter.
  - Displays adapter details (type: VPN/Wi-Fi/Ethernet/Virtual, driver description, and Wi-Fi SSID). **Wi-Fi SSID and IP are masked together by default** and revealed/hidden via **Show IP**.
  - Filter dropdown (**Auto (Open Port First)**, **VPN Only**, **Public IP Only**, **LAN Only**). When **2 or more candidate adapters** are detected, a right-hand **adapter switcher** appears to change the displayed and copied target.
- **Console**: Log-level and keyword filtering, auto-scroll, copy output, clear screen, and command history.
- **Players & Access Lists**: Manage online and offline players (one-click `OP`, Kick, Ban, Ban IP; **Kick** and **Ban IP** are enabled only while online) alongside `ops.json`, `whitelist.json`, `banned-players.json`, and `banned-ips.json`.
- **Crash Reports**: View (up to 2 MB) and delete files under `crash-reports/`.

### 5. Mods & Plugins (`Ctrl+3`)
- Manages `plugins/` for Paper and `mods/` for all other loaders; switch the target server from the top bar.
- **Installed List**: Keyword and status filters, select all/none, enable/disable all, per-item reveal/copy/direct Modrinth link (`/plugin/<id>` for Paper, `/mod/<id>` otherwise)/toggle, batch delete (**Delete (N selected)**), update checks, export to **TXT / JSON / HTML (XSS-safe) / XLSX**, and batch lookup/enqueue from exported JSON/TXT lists.
- **Install Queue**: Add local `.jar` files and Modrinth entries. Analyzes dependencies and conflicts in the background with `X / Y` download progress, automatically queuing required dependencies while recognizing Jar-in-Jar embedded mods to avoid duplicate downloads, and refreshes compatibility warnings upon completion.
- **Browse Modrinth**: Sortable, paginated search (excludes client-only mods by default), version inspection with release-channel filtering (All / Release / Beta / Alpha), dependency previews (with Quilt → Fabric compatibility), and queue or immediate install.
- **Update Selection Dialog**: Batched SHA-512 lookup, color-coded major-version warnings, and one-click updates with automatic required dependency resolution (close via **Cancel** at bottom-right).

### 6. Java Management (`Ctrl+4`)
- Scans installed Java runtimes and checks major-version compatibility. Install (Microsoft OpenJDK / Eclipse Temurin), update, or uninstall via `winget` in a dedicated terminal window with progress output.
- `winget` is built into Windows 10 21H2 and later; on older builds, update **App Installer** from the Microsoft Store first.

### 7. About & Settings (`Ctrl+6`)
- Shows author, architecture, active renderer (`FemtoVG` / `Software`), `GPL-3.0-only` license, quick link to the data folder, and cache/log sizes.
- **Appearance & Preferences**: Light/dark theme, accent color presets or custom `#RRGGBB` hex (with reset), UI scale factor (restarts on confirmation; disabled in Trial Mode), language selector (System / Traditional Chinese / English), window geometry persistence, and system sound toggle with preview.
- **Backup Policy**: Pre-launch auto-backup toggle, retention count (1–100), and retention days (0 = unlimited).
- **Auto-Update**: **Check for Updates** / **Download & Apply Update**; trusts only immutable GitHub Releases and verifies `.sha256` digests and 64-bit PE headers.

## Troubleshooting & Automated Testing Notes

- **Immediate startup failure**: Verify the required Java major version and inspect the console or **Crash Reports** on the Monitor page.
- **Server still running after an unexpected exit**: Relaunching the app prompts you to force-terminate or ignore the orphaned process.
- **Windows SmartScreen warning**: Because no commercial signing certificate is used, click **More info** → **Run anyway**.
- **Bug reports**: Open a [GitHub Issue](https://github.com/Colin955023/MinecraftServerManager/issues) with your Windows version and logs from `%LOCALAPPDATA%\Programs\MinecraftServerManager\logs\`.
- **Automated testing**: Set `MSM_USER_DATA_DIR` to isolate test data and settings; for UI tests, prefer Trial Mode or a dedicated `MSM_USER_DATA_DIR` to avoid polluting your production profile.
