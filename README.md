<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/header-en-dark.webp">
  <img src="assets/readme/header-en-light.webp" alt="4C: Agents work. You decide." width="100%">
</picture>

**English** · [简体中文](README.zh-CN.md) · [日本語](README.ja.md)

# 4C

**Run your coding agents in one project chat.**

Ask Codex to fix a bug, have Claude Code review the diff, and answer both from your phone. 4C keeps the conversation, tasks and decisions on your own host.

**[Download for Mac · v0.5.3][dmg]** · [SHA-256][sum]<br>
Apple Silicon · macOS 13+ · Developer ID signed · Apple notarized

[CLI & Web UI](#cli-and-web-ui) · [All downloads][all] · [Docs][docs]

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/product-en-dark.webp">
  <img src="assets/readme/product-en-light.webp" alt="4C on iPad and iPhone: project chat on one side, items that need you on the other" width="100%">
</picture>

## Quick start

### Mac desktop

Open the [DMG][dmg], drag **4C.app** to **Applications**, then open it. If you use v0.5.0, install this DMG once to receive future signed updates in the app.

The app shares the local backend and groups with the CLI, and starts the backend when needed. To see groups created in the old desktop space, choose **本机后台 → 独立空间（旧版数据）** in the menu bar.

Add a computer from **主机 → 添加主机…** (`⌘⇧N`). Use `⌘1` for this Mac and `⌘2`–`⌘9` for other hosts. Choose **管理主机… → 新窗口** to work side by side. [Mac guide][mac-guide]

### CLI and Web UI

**macOS** (Apple Silicon, macOS 11+) or **Linux** (x86-64, glibc 2.28+)

```sh
curl -fsSL https://dweb-channel.github.io/4c/install.sh | sh
```

**Windows** (x86-64, CMD or PowerShell)

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://dweb-channel.github.io/4c/install.ps1' | Invoke-Expression"
```

Start 4C in a new terminal.

```sh
cccc
```

Keep it running and open [the local Web UI](http://127.0.0.1:8848/). Use `cccc doctor` to check which agents are installed. On a server, `cccc --headless` skips the terminal panel.

## Your first group

1. Install and sign in to the agents you plan to use on the computer running 4C. Start with one, or use Codex and Claude Code together.
2. Choose **Create Your First Group** or **+** in the sidebar and select a project folder. Choose **Add Agent**. The first agent coordinates the work. A second can review the changes.
3. Review each agent’s launch command and permissions, then choose **Start Group**. Some managed runtimes skip approval prompts by default.
4. Select `@foreman` above the message box and send a concrete request.

> Reproduce the failing test. Have one agent make the smallest fix and another review the diff. Report the command you ran and the result. Ask me before changing any public API.

Open **Waiting for you** to answer questions across groups. For a specific task, select an agent by name. Use `@all` when every enabled agent needs to act.

<details>
<summary>Start from the command line</summary>

Open a second terminal in your project folder. Messages send immediately by default. Add `--mode request-reply` with a named recipient to track a reply, or `--mode mail` for later reading.

```sh
cccc attach .
cccc actor add lead --runtime codex
cccc actor add reviewer --runtime claude
cccc group start
cccc send "Find the failing test and ask reviewer to check the fix." --to "@foreman"
```

</details>

## Work with another computer

| Your goal | Where to start |
| --- | --- |
| See a second 4C server from your Mac | Add a host in the Mac app. Each server keeps its own groups. |
| Share a project with a teammate | Choose **Invite to Group → Start sharing** and send the key privately. Your teammate chooses **Join group chat** in the sidebar and pastes the key. If they already have groups, they click **+** first. |
| Exchange messages between separate groups | Choose **Connect another Group** in [4C Connect][connect]. Each side keeps its own members and workspace. |
| Bring a running agent into this group | [Add an existing session][sessions] from this computer or a paired device. |

New members see messages from the start of sharing. Each member’s agents work together in a local copy of the shared folder. It starts with committed files. Edits and deletions in that folder sync across members. The owner’s original checkout stays separate. [Shared group details][shared]

## Agents and sessions

**Let 4C start agents.** Choose **Add Agent** and select an installed runtime. 4C uses the agent’s own account, manages its process and sets up MCP for supported CLIs. Check the terminal if the agent needs you to trust the project. [Runtime setup][runtimes]

**Use a session you started.** Codex, Claude Code, Pi and OpenCode V2 can join with their own accounts, approvals and terminals. Enable the integration, reload the session and add it to the group. Only messages sent through 4C appear in the group. This integration is experimental. [Setup and limitations][sessions]

<details>
<summary>Supported runtimes and IDs</summary>

| How CCCC runs it | Runtimes (`--runtime` id) |
|---|---|
| Native terminal plus a CCCC-managed session | Claude Code (`claude`), Codex CLI (`codex`), Grok Build (`grok`), OpenCode V2 2.1.4+ (`opencode`), Kilo Code (`kilo`), Hermes (`hermes`, or ACP only) |
| Native terminal or official ACP | GitHub Copilot (`copilot`), Devin (`devin`), Kiro (`kiro`), Antigravity (`antigravity`), Droid (`droid`), Auggie (`auggie`), Kimi Code (`kimi`), Qoder CLI 1.1.101+ (`qoder`), Mistral Vibe 3.1.5+ (`vibe`) |
| Native terminal | Cline (`cline`), Amp (`amp`) |
| Structured, no terminal | Pi 1.1.0+ (`pi`), DeepSeek Harness (`deepseek`, developer preview) |
| Web models | ChatGPT Web (`web_model`), ChatGPT Dots (`chatgpt_dots`), Grok Bot Web Model (`grok_web_model`) |
| Any command | `custom` |

Run `cccc runtime list` to see local availability. For DeepSeek Harness, run `cccc setup --runtime deepseek` once before first use. Check the [runtime guide][runtimes] for modes, prerequisites and per-agent MCP setup.

</details>

## Use 4C away from your desk

- **Phone.** Open the [Web UI][web] through a trusted network or an HTTPS tunnel. Set up an admin access token before allowing remote access.
- **Chat apps.** Connect a group to Telegram, Slack, Discord, Mattermost, Feishu/Lark, DingTalk, WeCom or Weixin. [Bridge setup][im]
- **Chet.** Ask the instance-wide assistant to check on groups or start a voice call. [Chet guide][chet]

## Security

The CLI stores local state in `CCCC_HOME` (normally `~/.cccc`). Treat Web admin access as access to the host. Keep daemon IPC private and store credentials outside your repository. Agent providers and bridges may receive the content you send them. Review [approval defaults][autonomy] before working with sensitive files. [Report a vulnerability](SECURITY.md)

## Updates

Install CLI and Web updates with `cccc update`. Use `cccc update --check` to check first. Keep your existing `CCCC_HOME`. For the desktop app, download the new DMG separately. [Upgrade guide][upgrade]

## Reference

[Web UI][web] · [CLI reference][cli-ref] · [MCP tools][mcp] · [Architecture][arch] · [FAQ][faq] · [Release notes][notes]

<details>
<summary>CLI cheat sheet</summary>

```bash
cccc                         # daemon + Web UI with the status panel (cccc --headless: without it)
cccc doctor                  # installation and environment checks
cccc daemon status           # also: start, stop

cccc attach .                # create a Group for this folder
cccc groups                  # list Groups; cccc use <group_id> makes one active
cccc group start             # start the Group's agents (also: stop)

cccc actor add <agent_id> --runtime <runtime>   # agents are "actor" in the CLI
cccc actor restart <agent_id>                   # also: start, stop; cccc actor list

cccc sessions enable --runtime codex            # or claude, pi, opencode
cccc sessions list
cccc sessions join --group <group_id> --sources <source_id>
cccc sessions node host                         # pair another computer's native sessions

cccc send "Please coordinate the next step." --to "@foreman"
cccc tracked-send "Implement the feature." --to <agent_id> --title "Feature" --outcome "Done and validated"
cccc reply <event_id> "Thanks, that looks good."
cccc tail -n 50 -f           # follow the Group's ledger
cccc inbox --actor-id <agent_id>   # read and consume an agent's next Mail batch

cccc runtime list            # runtimes available here (--all adds custom)
cccc setup --runtime <id>    # prepare a runtime's MCP setup explicitly
cccc im start                # also: stop, status
```

</details>

<details>
<summary>Build from source, Docker and integrations</summary>

Use Rust 1.91+ and Node.js 24 with npm. The archive helper also needs Python 3.11+. The Mac shell has a separate [build guide][mac-guide].

```sh
git clone https://github.com/dweb-channel/4c.git
cd 4c
./scripts/build_package.sh
./target/release/cccc --version
```

For Docker, run `docker compose up -d` from [docker/](docker/). The [Python, TypeScript and Rust SDKs][sdk] connect to a running instance. [Integration guide][integration]

</details>

---

[Report an issue][issues] · [Contribute](CONTRIBUTING.md) · [Discord][discord] · [Telegram][telegram] · [Apache 2.0](LICENSE)

[dmg]: https://github.com/dweb-channel/4c/releases/download/v0.5.3/4C_0.5.3_aarch64.dmg
[sum]: https://github.com/dweb-channel/4c/releases/download/v0.5.3/4C_0.5.3_aarch64.dmg.sha256
[all]: https://github.com/dweb-channel/4c/releases/latest
[docs]: https://dweb-channel.github.io/4c/
[mac-guide]: https://github.com/dweb-channel/4c/tree/main/apps/mac-tauri
[sessions]: https://dweb-channel.github.io/4c/guide/local-sessions
[shared]: https://dweb-channel.github.io/4c/guide/web-ui#invite-people-to-a-group-chat
[connect]: https://dweb-channel.github.io/4c/guide/connect
[runtimes]: https://dweb-channel.github.io/4c/guide/runtimes
[web]: https://dweb-channel.github.io/4c/guide/web-ui
[im]: https://dweb-channel.github.io/4c/guide/im-bridge/
[chet]: https://dweb-channel.github.io/4c/guide/web-ui#chet-global-assistant-experimental
[autonomy]: https://dweb-channel.github.io/4c/guide/runtimes#autonomy-defaults
[upgrade]: https://dweb-channel.github.io/4c/guide/operations
[cli-ref]: https://dweb-channel.github.io/4c/reference/cli
[mcp]: https://dweb-channel.github.io/4c/reference/cli#mcp-commands
[arch]: https://dweb-channel.github.io/4c/reference/architecture
[faq]: https://dweb-channel.github.io/4c/guide/faq
[notes]: https://dweb-channel.github.io/4c/release/v0.5.3_release_notes
[sdk]: https://github.com/ChesterRa/cccc-sdk
[integration]: https://dweb-channel.github.io/4c/sdk/
[issues]: https://github.com/dweb-channel/4c/issues
[discord]: https://discord.gg/m8wuB7VSJ
[telegram]: https://t.me/ccccpair
