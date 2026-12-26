# Self-Hosted Blind Relay (`cccc relay serve`)

CCCC supports remote companion access through a stateless, zero-knowledge blind
relay server paired with X25519 + AES-256-GCM end-to-end encryption (E2EE).

## Security Model

- **Zero plaintext on the relay**: HTTP method, path, query string, companion
  credentials, and request/response bodies are encrypted between the client and
  your CCCC host with per-request ephemeral X25519 keys (forward secrecy).
- **Host identity verification**: your host connects outbound to `/v1/host/connect`
  and proves ownership of its `host_id` using its Ed25519 identity key.
- **Zero local-admin escalation**: decrypted relayed requests are dispatched into
  the host Web router as non-loopback requests and must pass standard companion
  device signature, scope, and group-isolation checks.
- **Zero persistence on the relay**: the relay stores nothing on disk and never
  logs ciphertexts or business payloads.

## 1. Run the Blind Relay Server

On any public server (e.g. a small Linux VPS), set a strong shared relay token
and start the relay using the same `cccc` binary:

```bash
export CCCC_RELAY_TOKEN="<generate-a-long-random-token>"
cccc relay serve --listen 127.0.0.1:8787 --auth-token-env CCCC_RELAY_TOKEN
```

Verify health locally:

```bash
curl http://127.0.0.1:8787/healthz
# {"ok":true,"connected_hosts":0}
```

## 2. HTTPS Reverse Proxy (Caddy Example)

Always terminate TLS in front of `cccc relay serve` so the shared relay token
and WebSocket tunnel travel over HTTPS/WSS.

```caddyfile
relay.example.com {
    reverse_proxy 127.0.0.1:8787 {
        flush_interval -1
    }
}
```

`flush_interval -1` ensures SSE wake events (`/v1/relay/{host_id}/events`) stream
immediately without buffering.

## 3. systemd Service Example

Store the token in an owner-only environment file (`/etc/cccc-relay.env`, mode
`0600`):

```ini
CCCC_RELAY_TOKEN=<generate-a-long-random-token>
```

Unit file (`/etc/systemd/system/cccc-relay.service`):

```ini
[Unit]
Description=CCCC Blind Relay Server
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=cccc
EnvironmentFile=/etc/cccc-relay.env
ExecStart=/usr/local/bin/cccc relay serve --listen 127.0.0.1:8787 --auth-token-env CCCC_RELAY_TOKEN
Restart=always
RestartSec=3

[Install]
WantedBy=multi-user.target
```

Enable and start:

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now cccc-relay
```

## 4. Connect Your CCCC Host

Configure the relay via Web Settings or the admin API (`PUT /api/v1/relay/settings`):

```json
{
  "enabled": true,
  "relay_url": "https://relay.example.com",
  "auth_token": "<same-relay-token>",
  "e2ee_enabled": true
}
```

- Configuration is saved to `$CCCC_HOME/relay.yaml` (`0600`) and the host's
  X25519 keypair is generated automatically at `$CCCC_HOME/relay_e2ee.key` (`0600`).
- Newly generated companion pairing QR codes automatically include `relay_url`
  and `host_e2ee_public_key`, even if your local CCCC Web server stays bound
  strictly to `127.0.0.1`.
