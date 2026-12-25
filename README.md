<p align="center">
  <img src="src-tauri/icons/128x128.png" width="88" height="88" alt="Edgemate logo">
</p>

<h1 align="center">Edgemate</h1>

<p align="center">
  <b>Instant AI chat on the edge of your screen.</b><br>
  One shortcut to ask <b>Claude</b>, <b>Codex</b>, or <b>Antigravity</b> right away — no terminal to open, no heavy desktop app to wait for.
</p>

<p align="center">
  <a href="https://github.com/Baodt2911/Edgemate/releases/latest"><img src="https://img.shields.io/github/v/release/Baodt2911/Edgemate?display_name=tag&label=release&color=4f8ff7" alt="Latest release"></a>
  <a href="https://github.com/Baodt2911/Edgemate/releases"><img src="https://img.shields.io/github/downloads/Baodt2911/Edgemate/total?label=downloads&color=2ea043" alt="Total downloads"></a>
  <img src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows*%20%7C%20macOS*-555" alt="Platforms">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT License"></a>
</p>

<p align="center">
  <a href="https://github.com/Baodt2911/Edgemate/releases/latest"><b>Download Latest</b></a> ·
  <a href="https://github.com/Baodt2911/Edgemate/releases">All Releases</a> ·
  <a href="#install">Install Guide</a> ·
  <a href="#using-edgemate">Shortcuts & Usage</a> ·
  <a href="#build-from-source">Build from Source</a>
</p>

<p align="center">
  <img src="docs/screenshot.png" alt="Edgemate docked on the right edge of the screen alongside your work" width="100%">
</p>

---

## What it is

Sometimes you just want to ask AI a quick question — without opening a terminal, starting a CLI, or launching a full desktop app and waiting for it to load.

Edgemate is **not** a coding IDE or a replacement for your workspace. It is a lightweight chat bar that stays quietly tucked on the right edge of your screen: press one shortcut (`Ctrl+Alt+A`), ask right away, and hide it when you are done.

- **Always one shortcut away.** Open, ask, and dismiss from anywhere on your desktop without leaving what you are reading or working on.
- **One dock, three agents.** Talk to `claude`, `codex`, or `agy` from the same slim panel and pick the model per chat.
- **Switch agents mid-chat.** If one agent hits its quota or gets stuck, hand the thread to another — earlier turns go with it.
- **Your own CLIs, your own accounts.** Edgemate drives the official CLIs already installed and signed in on your machine. No proxy server, no API key to paste, and no telemetry.
- **See your limits at a glance.** Live rings show context usage and remaining quota for each agent.
- **Desktop notifications.** When an answer ends or an agent needs your permission while you look elsewhere, a notification shows the text; click it to open that chat.
- **Local history.** Every chat stays on your machine, grouped by day, ready to reopen and continue.
- **Screenshots & slash commands.** Paste or drop images straight into a message; type `/` for dock commands and each agent's own commands.

---

## Install

