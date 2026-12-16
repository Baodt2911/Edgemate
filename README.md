# Edgemate


## What it is

Edgemate is an open-source right-edge chat dock for quickly asking multiple AI coding agents without leaving your workspace. It talks only to the official CLIs installed on your machine (`claude`, `codex`, and `agy`), keeps your chat history local, and runs as a slim edge panel rather than a full app window.

![Edgemate dock](docs/screenshot.png)

## Requirements

Install and sign in to at least one of the official agent CLIs before using Edgemate:

- **Claude Code (`claude`):** `npm install -g @anthropic-ai/claude-code` (needs Node.js), then `claude auth login`
- **Codex (`codex`):** `npm install -g @openai/codex` (needs Node.js), then `codex login`
- **Antigravity (`agy`):** download from the [official Antigravity CLI page](https://antigravity.google/product/antigravity-cli), then `agy login`

## Install

Each release provides six unsigned packages and a `SHA256SUMS.txt` checksum file.

> **Experimental platforms:** Windows and macOS support is verified in CI and currently marked **experimental** until tested on real hardware. See [docs/testing/hardware-checklist.md](docs/testing/hardware-checklist.md) to help test.

### Verify checksums

Download `SHA256SUMS.txt` alongside your installer and verify it:

```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
```

### Linux

- `.deb` (Debian/Ubuntu/Mint)
- `.AppImage` (portable Linux binary)

### Windows *(experimental)*

- `.msi` (Windows Installer)
- `.exe` (NSIS installer)

Because the packages are unsigned, Windows SmartScreen will show a warning. Click **More info → Run anyway** to install.

### macOS *(experimental)*

- `.dmg` for **Apple Silicon** (`aarch64-apple-darwin`)
- `.dmg` for **Intel** (`x86_64-apple-darwin`)

Because the `.app` is ad-hoc signed and not notarized:

- **macOS 15 (Sequoia) and newer:** right-click → Open is no longer available. Open Edgemate once, click **Done**, then go to **System Settings → Privacy & Security → Open Anyway**.
- **macOS 14 and older:** right-click the app in Applications and choose **Open**.
- **Or remove only the quarantine attribute:**
  ```bash
  xattr -dr com.apple.quarantine /Applications/Edgemate.app
  ```

## Shortcuts

All shortcuts can be changed in **Settings → Shortcuts**.

| Action | Linux | Windows | macOS |
|---|---|---|---|
| Show / hide dock (global) | `Ctrl+Alt+A` | `Ctrl+Alt+A` | `Ctrl+Option+A` |
| New chat (in dock) | `Ctrl+N` | `Ctrl+N` | `Cmd+N` |
| Switch model (in dock) | `Ctrl+Shift+M` | `Ctrl+Shift+M` | `Cmd+Shift+M` |

*Note for European Windows keyboards:* `Ctrl+Alt` acts as `AltGr` on some layouts; rebind the global shortcut in Settings if it conflicts.

## Slash commands

Typing `/` lists the selected agent's commands in three groups:

- **Edgemate** (`/new`, `/clear`, `/model`, `/resume`, `/usage`, `/status`, `/context`, `/login`, `/logout`): answered in the dock. `/usage` (Claude and Codex only: Edgemate keeps no Antigravity quota, so Antigravity's own `/usage` answers there), `/status` and `/context` show a small card that is never sent to the agent or saved.
- **The agent's own** commands it supports without its terminal UI (for example Claude's custom commands and skills): sent to the agent as today.
- **↗ Terminal** (for example `/config`, `/permissions`, `/mcp`, `/doctor`): these exist only in the CLI's own terminal UI, so Edgemate opens that CLI in a new terminal window in the chat's folder and tells you which command to type. It is a fresh session; nothing of the chat is passed to it.

A `/word` that is none of these is not sent on its own: Edgemate asks whether to send it as a message or open the terminal.

## Wayland and `--toggle`

Running `edgemate --toggle` shows or hides the dock (and starts Edgemate and shows the dock immediately if it is not running yet).

- **Linux Wayland:** bind `edgemate --toggle` to a desktop shortcut in your compositor settings (Wayland does not allow global hotkeys or edge reservation, so the dock floats over the right edge).
- **macOS:** call the binary inside the app bundle directly (`open -a` does not forward arguments):
  ```bash
  /Applications/Edgemate.app/Contents/MacOS/edgemate --toggle
  ```

## Limits

- **Primary monitor only:** the dock always opens on the primary monitor's right edge.
- **Windows UIPI:** Windows User Interface Privilege Isolation prevents an unprivileged app from taking focus from an Administrator window.
- **macOS window activation:** the current macOS dock uses a floating `Accessory` window that activates Edgemate when shown; this keeps `Cmd+C`/`Cmd+V` working reliably, but showing the dock may switch you out of a full-screen Space.
- **Child-process cleanup fallbacks:** Linux uses `setpriv --pdeathsig KILL` (falling back to the guard process if `setpriv` is missing); Windows assigns Edgemate to a kill-on-close Job Object (falling back to per-child Job Objects and process-tree snapshots if assignment fails); macOS uses an internal `--guard` helper process (if the guard fails to start, normal Quit still stops every agent).

## Privacy

- **No proxy or backend server:** Edgemate invokes your locally installed CLIs directly.
- **No token reading:** Edgemate never reads your API keys, OAuth tokens, or credential files.
- **Local history:** conversation history and pasted/dropped images stay on your machine.
- **Switching agents mid-chat:** when you switch a conversation to a different agent, Edgemate sends the earlier conversation turns — including **previous command lines verbatim and the last 2,000 characters of command output** — to the new agent's provider so it can continue the thread. Earlier chat text is sent only to the agent you switched to.

## Agent permissions

Each agent has a permission mode in **Settings → Provider**:

- **Full access** (default): the agent reads and edits files and runs shell commands without asking, as Edgemate always did. Only use it in folders where you trust the agent to act automatically.
- **Approve for me**: the CLI's own automatic review decides (Claude `auto` mode, Codex automatic review); what it refers comes to you.
- **Accept edits**: file edits go ahead; other actions ask you.
- **Ask for approval**: every action the CLI would ask about waits for you.

Antigravity offers only Ask for approval and Full access. When the agent asks, a card in the chat shows what it wants to do with **Allow once**, **Always allow** (where the CLI supports it) and **Deny**; Stop denies whatever is still waiting. A change applies from the next message, also in chats already open (the answer running keeps its mode). **Always allow** lasts for that agent's session (Claude: the rule it suggests, such as accepting edits; Codex: the same kind of action).

## Build from source

Prerequisites: **Rust stable ≥ 1.88**, **Node.js 22+**, and the Tauri v2 system prerequisites for your OS (on Debian/Ubuntu: `build-essential curl wget file libxdo-dev libssl-dev libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf xdg-utils`).

```bash
npm ci
npm run tauri build
```

On Linux, run `npm run test:plans` (the full local suite) or `npm run test:plans -- ui` for the dock and WebKitGTK recovery checks. These use simulated agents. See the [test guide](docs/testing/linux-test-runner.md) for prerequisites and [hardware checks](docs/testing/hardware-checklist.md) for native desktop behavior.

## License

Edgemate is licensed under the [MIT License](LICENSE).
