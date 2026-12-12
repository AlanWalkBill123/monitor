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
- **Generic static-token MCP.** Assistants in a vendor's cloud, such as Grok Bot and the xAI API, connect through an HTTPS reverse proxy. `Authorization: Bearer mai_…` remains the documented form. For clients that cannot add a scheme, a bare value is accepted only if it is exactly a Monitor token (`mai_` and 43 base64url characters), and then passes exactly the same authentication and authorization checks. OAuth (ChatGPT and similar) is custom.14.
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

Musl release builds, 500 nodes, a 2-vCPU KVM guest; inspections ran back to back throughout; attackers in separate low-priority processes; medians of three rounds. Full table: `custom/AI.md`, "公网暴露评审".

- **Unauthenticated floods** do not affect monitoring's correctness or responsiveness:
  - no error on the main listener, and the hub stayed up;
  - inspection 1.39× its baseline at 2,700 unknown-token requests a second, and 1.33× at 3,400 malformed requests a second;
  - custom.13 absorbs about 45 % more requests a second than custom.12, at about 40 % less CPU per refusal.
- **Combined attack** (floods and slowloris), custom.12 → custom.13:
  - inspection 1.76× → 1.58×;
  - peak RSS 65 → 31 MiB;
  - open descriptors 1,535 → 72;
  - a legitimate assistant answered 52 → 136 times.
- **Valid credentials ignoring 429, at 10× the default global limit:** inspection 2.07×. This is load the hub actually serves; keep the default global limit for public exposure.
- **Idle cost:** +0.3 MiB RSS. Binary +36 KiB (amd64, 11,473,552 B).

## Known limitations and remaining risks

- **Public exposure is accepted only through an HTTPS reverse proxy**, under the conditions in `custom/AI.md`, "公网暴露评审". **Direct plain-HTTP exposure to the Internet is not safe and did not pass the review:** the token would cross the network in the clear, and slow clients from many addresses can deny the AI listener.
- **Distributed slow clients.** Slow or idle connections from many addresses (measured: 50 × 30) fill the AI listener's 256 slots and deny it to legitimate assistants while they last. Monitoring is unaffected. A proxy that reads whole requests before forwarding, or the network, must absorb them.
- **Reverse-proxied clients share the proxy's address**: on the hub they share one 32-connection limit (past it the proxy's next request fails with `502`) and one unknown-token lockout, and the access log shows the proxy's address (the proxy's log has the client's). Per-client limits belong in the proxy.
- **Valid-credential load.** Valid requests are real work: clients ignoring `429` at 10× the default global limit slowed inspection 2.07×. Keep the global limit at the default (300/min) or lower for public exposure.
- **Same process.** `panic = "abort"` stays. A panic anywhere stops monitoring until the container restarts. The risk is reduced by the lints and fuzzing, not removed. A separate process was evaluated and not needed by the evidence.
- **Snapshot rollbacks** still revive old credentials until 全部作废.
- **Benchmark limitations.** One 2-vCPU KVM guest, 500 synthetic nodes, attackers on the same machine, 40 s per scenario, three rounds for floods and one run for the slowloris scenarios, no reverse proxy in the measured path. Results elsewhere may differ.
- **Not tested here:**
  - real xAI and Grok traffic (it needs a public deployment);
  - the Codex and Grok command-line clients;
  - loads longer than 40 s per scenario;
  - one-vCPU hosts;
  - real Internet latency and packet loss, and fleets larger than 500 nodes.

## Tested

- **custom-ci** on the final commit: Rust and panel checks, including the AI suite (58 tests). The suite covers:
  - listener separation, authentication, scopes and nodes, the secrets scan, restores and limits, as in custom.12;
  - in addition:
    - the custom.12 credential boundary and confirmation;
    - the rate order;
    - the bare token: accepted only in the exact Monitor format, and checked like a `Bearer` one (unknown, revoked, malformed);
    - real-socket tests of the connection caps, head timeouts (silent, half-sent, idle and trickled), header limits, an HTTP/2 preface, the optional peer check and forwarded-header spoofing;
    - 1,500 seeded router inputs and 600 malformed-HTTP connections.
- **The review run:** 100,000 router-level inputs and 25,000 malformed-HTTP connections, with no 500 and no panic.
- **custom-ai-isolation**, on disposable runners and a KVM guest:
  - no source restriction;
  - `--ai-allow-peer` alone;
  - the example firewall rule on an interface named `ov0`, on both Docker backends and in both modes;
  - IPv4 and IPv6;
  - restarts and real reboots;
  - the interface removed and restored;
  - nginx and Caddy with TLS, built from the shipped examples;
  - custom.12's published image to custom.13 and back on one volume;
  - every restore path.
- **custom-build:** binaries and images for amd64 and arm64.
- **custom-windows-e2e:** the bundled Windows agent against the hub.

## Agents in this release (unchanged from custom.9–12)

- **Bundled Windows agent:** [`custom-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.2), SHA-256 `49551acfa34be8fa5bd8fdec45fe270853e542442d9941c6ec4a4cd9b923bb2d`.
- **Relayed Linux 增强版:** [`custom-linux-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-linux-v1.3.0.2), signed offline with key `c826f2eb00a37af9`.
- No agent release was made for this change.

## Upgrade and rollback

- **Upgrade:** a drop-in image change; see `custom/DEPLOYMENT.md`. Your current `--ai-*` options keep working as they are.
- **Roll back to custom.12:** change the image in place. custom.12 needs `--ai-allow-peer` on a wildcard `--ai-listen`. Nodes are unaffected.
