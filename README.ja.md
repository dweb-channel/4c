<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/header-ja-dark.webp">
  <img src="assets/readme/header-ja-light.webp" alt="4C：作業はエージェント、決めるのはあなた" width="100%">
</picture>

[English](README.md) · [简体中文](README.zh-CN.md) · **日本語**

# 4C

**複数のコーディングエージェントと、ひとつのチャットで共同作業。**

Codex に修正を、Claude Code にレビューを依頼できます。質問にはスマートフォンから回答でき、会話やタスク、決定事項は自分のホストに残ります。

**[Mac 版をダウンロード · v0.5.3][dmg]** · [SHA-256][sum]<br>
Apple シリコン · macOS 13 以降 · 署名・Apple 公証済み

[CLI と Web UI](#cli-と-web-ui) · [全リリース][all] · [ガイド][docs]

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/product-ja-dark.webp">
  <img src="assets/readme/product-ja-light.webp" alt="iPad と iPhone の 4C：プロジェクトのチャットと、あなたの対応が必要な項目" width="100%">
</picture>

## クイックスタート

### Mac デスクトップ版

[DMG][dmg] を開き、**4C.app** を「アプリケーション」にドラッグして起動します。v0.5.0 をお使いの場合は、一度この DMG からインストールすると、以降はアプリ内で更新できます。

デスクトップ版は、CLI と同じローカルサーバーとグループを使い、必要なときにサーバーを起動します。旧デスクトップ版の独立したグループは、メニューバーの「本机后台 → 独立空间（旧版数据）」から開けます。

メニューバーの「主机 → 添加主机…」（`⌘⇧N`）からホストを追加できます。`⌘1` でこの Mac に戻り、`⌘2`～`⌘9` で別のホストに切り替えます。「管理主机… → 新窗口」で複数のウィンドウを並べられます。[Mac 版ガイド][mac-guide]

### CLI と Web UI

**macOS**（Apple シリコン、macOS 11 以降）または **Linux**（x86-64、glibc 2.28 以降）

```sh
curl -fsSL https://dweb-channel.github.io/4c/install.sh | sh
```

**Windows**（x86-64、CMD または PowerShell）

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://dweb-channel.github.io/4c/install.ps1' | Invoke-Expression"
```

インストール後、新しいターミナルで 4C を起動します。

```sh
cccc
```

ターミナルを開いたまま、[ローカルの Web UI](http://127.0.0.1:8848/) にアクセスします。`cccc doctor` で認識されたエージェントを確認できます。サーバーでは `cccc --headless` で起動できます。

## 最初のタスクを依頼する

1. 4C を実行するマシンに使いたいエージェントをインストールし、ログインします。1 つだけでも、Codex と Claude Code の組み合わせでも始められます。
2. サイドバーで「最初の作業グループを作成」または **＋** を選び、プロジェクトのフォルダーを指定します。「エージェントを追加」で最初に追加したメンバーが取りまとめ役です。次にレビュー担当を追加します。
3. 起動コマンドと権限を確認して「グループを起動」を選びます。一部のランタイムでは既定で承認の確認を省略します。
4. 入力欄の上で `@foreman` を選び、次のような依頼を送ります。

> 失敗したテストを再現してください。1 人が最小限の修正を行い、別のメンバーが差分をレビューしてください。テストコマンドと結果を報告し、公開 API を変更する場合は先に相談してください。

各グループの質問は「あなたの回答待ち」に集まります。個別に依頼する場合はメンバー名を選びます。有効な全員に依頼するときは `@all` を使います。

<details>
<summary>CLI でグループを作成する</summary>

プロジェクトフォルダーで別のターミナルを開きます。既定ではすぐに送信します。返信を追跡するには宛先を個別に指定して `--mode request-reply` を、後で読んでもらうには `--mode mail` を使います。

```sh
cccc attach .
cccc actor add lead --runtime codex
cccc actor add reviewer --runtime claude
cccc group start
cccc send "失敗するテストを特定し、修正後に reviewer にレビューを依頼してください。" --to "@foreman"
```

</details>

## 複数のマシンで作業する

| やりたいこと | 操作 |
| --- | --- |
| 別のマシンの 4C を Mac で開く | Mac 版にホストを追加します。グループはホストごとに管理されます。 |
| 共同で同じプロジェクトを編集する | 「グループに招待 → 共有を開始」を選び、相手に招待キーを個別に送ります。相手はサイドバーの「グループチャットに参加」でキーを貼り付けます。既存のグループがあれば先に **＋** を押します。 |
| 別々のグループでメッセージやファイルを交換する | [4C Connect][connect] で「別のグループと接続」を選びます。メンバーと作業フォルダーはそれぞれ独立しています。 |
| 起動済みのエージェントをグループに加える | このマシンまたはペアリング済みのマシンから[既存のセッションを追加][sessions]します。 |

新しいメンバーは共有開始後のメッセージを読めます。各メンバーのエージェントは、その人のマシンで同じ共有フォルダーを使います。初回はコミット済みのファイルを共有します。その後、共有フォルダーで保存・削除した内容が他のメンバーにも反映されます。オーナーの元のプロジェクトは別に保たれます。[共有の範囲][shared]

## エージェントとセッション

**4C から起動する。** 「エージェントを追加」でインストール済みのランタイムを選びます。自分のアカウントを使い、4C が起動と停止を管理し、対応する CLI の MCP を設定します。初回にプロジェクトの信頼確認が必要な場合は、そのエージェントのターミナルを開きます。[ランタイムの設定][runtimes]

**起動済みのセッションを接続する。** Codex、Claude Code、Pi、OpenCode V2 に対応しています。連携を有効にしてセッションを再読み込みし、グループに追加します。アカウントや承認、ターミナルの管理は元のアプリが行います。グループに届くのは 4C で送った内容だけです。この機能は実験段階です。[手順と制限][sessions]

<details>
<summary>対応ランタイムと ID</summary>

| CCCC での動かし方 | ランタイム（`--runtime` の ID） |
|---|---|
| ネイティブ端末 + CCCC が管理するセッション | Claude Code（`claude`）、Codex CLI（`codex`）、Grok Build（`grok`）、OpenCode V2 2.1.4 以降（`opencode`）、Kilo Code（`kilo`）、Hermes（`hermes`、ACP のみも可） |
| ネイティブ端末または公式 ACP | GitHub Copilot（`copilot`）、Devin（`devin`）、Kiro（`kiro`）、Antigravity（`antigravity`）、Droid（`droid`）、Auggie（`auggie`）、Kimi Code（`kimi`）、Qoder CLI 1.1.101 以降（`qoder`）、Mistral Vibe 3.1.5 以降（`vibe`） |
| ネイティブ端末 | Cline（`cline`）、Amp（`amp`） |
| 構造化された接続（端末なし） | Pi 1.1.0 以降（`pi`）、DeepSeek Harness（`deepseek`、開発者プレビュー） |
| Web モデル | ChatGPT Web（`web_model`）、ChatGPT Dots（`chatgpt_dots`）、Grok Bot Web Model（`grok_web_model`） |
| 任意のコマンド | `custom` |

`cccc runtime list` で使用できるランタイムを確認できます。DeepSeek Harness は初回起動前に `cccc setup --runtime deepseek` を実行します。動作モード、依存関係、MCP 設定は[ガイド][runtimes]を参照してください。

</details>

## 外出先で作業する

- **スマートフォン**では信頼できるネットワークか HTTPS トンネルから [Web UI][web] に接続します。リモートアクセスを許可する前に管理者アクセストークンを設定してください。
- **チャット連携**では Telegram、Slack、Discord、Mattermost、Feishu/Lark、DingTalk、WeCom、Weixin を利用できます。[ブリッジ設定][im]
- **Chet** にはグループをまたいだ進捗確認を頼めます。音声通話にも対応しています。[Chet ガイド][chet]

## セキュリティ

CLI 版のデータは `CCCC_HOME`（既定は `~/.cccc/`）に保存されます。Web 管理者はホスト上のエージェントを操作できます。デーモンの IPC は外部に公開せず、認証情報はリポジトリの外に保管してください。送信した内容はモデル提供元や連携サービスに渡ることがあります。機密情報を扱う前に[承認の既定値][autonomy]を確認してください。[脆弱性の報告](SECURITY.md)

## アップデート

`cccc update --check` で確認し、`cccc update` で CLI と Web UI を更新します。既存の `CCCC_HOME` は保持してください。Mac 版は新しい DMG を別途ダウンロードします。[更新ガイド][upgrade]

## リファレンス

[Web UI][web] · [CLI][cli-ref] · [MCP コマンド][mcp] · [アーキテクチャ][arch] · [FAQ][faq] · [リリースノート][notes]

<details>
<summary>CLI 早見表</summary>

```bash
cccc                         # daemon + Web UI とステータスパネル（cccc --headless はパネルなし）
cccc doctor                  # インストールと環境のチェック
cccc daemon status           # ほかに start、stop

cccc attach .                # このフォルダーのグループを作成
cccc groups                  # グループの一覧。cccc use <group_id> でアクティブにする
cccc group start             # グループのエージェントを起動（ほかに stop）

cccc actor add <agent_id> --runtime <runtime>   # CLI ではエージェントは "actor"
cccc actor restart <agent_id>                   # ほかに start、stop。一覧は cccc actor list

cccc sessions enable --runtime codex            # または claude、pi、opencode
cccc sessions list
cccc sessions join --group <group_id> --sources <source_id>
cccc sessions node host                         # 別マシンのネイティブセッションをペアリング（ほかに connect、status、stop、revoke）

cccc send "Please coordinate the next step." --to "@foreman"
cccc tracked-send "Implement the feature." --to <agent_id> --title "Feature" --outcome "Done and validated"
cccc reply <event_id> "Thanks, that looks good."
cccc tail -n 50 -f           # グループの台帳を追いかけて表示
cccc inbox --actor-id <agent_id>   # エージェントの次の Mail バッチを読み取り、消費する

cccc runtime list            # この環境で使えるランタイム（--all で custom も表示）
cccc setup --runtime <id>    # ランタイムの MCP 設定を明示的に準備
cccc im start                # ほかに stop、status
```

</details>

<details>
<summary>ソースからのビルド、Docker、SDK</summary>

Rust 1.91 と Node.js 24（npm を含む）が必要です。アーカイブの作成には Python 3.11 以降も用意します。[Mac 版のビルド手順][mac-guide]

```sh
git clone https://github.com/dweb-channel/4c.git
cd 4c
./scripts/build_package.sh
./target/release/cccc --version
```

Docker では [docker/](docker/) で `docker compose up -d` を実行します。[Python、TypeScript、Rust の SDK][sdk] は起動済みのインスタンスに接続します。[連携ガイド][integration]

</details>

---

[不具合報告][issues] · [開発に参加](CONTRIBUTING.md) · [Discord][discord] · [Telegram][telegram] · [Apache 2.0](LICENSE)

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
