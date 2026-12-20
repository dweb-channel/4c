# 局域网共享工作区

macOS、Linux、Windows 共用 `cccc shared workspace`。成员直接用 4C 接收项目、编辑并同步草稿。
macOS 和 Linux 发布包内置 [LayerFS 2.0.0](https://github.com/Ephemeral-AI-Lab/layerfs/tree/v2.0.0)。
Windows 群主使用 Git for Windows 在 4C 数据目录中管理独立的裸仓库，不用安装 WSL。Windows 上建议用 NTFS，带执行标记的文件需要卷支持备用数据流。
两端需使用相同版本的 4C。选择能被其他成员直接访问的电脑做群主。
文件走独立 QUIC 端口，默认 UDP 19800，不经过中继。

网页端可从「工作组连接 → 共享」开启项目，复制新邀请。成员加入后，在同一面板选择本机 Agent 开启草稿同步。
选择「用作工作目录」才会修改所选 Agent 的目录。不会重启运行中的 Agent，也不会修改组默认目录。
## 从仓库构建

在仓库根目录按项目要求安装 Rust、Node 和原生编译依赖。两台机器都更新到同一提交后运行以下命令。

```sh
node scripts/prepare_rust_web_assets.mjs --install-deps
cargo build --release --locked -p cccc --bin cccc
```

Windows 从 PowerShell 启动 `.\target\release\cccc.exe web`。使用 Git for Windows 的标准安装目录，命令行也可用 `--git` 指定本地 `git.exe` 的绝对路径。
macOS 和 Linux 从 `./target/release/cccc web` 启动。源码构建要做群主时，可在启动前将 `CCCC_LAYERFS_BIN` 设为 LayerFS 2.0 的绝对路径，或像发布流水线一样在编译时设置 `CCCC_BUNDLED_LAYERFS`。

## 群主准备项目

从已经共享的工作组开始。设置 `GROUP` 为本机组 ID，
`MEMBER_IP` 为获准接入的成员局域网 IPv4。多台电脑可重复传 `--allow`。

用干净目录导入。Git 项目可导出当前提交，这会保留项目说明和构建文件，
不带工作树修改、提交历史或子模块内容。请先确认提交可与全组共享，特别是测试凭据、脚本和配置。
文件名过滤无法识别源码里所有秘密。所有成员都能读取所有草稿。

```sh
owner() { cccc shared workspace --group "$GROUP" "$@"; }
project=$(mktemp -d)
git archive HEAD | tar -xf - -C "$project"
owner init "$project"
owner serve --allow "$MEMBER_IP"
```

## 成员参加

设置 `OWNER` 为群主的局域网 IPv4 和端口。使用本机专用的父目录，放在现有 Git 仓库之外。
`--workspace` 会等待准入并自动把主版本取到新的 `project` 子目录。省略这个选项，入群行为不变。
已在组内的成员可直接用 `fetch main`。下例的 `GROUP` 使用本机入群返回的组 ID。

```sh
cccc shared join --name bob --path "$HOME/team" --workspace "$OWNER" < "$INVITATION_FILE"
member() { cccc shared workspace --group "$GROUP" --owner "$OWNER" "$@"; }
member status
member watch bob-dev "$HOME/team/project"
```

先在组里启用自己的 Agent，例如 `bob-dev`，再运行 `watch`。让 Agent 在这个目录工作。
其余 Agent 用各自的空路径首次启动，例如 `member watch bob-review "$HOME/team/review"`。
一个 Agent 对应一份独立草稿。首次启动后可在原目录用相同命令恢复。
群主的 Agent 同样可以运行 `owner watch`。

保存时只上传变动的文件，连续编辑会合并。正在运行的 `watch` 会输出其他分支的
`workspace.updated` 事件，包含分支、版本、最近一次保存的文件数和路径摘要。
断线期间同一分支的多次变动合并成最近一次提示。需要精确内容时，以取出的版本为准。
Agent 读取工作组详情或收件箱时可通过 `workspace_updates` 查看最近的变动。监听进程不会向聊天发消息，也不会启动其他 Agent 或改写它的工作目录。

```sh
member status bob-dev
member list
member fetch main ./latest
member fetch agent-alice-dev ./review-alice
```

`status` 显示本地版本、公共版本、是否有新版、是否有待同步修改，以及各分支最近一次变更。
`fetch` 只写入新目录。发布后已有目录保持原样，核对新版后再整合本地改动。

## 发布与恢复

群主另开终端，使用相同的函数和变量审阅。仅当草稿与主版本都没有变化才发布。

```sh
base=$(owner fetch main ./published)
draft=$(owner fetch agent-bob-dev ./review)
diff -ru ./published ./review
# 确认改动后单独执行
owner publish agent-bob-dev --at "$draft" --expected "$base"
```

发生冲突时双方草稿都保留。当前不会自动合并或同步删除。移除成员后会阻止后续请求，不能收回已下载的副本。

- 支持 UTF-8 文件名、普通文件、二进制和可执行标记。排除多数隐藏文件、常见构建目录与依赖目录，拒绝链接。导入前请检查内容。
- 不设固定文件数、单文件或项目总容量配额。压缩、解压和版本存储都需要磁盘空间。空间不足时先释放空间再重试。
- 下载复用本组最近的压缩包。同版中断后重试原命令可续传，完整校验通过才解包。若已经入群，使用 `fetch main` 重试。
- 修改大文件会重新传输这个文件。群主暂存分块上传，短时断线可按偏移续传。群主服务重启、暂存过期或文件内容改变后会重新传输。
- 旧的独立入口仍可通过 `cargo build --locked -p cccc --example lan_workspace` 构建，用于隔离验证。
