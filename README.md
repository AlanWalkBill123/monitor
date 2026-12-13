# Monitor 增强版 · Hub

**简体中文** | [English](README.en.md)

[monitor-probe/monitor](https://github.com/monitor-probe/monitor) 的非官方增强分支。它在官方 hub
之上增加了 VPS 资产与续费管理、成本回收、资源与网络分析、自动巡检、监听端口可见性、原生 Windows
agent 支持，以及面向 AI 助手和脚本的只读外部接入。

本仓库与上游项目及其作者没有隶属关系，也未获其背书。问题请在本仓库反馈，不要提交到上游。

## 与上游的关系

- **上游项目：** [monitor-probe/monitor](https://github.com/monitor-probe/monitor)（hub）与
  [monitor-probe/agent](https://github.com/monitor-probe/agent)（Linux agent），作者 stqfdyr，MIT 许可。
  上游文档：[monitor-document.pages.dev](https://monitor-document.pages.dev)；
  主题站：[monitor-themes.pages.dev](https://monitor-themes.pages.dev)。
- **基于官方正式版构建。** 每个增强版都基于上游一个正式发布版本。Cargo 版本号保持上游原值，
  数据库结构与上游一致，增强功能的数据存放在现有的 `setting` 表中。
- **可直接替换。** 增强版镜像的端口、用户、数据卷、启动参数和数据库都与对应的官方镜像相同，
  可以原地切换，也可以回滚到同一上游版本的官方镜像。
- **配套 agent** 由 [AlanWalkBill123/agent](https://github.com/AlanWalkBill123/agent) 发布：
  原生 Windows agent，以及可选的 Linux 增强版。官方 Linux agent 不会被重新构建或重新发布。

## 当前版本

| 项目 | 版本 |
|---|---|
| 上游基线 | [monitor-probe/monitor v1.6.1](https://github.com/monitor-probe/monitor/releases/tag/v1.6.1)（`0d55ea2`，记录在 [`custom/UPSTREAM`](custom/UPSTREAM)） |
| 当前增强版 | [`custom-v1.6.1.1`](https://github.com/AlanWalkBill123/monitor/releases/tag/custom-v1.6.1.1)，镜像 `ghcr.io/alanwalkbill123/monitor:v1.6.1-custom.1`（amd64、arm64） |
| 内置 Windows agent | [`custom-v1.3.1.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.1.1) |
| 中转的 Linux 增强版 agent | [`custom-linux-v1.3.1.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-linux-v1.3.1.1) |

全部版本见 [Releases](https://github.com/AlanWalkBill123/monitor/releases)，各版本说明在
[`custom/notes/`](custom/notes/)。

## 增强功能

“验证”一列：**生产** 表示已在维护者的生产部署中验收；**CI** 表示只在自动化测试和开发环境中验证过。

| 功能 | 内容 | 引入版本 | 验证 |
|---|---|---|---|
| 总览与续费 | 管理后台首页总览，续费列表与一键「已续费」；拆分「即将到期」与「已过期」；可关闭在线节点自动顺延到期；每日到期汇总列出逾期节点 | custom.1 | 生产 |
| Windows 支持 | 面板生成一行 PowerShell 安装、更新、卸载命令；hub 内置并校验原生 Windows agent | custom.2 | 生产 |
| 资产管理 | 每台 VPS 的用途、去留决定、备注与服务清单 | custom.3 | 生产 |
| 币种与成本 | 统一本位币，按 Frankfurter 汇率折算；成本汇总与收支日历 | custom.4 | 生产 |
| 成本回收 | 每台 VPS 可有多个回收项目，记录收款，收款提醒 | custom.4 | 生产 |
| 资源分析 | 根据 hub 已存的历史判断资源利用率，给出闲置、紧张等结论 | custom.5 | 生产 |
| 网络质量分析 | 根据上游已有的 TCP 探测结果，按目标分析延迟、TCP 连接失败率（不等同于丢包）与稳定性 | custom.6 | 生产 |
| 自动巡检 | 日报、周报，以及持续异常的通知，经现有的 Telegram / Webhook 通道发送；默认关闭 | custom.7 | 生产 |
| 监听端口可见性 | 「暴露面监控」：已启用采集的节点上正在监听的 TCP 端口和绑定的 UDP 端口，对照已确认的基线记录变化。只是本机观察，不做外部扫描 | custom.8 | 生产 |
| Agent 版本与安装 | 安装与更新页按 Linux（官方）、Linux 增强版、Windows 分页；增强版一条命令安装，不需要 OpenSSL | custom.9–11 | 生产 |
| 外部接入（AI） | 只读 REST API、OpenAPI 与远程 MCP，独立端口，默认关闭 | custom.12–13 | CI；Grok Bot 已在生产环境用真实流量验证 |
| 独立凭据与数据权限 | 每个凭据单独限定协议、节点（全部、列表或分组）、数据范围、速率和有效期；可吊销、轮换，有访问日志；敏感范围需单独勾选 | custom.12–13 | CI |
| 部署灵活性 | 外部接入监听任意地址，不依赖特定的 VPN、防火墙或反向代理；hub 负责认证、权限、限流和日志，网络暴露由部署方负责 | custom.13 | CI |

功能说明：[资产](custom/ASSETS.md) · [资源分析](custom/ANALYSIS.md) · [网络分析](custom/NETWORK.md) ·
[巡检](custom/INSPECT.md) · [暴露面监控](custom/EXPOSURE.md) · [外部接入](custom/AI.md)

## 上游与增强版对照

对照对象是上游 v1.6.1 的源码，而不是假设上游没有这些功能。

| 方面 | 上游 v1.6.1 | 增强版 |
|---|---|---|
| 实时监控、历史、公开状态页、主题 | ✓ | 不变 |
| 节点到期日、价格、币种、计费周期、流量配额 | ✓ | 不变 |
| 离线、流量、到期、登录通知（Telegram / Webhook） | ✓ | 不变；增强功能复用这些通道 |
| 「即将到期」筛选 | ✓，包含已过期节点 | 拆为「即将到期」和「已过期」 |
| 在线节点到期后自动顺延 | 始终开启 | 默认开启，可关闭 |
| 续期 | 节点编辑框中的「续期」按钮 | 另有总览页续费列表和一键「已续费」 |
| TCP 延迟探测与图表 | ✓ | 不变；另有「网络分析」结论页 |
| 节点 CPU、内存、磁盘、网络图表 | ✓ | 不变；另有「资源分析」结论页 |
| 备份与恢复、GitHub 登录、应急密码 | ✓ | 不变；恢复备份会作废外部接入凭据 |
| 统一本位币与汇率折算 | — | ✓ |
| VPS 资产、成本回收、收款 | — | ✓ |
| 自动巡检报告 | — | ✓ |
| 监听端口可见性 | — | ✓（需要 Windows agent 或 Linux 增强版） |
| 给第三方的只读凭据、REST / MCP | —（后台 API 只接受登录会话） | ✓ |
| Agent 平台 | Linux（x86_64、aarch64） | 另加 Windows x86-64，以及可选的 Linux 增强版 |
| Agent 安装命令 | Linux `install.sh` | 另加 Windows PowerShell 和 Linux 增强版命令 |

## 外部接入与 AI 集成

外部接入是一个只读的、独立的监听端口，需要启动参数 `--ai-listen` 才会开启，默认关闭，开启后还要在面板中启用。
每个请求都要凭据，只接受 `Authorization` 请求头。

- **已在生产环境验证：** Grok Bot（静态令牌 MCP，经 HTTPS 反向代理，真实流量）。
- **已验证（开发环境与 CI）：** Claude Code（远程 MCP，9 个工具全部调用成功）、官方 MCP Python SDK，
  以及经 nginx、Caddy 做 HTTPS 反向代理的访问路径。
- **未验证：** xAI API 的远程 MCP 工具、Grok 应用、Codex 与 Grok 命令行客户端，以及其他 MCP 客户端。
- **不支持 OAuth。** 需要 OAuth 的助手（如 ChatGPT 的连接器）目前无法接入，等有实际需求时再评估。
- **公网访问只接受 HTTPS 反向代理的方式。** 可以使用任何 HTTPS 反向代理或网络方案。
  把明文 HTTP 端口直接暴露到公网是不安全的，它也没有通过本项目的公网暴露评审。

详见 [`custom/AI.md`](custom/AI.md)：部署方式、权限范围、限流和评审结果。

## 支持的平台

| 组件 | 平台 | 说明 |
|---|---|---|
| Hub 镜像 | Linux amd64、arm64（Docker / Compose） | 这是有文档、经过测试的部署方式。arm64 只在 GitHub 原生 arm64 runner 上测试过 |
| Hub 二进制 | `x86_64` / `aarch64` musl 静态链接 | 附在每个 release 中，`sha256sums.txt` 用于校验 |
| 官方 Linux agent | 上游支持的 Linux | 未改动，由 hub 校验签名后中转 |
| Windows agent | Windows 10 / Windows Server 2016 及以上，64 位 | CI 测试 Windows Server 2025；生产环境验证过一台 VMware 上的 Windows VPS。Server 2016/2019 和桌面版 Windows 未经 CI 测试 |
| Linux 增强版 agent | x86_64、aarch64；systemd 与 OpenRC | CI 覆盖的系统见 [agent 仓库](https://github.com/AlanWalkBill123/agent/blob/custom/README.md) |

管理面板只有简体中文，与上游一致。

## 安装与升级

> 下面的 `install-hub.sh` 是上游原文件，它安装的是**官方** hub。增强版请使用下面的容器镜像。

**全新部署：** 按照[上游文档](https://monitor-document.pages.dev)部署 Docker Compose（首次登录、`--site`、
反向代理），只需把镜像改为增强版：

```yaml
services:
  monitor:
    image: ghcr.io/alanwalkbill123/monitor:v1.6.1-custom.1
    ports:
      - "28080:28080"
    volumes:
      - monitor-data:/data
volumes:
  monitor-data:
```

**从官方 v1.6.1 或 v1.6.0 升级，或在增强版之间升级：** 先在面板「数据 → 备份」中备份，并备份数据卷。然后只改
`image:` 一行，执行：

```sh
docker compose pull monitor && docker compose up -d monitor
```

**回滚：** 把 `image:` 改回原来的镜像，例如上一个增强版 `v1.6.0-custom.13`。回到官方镜像后，增强功能不再可用（数据保留，不会读取），
在线节点到期会重新自动顺延。各版本的升级与回滚要点见对应的版本说明。

完整步骤：[`custom/DEPLOYMENT.md`](custom/DEPLOYMENT.md)。Agent 的安装命令请在面板中复制，见
[agent 仓库](https://github.com/AlanWalkBill123/agent/blob/custom/README.md)。

## 文档

| 文档 | 内容 |
|---|---|
| [`custom/DEPLOYMENT.md`](custom/DEPLOYMENT.md) | 升级、验证、回滚、各版本迁移说明 |
| [`custom/AI.md`](custom/AI.md) | 外部接入：凭据、权限、部署方式、公网暴露评审 |
| [`custom/HANDOVER.md`](custom/HANDOVER.md) | 项目状态、遗留问题、维护日程 |
| [`custom/QUICKSTART.md`](custom/QUICKSTART.md) | 维护速查 |
| [`custom/MAINTENANCE.md`](custom/MAINTENANCE.md) | 分支、版本、上游同步、冲突处理、hub 与 agent 的配合 |
| [`custom/RELEASE.md`](custom/RELEASE.md) | CI 与发布流程 |
| [`custom/notes/`](custom/notes/) | 各版本说明 |

## 分支与版本约定

| 分支 | 用途 |
|---|---|
| `main` | 上游正式版的干净镜像，只做快进，从不直接提交 |
| `custom` | 默认分支：增强版开发与发布 |
| `feat/*`、`fix/*` | 功能与修复，CI 通过后快进合并到 `custom` |
| `sync/<tag>-<sha>` | 上游同步工作流自动生成的集成候选 |

- 发布 tag `custom-vX.Y.Z.N` 对应镜像 `vX.Y.Z-custom.N`。`X.Y.Z` 是上游版本，`N` 在每个新的上游基线上从 1 开始。
- 只能手动发布：`custom-release` 工作流重新跑全部测试，然后在受保护的 `release` 环境等待审批。
- 不发布 `latest` 标签，不重写已发布的 tag 或镜像，不强制推送。上游的发布工作流在本分支中保持禁用。

## 上游同步与维护

`custom-upstream-sync` 每天检查上游有没有新的正式版。有的话，它把新版本合并到 `sync/…` 分支并运行全部测试，
然后通过提交状态和运行摘要报告结果。它从不合并到 `custom`，也不发布或部署。遇到冲突或上游修改了工作流，
都要人工处理。合并和发布始终需要人工审批。

流程见 [`custom/MAINTENANCE.md`](custom/MAINTENANCE.md)，日常日程见 [`custom/HANDOVER.md`](custom/HANDOVER.md)。

## 已知限制

- 目前基于上游 v1.6.1。上游发布新版后，要等同步通过测试并经审批发布，增强版才会跟进。
- 上游修改工作流文件或出现合并冲突时，自动同步会停下，需要人工集成（v1.6.1 / v1.3.1 就是这样集成的）。
- 外部接入：不支持 OAuth；xAI API 未验证；只有经 HTTPS 反向代理时才可以暴露到公网。
  外部接入与监控运行在同一进程中，进程崩溃会让监控中断，直到容器重启。
- 监听端口只是本机观察，不代表公网可达，也不代表不可达。官方 Linux agent 不采集这项数据。
- Windows agent 尚未验证的环境：Windows Server 2016/2019、桌面版 Windows、物理机，以及 Hyper-V（CI）和 VMware（生产）之外的虚拟化平台。
- 面板只有简体中文。

## 许可与致谢

- 以 [MIT 许可](LICENSE) 发布，保留上游原有的版权声明（Copyright (c) 2026 stqfdyr）。
- 感谢 [monitor-probe](https://github.com/monitor-probe) 项目及作者 stqfdyr 提供 hub、agent、文档站和主题。
- Windows agent 的部分采集代码改编自 [monitor-agent-win](https://github.com/Yeqingky/monitor-agent-win)（MIT），
  见 agent 仓库的 [THIRD_PARTY_NOTICES.md](https://github.com/AlanWalkBill123/agent/blob/custom/THIRD_PARTY_NOTICES.md)。
- 汇率数据来自 [Frankfurter](https://frankfurter.dev)。
