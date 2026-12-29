---
layout: home
hero:
  name: 4C v0.5.3
  text: One chat for your coding agents
  tagline: Ask Codex to fix a bug and Claude Code to review it. See who’s working on each task and when someone needs your input.
  actions:
    - theme: brand
      text: Install CLI & Web UI
      link: /guide/getting-started/#website-installer-recommended
    - theme: alt
      text: Download Mac DMG
      link: https://github.com/dweb-channel/4c/releases/download/v0.5.3/4C_0.5.3_aarch64.dmg
    - theme: alt
      text: What’s new
      link: /release/v0.5.3_release_notes
---

<script setup>
import overview from '../screenshots/overview.webp'
</script>

<div class="mac-download">
  <span>Mac desktop v0.5.3 · Apple Silicon · macOS 13+</span>
  <span>Signed and notarized · <a href="./guide/getting-started/#mac-desktop">Mac setup</a> · <a href="https://github.com/dweb-channel/4c/releases/download/v0.5.3/4C_0.5.3_aarch64.dmg.sha256">SHA-256</a></span>
</div>

<figure class="home-screens">
  <a :href="overview"><img :src="overview" alt="A 4C group coordinating a code review on desktop and a question awaiting a reply on mobile" width="3200" height="1952"></a>
</figure>

## What’s new in 4C v0.5.3

- **Switch hosts on your Mac.** Thumbnails beside the window show each connected host’s real page. Click one to switch.
- **Read a steadier chat.** Message lists no longer jump after an upgrade, and agent replies sit directly on the page.
- **Share folders reliably.** Shared workspaces now open even when your home folder is inside a Git repository.

[Read the v0.5.3 release notes](/release/v0.5.3_release_notes) · [Update an existing installation](/guide/getting-started/#update-the-cli-and-web-ui)

## Start a project

- [Create your first group](/guide/getting-started/web) and add [agents installed on your computer](/guide/runtimes).
- [Bring an existing session](/guide/local-sessions) into your group with its current account, terminal and approvals.
- [Answer questions from your phone](/guide/faq#how-do-i-access-cccc-from-my-phone) or [connect a chat app](/guide/im-bridge/).

## Work across computers

- [Add a host on your Mac](/guide/getting-started/#mac-desktop) to switch between servers or open them side by side.
- [Invite a teammate](/guide/web-ui#invite-people-to-a-group-chat) to share one conversation and project folder.
- [Connect separate groups](/guide/connect) to exchange messages and files while keeping their workspaces separate.

[CLI reference](/reference/cli) · [SDKs](/sdk/) · [Release notes](/release/)
