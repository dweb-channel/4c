<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/header-zh-dark.webp">
  <img src="assets/readme/header-zh-light.webp" alt="4C：智能体干活，你来拍板" width="100%">
</picture>

[English](README.md) · **简体中文** · [日本語](README.ja.md)

# 4C

**把你的编程智能体拉进同一个项目群。**

让 Codex 修复问题，Claude Code 审查改动。需要你决定时，手机上就能答复。对话和任务记录保存在你的电脑上。

**[下载 Mac 版 · v0.5.3][dmg]** · [SHA-256 校验][sum]<br>
Apple 芯片 · macOS 13+ · 已签名并通过 Apple 公证

[命令行和网页端](#命令行和网页端) · [全部下载][all] · [使用文档][docs]

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/product-zh-dark.webp">
  <img src="assets/readme/product-zh-light.webp" alt="4C 的 iPad 和 iPhone 界面：项目群聊和待你处理的事项" width="100%">
</picture>

## 快速上手

### Mac 桌面版

打开 [DMG][dmg]，将 **4C.app** 拖到「应用程序」后启动。使用 v0.5.0 的用户需手动安装一次，之后即可在应用内更新。

桌面版与命令行共用本机后台和工作组。打开应用就会按需启动后台。旧桌面版独立创建的工作组可在菜单栏「本机后台 → 独立空间（旧版数据）」中查看。

在菜单栏选择「主机 → 添加主机…」或按 `⌘⇧N` 添加另一台电脑。用 `⌘1` 到 `⌘9` 切换，`⌘1` 返回本机。想并排看两个项目，在「管理主机…」中选「新窗口」。[查看 Mac 使用说明][mac-guide]

### 命令行和网页端

**macOS**（Apple 芯片，macOS 11 及以上）或 **Linux**（x86-64，glibc 2.28 及以上）

```sh
curl -fsSL https://dweb-channel.github.io/4c/install.sh | sh
```

**Windows**（x86-64，在 CMD 或 PowerShell 中运行）

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://dweb-channel.github.io/4c/install.ps1' | Invoke-Expression"
```

安装完成后，新开一个终端启动 4C。

```sh
cccc
```

保持终端运行，打开 [本机网页端](http://127.0.0.1:8848/)。用 `cccc doctor` 检查能识别到哪些智能体。服务器可用 `cccc --headless` 启动。

## 第一次协作

1. 在运行 4C 的电脑上安装并登录要用的智能体。可以先用一个，也可以同时用 Codex 和 Claude Code。
2. 在侧栏点「创建第一个工作组」或 **＋**，选择项目目录。点「添加智能体」，第一位负责协调，第二位可以做审查。
3. 检查启动命令和权限，再点「启动工作组」。部分托管运行时默认跳过操作确认。
4. 在输入框上方选 `@foreman`，试着发这样一条任务。

> 先复现失败的测试。请一位成员做最小修复，另一位检查改动。把测试命令和结果发回群里。需要修改公共接口时先问我。

需要你决定的问题会集中到「待你答复」。要指定某一位成员，直接选它的名字。只有需要所有已启用的智能体都行动时才选 `@all`。

<details>
<summary>用命令行创建工作组</summary>

在项目目录新开一个终端。默认立即投递。要跟踪答复，可指定成员并加 `--mode request-reply`。用 `--mode mail` 让成员稍后查收。

```sh
cccc attach .
cccc actor add lead --runtime codex
cccc actor add reviewer --runtime claude
cccc group start
cccc send "定位失败的测试，修复后请 reviewer 审查改动。" --to "@foreman"
```

</details>

## 跨电脑协作

| 你想做什么 | 从哪里开始 |
| --- | --- |
| 在 Mac 上查看另一台电脑的 4C | 在桌面版添加主机，各台电脑保留自己的工作组。 |
| 和队友一起改同一个项目 | 选「邀请入群 → 开始共享」，私下发给队友邀请密钥。对方在侧栏点「加入群聊」并粘贴密钥。已有工作组时先点 **＋**。 |
| 让两个工作组互发消息和文件 | 在 [4C Connect][connect] 选「联系另一个组」。两组各自保留成员和工作目录。 |
| 让已经在运行的智能体加入本组 | [接入已有会话][sessions]，可以来自本机或已配对的电脑。 |

新成员能看到本次共享以来的群消息。同一台电脑上的本组智能体共用一份共享文件夹。首次同步从已提交的文件开始。之后只有共享文件夹里的改动会同步，包括删除文件。群主的原项目目录保持独立。[了解共享范围][shared]

## 智能体与会话

**由 4C 启动。** 在「添加智能体」里选择已安装的运行时。4C 使用你自己的智能体账号，管理进程并为支持的命令行工具配置 MCP。首次启动需要确认项目信任时，请打开该智能体的终端操作。[运行时设置][runtimes]

**接入已有会话。** 支持自行启动的 Codex、Claude Code、Pi 和 OpenCode V2。先启用集成，重新加载会话，再把它加入群。工具审批仍由原应用处理。只有通过 4C 发送的内容会进入群聊。该功能仍在实验阶段。[设置与限制][sessions]

<details>
<summary>支持的运行时和命令行 ID</summary>

| CCCC 的运行方式 | 运行时（`--runtime` id） |
|---|---|
| 原生终端 + CCCC 管理的会话 | Claude Code（`claude`）、Codex CLI（`codex`）、Grok Build（`grok`）、OpenCode V2 2.1.4+（`opencode`）、Kilo Code（`kilo`）、Hermes（`hermes`，也可只用 ACP） |
| 原生终端或官方 ACP | GitHub Copilot（`copilot`）、Devin（`devin`）、Kiro（`kiro`）、Antigravity（`antigravity`）、Droid（`droid`）、Auggie（`auggie`）、Kimi Code（`kimi`）、Qoder CLI 1.1.101+（`qoder`）、Mistral Vibe 3.1.5+（`vibe`） |
| 原生终端 | Cline（`cline`）、Amp（`amp`） |
| 结构化协议，无终端 | Pi 1.1.0+（`pi`）、DeepSeek Harness（`deepseek`，开发者预览） |
| Web 模型 | ChatGPT Web（`web_model`）、ChatGPT Dots（`chatgpt_dots`）、Grok Bot Web Model（`grok_web_model`） |
| 任意命令 | `custom` |

用 `cccc runtime list` 查看本机可用的运行时。首次使用 DeepSeek Harness 前，请运行 `cccc setup --runtime deepseek`。支持的模式、依赖和 MCP 设置见[运行时指南][runtimes]。

</details>

## 离开电脑后继续协作

- **手机**可以通过可信网络或 HTTPS 隧道使用[网页端][web]。允许远程访问前，先设置管理员访问令牌。
- **聊天应用**可以接入 Telegram、Slack、Discord、Mattermost、飞书、钉钉、企业微信和微信。[配置消息桥接][im]
- **Chet** 可以跨组查看进度，也支持语音对话。[使用 Chet][chet]

## 安全

命令行版将数据保存在 `CCCC_HOME`，默认是 `~/.cccc/`。网页管理员可以控制主机上的智能体。后台进程的 IPC 接口只供本机使用。请将凭据放在仓库之外。模型服务和消息渠道可能会收到你发送的内容。处理敏感文件前，请检查[默认审批设置][autonomy]。[报告安全问题](SECURITY.md)

## 升级

运行 `cccc update --check` 查看新版本，用 `cccc update` 更新命令行和网页端。保留原有的 `CCCC_HOME`。桌面版请单独下载新版 DMG。[升级指南][upgrade]

## 参考资料

[网页端][web] · [CLI 参考][cli-ref] · [MCP 命令][mcp] · [架构][arch] · [常见问题][faq] · [发布说明][notes]

<details>
<summary>CLI 常用命令</summary>

```bash
cccc                         # daemon + Web UI，带状态面板（cccc --headless 则不带）
cccc doctor                  # 检查安装和运行环境
cccc daemon status           # 另有：start、stop

cccc attach .                # 为当前文件夹创建工作组
cccc groups                  # 列出工作组；cccc use <group_id> 切换当前工作组
cccc group start             # 启动工作组的智能体（另有：stop）

cccc actor add <agent_id> --runtime <runtime>   # CLI 中智能体称为 "actor"
cccc actor restart <agent_id>                   # 另有：start、stop；cccc actor list

cccc sessions enable --runtime codex            # 或 claude、pi、opencode
cccc sessions list
cccc sessions join --group <group_id> --sources <source_id>
cccc sessions node host                         # 配对另一台电脑的原生会话（另有：connect、status、stop、revoke）

cccc send "Please coordinate the next step." --to "@foreman"
cccc tracked-send "Implement the feature." --to <agent_id> --title "Feature" --outcome "Done and validated"
cccc reply <event_id> "Thanks, that looks good."
cccc tail -n 50 -f           # 实时查看工作组账本
cccc inbox --actor-id <agent_id>   # 读取并消费该智能体的下一批邮件

cccc runtime list            # 本机可用的运行时（--all 会包括 custom）
cccc setup --runtime <id>    # 显式准备某个运行时的 MCP 配置
cccc im start                # 另有：stop、status
```

</details>

<details>
<summary>源码构建、Docker 和开发集成</summary>

需要 Rust 1.91 及以上版本和 Node.js 24（含 npm）。打包脚本还需要 Python 3.11 及以上版本。Mac 桌面版有独立的[构建说明][mac-guide]。

```sh
git clone https://github.com/dweb-channel/4c.git
cd 4c
./scripts/build_package.sh
./target/release/cccc --version
```

使用 Docker 时，在 [docker/](docker/) 目录运行 `docker compose up -d`。通过 [Python、TypeScript 或 Rust SDK][sdk] 可以连接已有实例。[开发文档][integration]

</details>

---

[问题反馈][issues] · [参与贡献](CONTRIBUTING.md) · [Discord][discord] · [Telegram][telegram] · [Apache 2.0](LICENSE)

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
