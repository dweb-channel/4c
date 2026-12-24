# Connect 对等通信的局域网直连通道

Status: accepted（2026-12-09），实现中。规范文本已并入 [CCCC Connect v1](../standards/CCCC_CONNECT_V1.md) 的 “LAN peer transport” 一节；实现以标准为准。

## 1. 背景

同账号（以及账号管理的外部 Group 连接）的实例之间，所有 peer 操作（catalog / deliver / receipt / cancel）目前只走一条 HTTP 通道：`binding.remote.public_origin`，也就是 Remote Access 隧道地址（如 `https://d-xxx.cccc.foo`），见 `crates/cccc-daemon/src/connect_transport.rs` 的 `confirm_peer_scoped` / `exchange`。两台机器在同一局域网时，流量也要先出公网隧道再绕回来：延迟高、占隧道带宽，隧道故障时局域网内也无法互通。

仓库里已经有两块可复用的能力：

- `crates/cccc-session-node`：基于 iroh（QUIC），对外公布本机网卡地址（`network::address`），可直连、可打洞，并通过公网 `/relay` 兜底。
- Standalone Direct：用实例 Ed25519 密钥做 TLS 1.3 raw public key 双向认证（`direct_tls.rs`），帧格式是 4 字节长度 + JSON（`direct_channel_frames.rs`）。

## 2. 决策

为非 Direct 的 Connect peer 路由增加一条**可选的 iroh 通道**：

- 能连上就优先走它，局域网内由 iroh 自动选择直连路径；连不上就按原样走 HTTP `public_origin`。
- 授权模型不变：每个请求仍带原有的 `ConnectPeerAuthorization` 签名证明，响应仍由接收方签名，接收方仍走 `connect_peer_receive`。
- **不改账号服务**：节点 ID 直接用实例公钥；地址候选通过一个新的、带双向签名的 peer 操作交换，不进目录。
- Direct 连接、Workbench（浏览器）、Remote Access 的行为都不变。

分两期：

- **一期（本草案）**：只用 iroh 的直连地址（局域网 IP、Tailscale 之类的 VPN 地址、本机回环），不使用 relay。这一期覆盖“同一局域网走直连”的需求。
- **二期（另立草案）**：接入 relay，让 iroh 在 NAT 之间打洞，同时解决 relay 的鉴权（当前 hub relay 只认 session-node 的配对令牌，见 `relay_access.rs`）。

## 3. 设计

### 3.1 节点身份

iroh 的 EndpointId 就是 Ed25519 公钥，所以直接用实例的持久密钥（`InstanceIdentity`）作为 iroh 的 SecretKey，EndpointId 就等于目录里该实例的 `public_key`。Direct 已经在 TLS 1.3 raw public key 上复用了这把密钥，这里沿用同一先例。

- 拨号方用目录里的 `public_key` 当目标 EndpointId，QUIC/TLS 握手本身就证明对端持有该实例私钥。
- 接收方从握手结果里拿到拨号方的 EndpointId，必须等于请求证明里 `source_instance_id` 对应的公钥，否则拒绝。这一项是在原有应用层签名之外多加的一道校验。

### 3.2 地址交换：新的 peer 操作 `transport`

新增第五种 typed operation：

```ts
transport { }   // 请求无参数
// 签名响应 result：
{
  v: 1,
  addresses: string[],   // "ip:port"，最多 16 个；IPv4/IPv6 单播，不含 0.0.0.0、组播、链路本地
  expires_at: string     // 不超过响应时间 + 300 秒
}
```

- 走现有的 HTTP `POST /api/v1/connect/peer`，请求和响应都按现有规则签名，因此地址只会告诉通过鉴权的对端。**不能**放进匿名的 `GET /api/v1/connect/identity`，否则任何人都能查到对方的内网地址。
- 授权按 Read 处理（与 catalog 相同），支持“空 source Group”的实例级同账号调用。Group 粒度的外部连接用它那一对 Group 调用。
- 老版本接收方会以“未知操作”返回签名错误；发送方据此把该对端标记为 `http_only`，10 分钟内不再询问。
- 地址缓存为 `CCCC_HOME/state/connect/transport/<instance_id>.json`（仅所有者可读、原子写入），与 catalog 缓存一样绑定 issuer、账号、本地设备、远端实例和设备。绑定一变就失效。过期或任一绑定变化时，丢弃缓存并重新获取。
- 随 catalog 的刷新节奏（成功后 60 秒）一起刷新，不新增独立的轮询。

### 3.3 线路格式

