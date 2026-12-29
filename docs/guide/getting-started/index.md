# Getting Started

Choose the [Mac desktop app](#mac-desktop) for Apple Silicon or [install the CLI and Web UI](#website-installer-recommended) on macOS, Linux or Windows. Already using 4C? [Check for updates](#update-the-cli-and-web-ui) or [see what’s new in v0.5.3](/release/v0.5.3_release_notes).

## Mac desktop

[Download 4C v0.5.3 for Mac](https://github.com/dweb-channel/4c/releases/download/v0.5.3/4C_0.5.3_aarch64.dmg) for **Apple Silicon and macOS 13 or later**. The desktop app has its own release schedule. This DMG is signed with Developer ID and notarized by Apple.

1. Open the DMG and drag **4C.app** to **Applications**.
2. Open **4C** and [create your first group](./web#_2-create-a-group). To add another server, choose **主机 → 添加主机…** (`⌘⇧N`). Use `⌘1` for this Mac and `⌘2` to `⌘9` for other hosts.

::: details Verify the Mac download
Save the [SHA-256 checksum](https://github.com/dweb-channel/4c/releases/download/v0.5.3/4C_0.5.3_aarch64.dmg.sha256) next to the DMG. Before opening it, run this command in that folder and check for `OK`.

```sh
shasum -a 256 -c 4C_0.5.3_aarch64.dmg.sha256
```
:::

If you use v0.5.0, install the signed DMG once to enable updates from the 4C menu.

### Local backend and hosts

The app starts the local backend when needed. It shares `~/.cccc` with the CLI unless you set `CCCC_HOME`. Quitting the app leaves that backend running. To reopen groups from the previous desktop folder, choose **本机后台 → 独立空间（旧版数据）** in the menu bar. The two folders stay separate.

Switch between connected hosts from the thumbnails beside the window. Use the **主机** menu to show or hide the thumbnails, or choose **管理主机… → 新窗口** to view two hosts side by side.

## Choose Your Approach

<div class="vp-card-container">

### [Web UI Quick Start](./web)

**Recommended for most users**

- Visual interface for managing agents
- Point-and-click configuration
- Real-time terminal view
- Mobile-friendly

### [CLI Quick Start](./cli)

[English](./cli) · [简体中文](./cli-zh) · [日本語](./cli-ja)

**For terminal enthusiasts**

- Full control via command line
- Scriptable and automatable
- Great for CI/CD integration
- Power user features

### [Docker Deployment](./docker)

**For servers and teams**

- One-command deployment
- Pre-installed AI agent CLIs
- Persistent data with volumes
- Docker Compose and K8s ready

</div>

## Prerequisites

The CLI and Web UI installer does not require Python or a Rust toolchain, and CCCC needs
no database server, message broker or Docker. You need
Linux x86-64 with glibc 2.28+, Apple Silicon macOS 11+, or Windows x86-64; CCCC
v0.4.37 is the final archived release for Intel Macs. You also need at least one
way to run an agent:

- A supported AI agent CLI:
  - [Claude Code](https://docs.anthropic.com/en/docs/claude-code) (recommended)
  - [Codex CLI](https://github.com/openai/codex)
  - [GitHub Copilot CLI](https://docs.github.com/en/copilot/reference/copilot-cli-reference)
  - [Devin CLI](https://docs.devin.ai/cli)
  - [Kiro CLI](https://kiro.dev/docs/cli/)
  - [Kilo Code CLI](https://kilo.ai/docs/code-with-ai/platforms/cli)
  - [Antigravity CLI](https://antigravity.google/docs/cli-overview)
  - [Kimi Code](https://github.com/MoonshotAI/kimi-code)
  - Plus Cline, Droid, Amp, Auggie, Grok Build, Hermes, OpenCode, Pi, DeepSeek Harness, and more — see [Supported Runtimes](../runtimes)
- Or a supported Web model runtime (`web_model`, `chatgpt_dots`, `grok_web_model`)
- Or a custom runtime command if you wire MCP manually

The MCP JavaScript code mode (`cccc_code_exec` / `cccc_code_wait`) additionally
requires Node.js on the CCCC host. The standalone Rust build does not invoke a
Python backend.

The ChatGPT Web Model also needs a system Google Chrome or Microsoft Edge browser. On native Linux,
install `Xvfb` so CCCC can keep projected browser windows off the host desktop; `x11vnc` is optional
and enables the VNC viewer instead of the built-in CDP screencast fallback:

```bash
# Debian / Ubuntu
sudo apt install xvfb x11vnc

# Fedora
sudo dnf install xorg-x11-server-Xvfb x11vnc

# Arch Linux
sudo pacman -S xorg-server-xvfb x11vnc
```

Run `cccc doctor` to verify these dependencies. CCCC does not install OS packages automatically.

## Installation

### Upgrading from older versions

CCCC is no longer published to PyPI. If you have a copy of cccc-pair that was
installed with pip or pipx, whatever its version, it receives no further
releases: uninstall it using the method that installed it, then use the website
installer below. For a pipx installation:

```bash
pipx uninstall cccc-pair
```

For a pip installation, use pip in the original Python environment:

```bash
pip uninstall cccc-pair
```

If a command remains, check its path and which installation owns it before
removing any leftover. For example, `command -v cccc` shows the command your
shell would run; a file at a familiar path may belong to a different or newer
installation.

::: warning Version 0.4.x Breaking Changes
Version 0.4.x has a completely different command structure from 0.3.x. The old `init`, `run`, `bridge` commands are replaced with `attach`, `daemon`, `mcp`, etc.
:::

### Website installer (recommended)

These commands install the [latest stable CLI and Web UI](https://github.com/dweb-channel/4c/releases/latest) for your platform. To update an existing installation, [check your version first](#update-the-cli-and-web-ui).

macOS or Linux:

```bash
curl -fsSL https://dweb-channel.github.io/4c/install.sh | sh
```

Windows CMD or PowerShell:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://dweb-channel.github.io/4c/install.ps1' | Invoke-Expression"
```

The installer downloads a checksum-verified native executable and refuses to
overwrite a command it does not own. It installs into `~/.local/bin` (on Windows,
`%LOCALAPPDATA%\CCCC\bin`); set `CCCC_INSTALL_DIR` to use another directory, for
example when a `cccc` there belongs to another installation. For the default
directory it also puts that directory first on your user PATH; set
`CCCC_NO_MODIFY_PATH=1` to leave PATH alone. In a new terminal, `cccc doctor`
shows which `cccc` your PATH selects and any conflicting commands.

The installer skips prereleases. If it cannot determine the latest release, it stops.

::: details Install a specific version
Check that the [v0.5.3 release](https://github.com/dweb-channel/4c/releases/tag/v0.5.3) lists your platform archive and `SHA256SUMS` before pinning that version. On macOS or Linux, set `CCCC_VERSION` for the installer process.

```bash
curl -fsSL https://dweb-channel.github.io/4c/install.sh | CCCC_VERSION=0.5.3 sh
```

On Windows, set `$env:CCCC_VERSION` to `0.5.3` before running the installer. Remove it from the session with `Remove-Item Env:CCCC_VERSION` when you finish.
:::

### Update the CLI and Web UI

Run `cccc update --check` to see the available version. Run `cccc update` to install it, then check the installed version with `cccc --version`.

The Mac desktop app updates separately through the 4C menu.

### From Source

Source packaging requires Rust 1.91+, Node.js 24 with npm, and Python 3.11+
only for the archive helper. Python is not included in the built product.

```bash
git clone https://github.com/dweb-channel/4c.git
cd 4c
./scripts/build_package.sh
./target/release/cccc --version
./target/release/cccc
```

Use `cargo run --locked --features standalone -p cccc --bin cccc -- --port 0`
for an iterative debug build. On Windows, use the `x86_64-pc-windows-msvc` Rust
toolchain, run
`powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\scripts\build_package.ps1`
and then `.\target\release\cccc.exe`.

## Verify Installation

```bash
cccc status
cccc doctor
```

`status` shows the native product, daemon, groups, agents, and detected agent
runtimes. `doctor` checks the installation, agent runtimes, system
configuration, invoked CCCC executable, PATH resolution, and duplicate `cccc`
commands.

## Next Steps

- [Web UI Quick Start](./web) - Get started with the visual interface
- [CLI Quick Start](./cli) - Get started with the command line
- [Docker Deployment](./docker) - Deploy CCCC in a Docker container
- [SDK Overview](/sdk/) - Integrate CCCC into external apps/services
- [Use Cases](/guide/use-cases) - Learn high-ROI real-world patterns
- [Operations Runbook](/guide/operations) - Run CCCC with operator-grade reliability
- [Positioning](/reference/positioning) - Decide where CCCC should sit in your stack
