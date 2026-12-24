# 多个 Chet

Status: accepted（2026-12-24）。

## 背景

Chet 原来只有一个：固定的目录、设置、会话和对话记录。用户需要多个各有性格和记忆的全局助手。

## 决策

- 原来的 Chet 保持原样：目录、对话、语音、无人值守和 `@chet` 都不变，也不进名单。
- 新增的 Chet 记在 `state/chets/registry.json`，由带锁的单文件维护，最多 32 个。ID 由名字得出，
  创建后不变，也不复用；改名只改显示名。
- 每个新 Chet 有自己的目录 `chets/<id>/`（`SOUL.md`、`MEMORY.md`、`skills/` 等，与第一个相同），
  私有状态在 `state/chets/<id>/`，密钥在 `state/secrets/chets/<id>.json`。
- “是哪个 Chet”由 `HomeLayout::for_chet(id)` 携带，核心函数据此找到各自的文件。守护进程的请求带
  `chet` 参数，`DaemonClient` 从 `HomeLayout` 自动填写。参数指向的 Chet 不存在时返回
  `chet_not_found`，不会退回第一个 Chet。
- 每个 Chet 各有一个会话持有进程，启停、重启和升级保留互不影响。新增的 Chet 在用户打开它或给它
  发消息时才启动；打开网页不会把它们全部拉起。
- Web 用 `/api/v1/chets/{id}/…` 复用第一个 Chet 的处理函数，只替换状态；仅管理员可用。
- 删除会停止会话、移出名单并删掉它的私有环境变量；目录和对话保留。

## 目前不含

新增的 Chet 不接语音、无人值守、工作组 `@名字` 和 IM 私聊。它们发到工作组的消息以用户身份发出，
回复也给用户。