Download the installer for your OS from the [**Latest Release**](https://github.com/Baodt2911/Edgemate/releases/latest), or browse previous versions and release notes on the [**All Releases**](https://github.com/Baodt2911/Edgemate/releases) page.

| Platform | Status | Packages | Download |
|---|---|---|---|
| **Linux** | Verified (X11) | `.deb`, `.AppImage` | [Latest Release](https://github.com/Baodt2911/Edgemate/releases/latest) |
| **Windows** | *Experimental* | `.msi`, `.exe` | [Latest Release](https://github.com/Baodt2911/Edgemate/releases/latest) |
| **macOS** | *Experimental* | `.dmg` (Apple Silicon), `.dmg` (Intel) | [Latest Release](https://github.com/Baodt2911/Edgemate/releases/latest) |

> [!NOTE]
> Each release includes all six unsigned packages plus a `SHA256SUMS.txt` checksum file. Windows and macOS packages are built in CI and marked **experimental** until verified on real hardware — see the [hardware checklist](docs/testing/hardware-checklist.md) if you want to help test.

### Linux

**Debian / Ubuntu / Linux Mint (`.deb`)**

Double-click the downloaded `.deb` file to install it with your software manager, or run this from the folder where you saved it:

```bash
sudo apt install ./Edgemate_<version>_amd64.deb
```

**Portable binary (`.AppImage`)**

Allow executing the file (right-click → **Properties → Permissions → Allow executing file as program**), or run this from the folder where you saved it:

```bash
chmod +x ./Edgemate_<version>_amd64.AppImage
./Edgemate_<version>_amd64.AppImage
```

### Windows *(experimental)*

Download either the `.msi` (Windows Installer) or `.exe` (NSIS installer) and run it.

> [!NOTE]
> Because packages are currently unsigned, Windows SmartScreen will show a warning. Click **More info → Run anyway** to install.

### macOS *(experimental)*

Download the matching `.dmg` for your Mac:
- **Apple Silicon** (`aarch64-apple-darwin`)
- **Intel** (`x86_64-apple-darwin`)

Drag **Edgemate.app** into **Applications**. Because the app is ad-hoc signed and not notarized:

- **macOS 15 (Sequoia) and newer:** right-click → Open is no longer available. Open Edgemate once, click **Done**, then go to **System Settings → Privacy & Security → Open Anyway**.
- **macOS 14 and older:** right-click Edgemate in Applications and choose **Open**.
- **Or remove only the quarantine attribute:**
  ```bash
  xattr -dr com.apple.quarantine /Applications/Edgemate.app
  ```

<details>
<summary><b>Verify download checksums (<code>SHA256SUMS.txt</code>)</b></summary>

Download `SHA256SUMS.txt` alongside your installer from the [release page](https://github.com/Baodt2911/Edgemate/releases/latest) and run:

```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
```

</details>

### Updates

When a newer release is out, a bar above the chat says so. Click **Update**: Edgemate downloads the package, checks its signature, stops the agents the same way **Quit** does, installs it and starts again. The `.deb` asks for your password to install. A copy built from source gets a **Download** button that opens the release page instead. Updating works from the first release after 0.1.0; 0.1.0 itself has to be replaced by hand once.

---

## Requirements

Edgemate connects to the official AI CLIs installed on your machine. Install and sign in to **at least one**:

| Agent | CLI | Install | Sign in |
|---|---|---|---|
| **Claude Code** | `claude` | `npm install -g @anthropic-ai/claude-code` *(needs Node.js)* | `claude auth login` |
| **Codex** | `codex` | `npm install -g @openai/codex` *(needs Node.js)* | `codex login` |
| **Antigravity** | `agy` | Download from the [Antigravity CLI page](https://antigravity.google/product/antigravity-cli) | `agy login` |

Edgemate detects installed CLIs automatically — even when launched from your desktop app menu.

### First steps

1. Launch **Edgemate** — the dock opens on the right edge of your primary monitor.
2. Press `Ctrl+Alt+A` (`Ctrl+Option+A` on macOS) anytime to show or hide it.
3. Pick an agent and model, optionally choose a working folder, and ask.
4. Open **Settings → Provider** to check detected CLIs and set each agent's permission mode.

---

## Using Edgemate

### Shortcuts

All shortcuts can be customized in **Settings → Shortcuts**.

| Action | Linux | Windows | macOS |
|---|---|---|---|
| Show / hide dock (global) | `Ctrl+Alt+A` | `Ctrl+Alt+A` | `Ctrl+Option+A` |
| New chat (in dock) | `Ctrl+N` | `Ctrl+N` | `Cmd+N` |
| Switch model (in dock) | `Ctrl+Shift+M` | `Ctrl+Shift+M` | `Cmd+Shift+M` |

> [!TIP]
> **European Windows keyboards:** `Ctrl+Alt` acts as `AltGr` on some layouts. Rebind the global toggle shortcut in **Settings → Shortcuts** if it conflicts.

### Slash commands

Typing `/` shows the selected agent's commands in three groups:

| Group | Examples | How Edgemate handles it |
|---|---|---|
| **Edgemate** | `/new`, `/clear`, `/model`, `/resume`, `/usage`, `/status`, `/context`, `/login`, `/logout` | Handled directly in the dock. `/usage` *(Antigravity uses `agy usage`, `agy` ≥ 1.5.22)*, `/status`, and `/context` display a local card that is never sent or saved. |
| **Agent commands** | Claude custom commands & skills | Sent directly to the agent as normal. |
| **↗ Terminal** | `/config`, `/permissions`, `/mcp`, `/doctor` | Terminal-UI-only commands open the CLI in a fresh terminal window in the chat's folder and tell you what to type *(chat history is not passed)*. |

Any unrecognized `/word` is never sent automatically — Edgemate asks whether to send it as plain text or open a terminal.

### Wayland and `--toggle`

Running `edgemate --toggle` shows or hides the dock (and launches Edgemate immediately if it is not running yet).

- **Linux Wayland:** bind `edgemate --toggle` to a keyboard shortcut in your compositor settings (Wayland does not allow global hotkeys or edge reservation, so the dock floats along the right edge).
- **macOS:** call the binary inside the app bundle directly (`open -a` does not forward arguments):
  ```bash
  /Applications/Edgemate.app/Contents/MacOS/edgemate --toggle
  ```

### Glass on Linux

The dock window is transparent. When a compositor blurs it, the glass shows the real desktop behind the dock, a live wallpaper included; otherwise Edgemate paints a blurred copy of the wallpaper image. The mode is chosen when Edgemate starts: restart it after changing the compositor's settings.

- **Cinnamon:** install the Blur Cinnamon extension (*System Settings → Extensions → Download*). In its settings turn on *Application windows* under *General setup*, then under *Component specific settings → Windows* add a row whose application is exactly `Edgemate` (the window class; `Edgemate.desktop` does not match the dock), enabled, with *Custom* on and a *dynamic* background so a live wallpaper shows through. If the dock stays clear without blur, restart Cinnamon (`Ctrl+Alt+Esc`).
- **KDE Plasma (X11):** Edgemate asks KWin for the blur; not tested yet.
- `EDGEMATE_GLASS=native` or `EDGEMATE_GLASS=image` forces either mode.

---

## Agent permissions

Configure what each agent is allowed to do in **Settings → Provider**:

| Mode | What it allows |
|---|---|
| **Full access** *(default)* | Reads/edits files and runs shell commands without asking. Use only in folders you trust. |
| **Approve for me** | The CLI's built-in automatic reviewer decides (Claude `auto` mode, Codex automatic review); escalated actions prompt you. |
| **Accept edits** | File edits proceed automatically; other actions ask for approval. |
| **Ask for approval** | Every action the CLI would ask about waits for your approval in the chat. |

Antigravity supports **Ask for approval** and **Full access**. When an agent asks, an inline card offers **Allow once**, **Always allow** *(where supported)*, and **Deny**; clicking **Stop** denies pending requests. Permission changes take effect on the next message (including in open chats), and **Always allow** lasts for that agent's current session.

---

## Privacy

- **No proxy or backend server:** Edgemate invokes your local CLIs directly.
- **No credential reading:** Edgemate never reads your API keys, OAuth tokens, or credential files.
- **macOS Accessibility:** Edgemate asks for the Accessibility permission only to move other windows out of the dock's strip. It reads no window content or titles. A build that is not signed with a stable identity may lose the permission after an update; allow it again in System Settings. If Edgemate is killed while it holds windows narrowed, the next start puts them back. Turn it off in **Settings → General**.
- **Local history:** Conversation history and pasted/dropped images stay on your machine.
- **Update check:** Edgemate asks GitHub once at start and once a day whether a newer release exists (one request for `latest.json`, nothing about you is sent). Turn it off in **Settings → General → Check for updates automatically**. The package is downloaded only when you click **Update**.
- **Switching agents mid-chat:** When you hand an existing conversation to another agent, Edgemate sends the earlier turns — including **previous command lines verbatim and the last 2,000 characters of command output** — to the new agent's provider so it can continue the thread. Earlier chat text is sent only to the agent you switch to.

---

## Limits

- **Primary monitor only:** The dock always opens on the primary monitor's right edge.
- **Windows UIPI:** Windows User Interface Privilege Isolation prevents an unprivileged app from taking focus from an Administrator window.
- **macOS window activation:** The macOS dock uses a floating `Accessory` window that activates Edgemate when shown; this keeps `Cmd+C`/`Cmd+V` reliable, though showing the dock may switch you out of a full-screen Space.

<details>
<summary><b>Technical note: child-process cleanup fallbacks</b></summary>

- **Linux:** uses `setpriv --pdeathsig KILL` (falling back to the guard process if `setpriv` is missing).
- **Windows:** assigns Edgemate to a kill-on-close Job Object (falling back to per-child Job Objects and process-tree snapshots if assignment fails).
- **macOS:** uses an internal `--guard` helper process (if the guard fails to start, normal Quit still stops every agent).

</details>

---

## Build from source

> For developers and contributors who want to run or package Edgemate locally. Regular users can grab prebuilt installers from [Releases](https://github.com/Baodt2911/Edgemate/releases).

**Prerequisites:** **Rust stable ≥ 1.94**, **Node.js ≥ 22.22.2 on the 22 line (or 24.15+, 26+)**, and the Tauri v2 system libraries for your OS.

On Debian/Ubuntu:

```bash
sudo apt-get install -y \
  build-essential curl wget file libxdo-dev libssl-dev \
  libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf xdg-utils
```

**Clone, run, and package:**

```bash
git clone https://github.com/Baodt2911/Edgemate.git
cd Edgemate
npm ci
npm run tauri dev      # launch in development mode
npm run tauri build    # build installers into src-tauri/target/release/bundle/
# Release builds add `--config src-tauri/tauri.release.conf.json` (signed updater packages);
# that needs TAURI_SIGNING_PRIVATE_KEY and TAURI_SIGNING_PRIVATE_KEY_PASSWORD in the environment.
```

**Tests (Linux):** run `npm run test:plans` for the full local suite, or `npm run test:plans -- ui` for dock and WebKitGTK checks (uses simulated agents). See the [Linux test runner guide](docs/testing/linux-test-runner.md) and the [hardware checklist](docs/testing/hardware-checklist.md).

### Contributing

Issues and pull requests are welcome. Before you start:

- Product requirements live in [`docs/spec/`](docs/spec/) (one requirement per row — update the corresponding row in the same commit when behavior changes).
- [`docs/README.md`](docs/README.md) documents how files in `docs/` are organized.
- Code, comments, docs, and commit messages are in English; app UI strings are bilingual (Vietnamese and English, in `src/lib/i18n.ts`).
- Testing help on Windows and macOS is especially welcome — see [docs/testing/hardware-checklist.md](docs/testing/hardware-checklist.md).

---

## License

Edgemate is licensed under the [MIT License](LICENSE).
