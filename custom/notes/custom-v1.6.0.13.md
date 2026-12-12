Thirteenth enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. 外部接入 no longer assumes any network design: the AI listener binds whatever address you name, and protects itself wherever it is reachable from. This release also completes the public-exposure review (gate G-P), with the hardening it called for.

## Upstream functionality (unchanged)

- Same schema (15) as v1.6.0 and custom.1–12. No migration runs.
- The public status page, the official Linux agent, `/agent/{arch}`, its signature check and `install.sh` are unchanged.
- The main listener is upstream's again: the AI listener has its own accept loop.
- Nothing changes on any node because the hub is upgraded.

## 外部接入 without network assumptions

- **Any listening address.** `--ai-listen` accepts any address, a wildcard included, with or without `--ai-allow-peer`. It is still **off by default**, and still switched off until 外部接入 → 启用.
- **`--ai-allow-peer` is optional** defence in depth on the TCP peer. Existing allow-lists keep working unchanged.
- **The hub never assumes** a VPN, an interface name, a firewall or a reverse proxy. It never reads a forwarded header.
- **Who does what.** The hub does authentication, permissions, limits and logging. Firewalls, VPNs, proxies and HTTPS belong to the deployment. `custom/AI.md`, "部署方式", describes five supported scenarios:
  1. a provider firewall;
  2. a VPN or overlay network;
  3. an HTTPS reverse proxy;
  4. a host firewall;
  5. local access.
- **The examples are optional.** The firewall script and its units moved to `custom/examples/ai-firewall/` and now require `AI_IFACE` to be set; copies already installed on a host keep working. Tested nginx and Caddy configurations are in `custom/examples/ai-proxy/`.
- **Credentials no longer have a network "reach".** They are defined by protocols, nodes, scopes, expiry, rate and revocation.
- **Generic static-token MCP.** Assistants in a vendor's cloud, such as Grok Bot and the xAI API, connect through an HTTPS reverse proxy. A bare `mai_…` value in `Authorization` is accepted as well as `Bearer mai_…`. OAuth (ChatGPT and similar) is custom.14.
- **外部接入 shows each setting separately:**
  - 监听地址;
  - 来源限制;
  - 连接地址;
  - 允许的主机名, with a warning when the connection URL's host name is not listed;
  - 凭据.

## Credentials from custom.12

- **Every existing credential keeps custom.12's network boundary until you confirm it.** It is still served wherever custom.12 served it: a wildcard with `--ai-allow-peer`, or a specific address.
- **Outside that boundary it is refused (`403`, logged)** until you confirm it. Example: a wildcard without `--ai-allow-peer`.
- **外部接入 marks these credentials 待确认.** 确认 keeps the secret and is recorded in the access log. Reissuing works too.
- **Rollback to custom.12 needs no data change.** Credentials issued or confirmed by custom.13 still carry what custom.12 requires. Tested both ways with the published custom.12 image.

## Hardening from the public-exposure review

- **Its own runtime.** The AI listener runs on two worker threads at a lower scheduling priority (nice +10), so monitoring's threads go first when the CPU is contended.
- **Connection limits:**
  - 256 connections in all, 32 from one address;
  - request heads within 10 s, at most 16 KiB and 64 fields;
  - a connection lives at most 300 s;
  - HTTP/1.1 only.
- **Request bodies.** An MCP body is read only after authentication, whole and under its 64 KiB limit. A client that stops sending gets `400`, not rmcp's `500`; this was found by the new socket fuzzer.
- **The shared rate limit.** A credential past its own rate no longer spends the global allowance the other assistants share.
- **No database lock per request.** `ai_config` is held in memory; every AI request, refused ones included, used to take the database connection's lock to read it.
- **Lockout bookkeeping is cheaper.** The unknown-token lockout's bookkeeping is pruned at most once a second instead of on every refusal.
- **Panic-prone constructs are forbidden in `src/ai/`.** No `unwrap`, `expect`, `panic!`, indexing or string slicing, enforced by clippy.

## Measured

MEASURED-PLACEHOLDER

## Known limitations and remaining risks

RISKS-PLACEHOLDER

## Tested

TESTED-PLACEHOLDER

## Agents in this release (unchanged from custom.9–12)

- **Bundled Windows agent:** [`custom-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.2), SHA-256 `49551acfa34be8fa5bd8fdec45fe270853e542442d9941c6ec4a4cd9b923bb2d`.
- **Relayed Linux 增强版:** [`custom-linux-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-linux-v1.3.0.2), signed offline with key `c826f2eb00a37af9`.
- No agent release was made for this change.

## Upgrade and rollback

- **Upgrade:** a drop-in image change; see `custom/DEPLOYMENT.md`. Your current `--ai-*` options keep working as they are.
- **Roll back to custom.12:** change the image in place. custom.12 needs `--ai-allow-peer` on a wildcard `--ai-listen`. Nodes are unaffected.