- ALPN `cccc-connect/1`。每个 peer 请求开一个 QUIC 双向流：先写证明帧（`ConnectPeerAuthorization`，上限 4 KiB），再写操作帧（上限 14 MiB，与 HTTP 请求体一致），然后读回一帧 daemon 响应（内含签名响应）。
- 帧格式与 Direct 相同：4 字节大端长度 + JSON。
- 预算：连接建立 3 秒，单个请求 10 秒，空闲连接 45 秒后关闭。每个对端最多 8 个并发流。
- 接收方先校验证明帧（包括 QUIC 对端密钥），通过后才读操作帧，再按 `{ group_id: operation.target_group_id(), envelope }` 调用 `connect_peer_receive`。授权逻辑一处也不复制，只换一个入口。

### 3.4 路径选择

在 `exchange()` 里，对非 Direct 绑定按以下顺序处理：

1. 有未过期的地址缓存，且对端不在 iroh 冷却期：用 `EndpointAddr(public_key, addresses)` 拨号（只用直连地址，不配 relay）。
2. 连接或请求在 iroh 上失败：判断请求是否可能已经送达。
   - 请求帧没写完：可以安全地马上改走 HTTP。
   - 请求已写出但没拿到响应：返回现有的“结果不确定”，交给 outbox 按现有规则处理（先恢复回执再重试）。**禁止**在同一次调用里再用 HTTP 发一遍。
3. 失败后，该对端进入 iroh 冷却期（30 秒，之后 60 秒、120 秒，最多 300 秒），冷却期内直接走 HTTP。
4. 每个 Home 只有一个 iroh Endpoint，对同一对端复用连接，iroh 会自己维护最优路径。

`confirm_peer_scoped` 的身份挑战在 iroh 路径上可以省掉，因为 QUIC 握手已经证明了对端身份。走 HTTP 时仍照旧执行。

### 3.5 接收端监听

- daemon 持有监听端，生命周期由 daemon 管理（与 hub gateway 一致）。iroh 的实现放在 session-node 这一侧，通过 daemon 里注册的 trait 接入，沿用 `session_node_host` 的依赖倒置方式，daemon 不直接依赖 iroh。
- 只在开关打开、且存在有效的 Connect 成员身份或账号管理的外部 Group 连接时监听。解绑、设备被撤销或停止时关闭监听，并断开现有连接。
- UDP 端口：默认随机端口并持久化（重启后不变，地址缓存才不至于全部失效），也允许管理员固定端口。
- 公布的地址：`local_network::addresses()` 返回的单播地址和回环地址，加上该端口。回环地址让同一主机上的两个 Home 也能互连；QUIC 握手固定了对端密钥，拨到错误的监听端只会握手失败。

### 3.6 开关与状态

- 新配置项 `connect.lan_transport`：`off | on`，默认 `on`（2026-12-24 起，原为 `off`）。
- `connect_status` 每个对端增加 `route: "lan" | "http" | null` 和 `route_checked_at`，Web 的 Connect 面板显示当前走的线路。这只是展示信息，不代表在线，也不授予权限。

## 4. 标准文本

规范文本见 CCCC_CONNECT_V1.md 的 “Peer transport and discovery” 一节及其 “LAN peer transport” 小节。

## 5. 兼容与上线

- 新旧版本混跑：老版本不认识 `transport`，会被标记为只走 HTTP；新版本之间才启用局域网直连。不需要提升账号服务的最低客户端版本，也不需要迁移数据库。
- 局域网通道只是一条额外线路。关掉开关就完全回到现状，没有需要迁移的持久状态（地址缓存可以随时丢弃）。
- 防火墙：macOS 首次监听 UDP 时可能弹出系统防火墙提示，需要写进发布说明和设置页提示。

## 6. 已定事项（2026-12-09）

1. 默认关闭：`connect.lan_transport` 默认为 `off`，由管理员在设置里开启。稳定后再评估改为默认开。**2026-12-24 改为默认开启**：已保存的选择不变，设置读不出来时按关闭处理。
2. 复用实例密钥作为 iroh 节点密钥，与 Direct 的先例一致。
3. 覆盖账号管理的外部 Group 连接，按 Group 对的授权调用 `transport`。

## 7. 验证计划

- 单元测试：`transport` 的签名与过期校验；地址过滤；缓存绑定变化后失效；老版本返回未知操作后标记为只走 HTTP。
- 集成测试：同机两个 Home 走回环地址时，路由显示 `lan`；关闭对端监听后，发送自动回退 HTTP 且只投递一次；在请求帧写出之后断开连接，消息由 outbox 恢复，不出现重复投递。
- 安全测试：QUIC 对端密钥与证明里的 source 不一致时被拒绝；被撤销的设备无法继续使用已建立的 QUIC 连接；匿名请求拿不到地址。
