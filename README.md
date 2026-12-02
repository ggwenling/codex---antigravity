# Agent 用量台（Agent Ledger）

本机离线的 Agent Token 账本。不代理模型、不转发请求、不上云，也不保存 Prompt / Response。桌面窗口只显示 Rust 算好的结果。

默认日界是 **Asia/Hong_Kong（UTC+8）**。时区可以改，改完会重算 `local_day` / `local_hour`。

架构基线在 [`docs/architecture-v2.md`](docs/architecture-v2.md)。`head_tail_anchor` 用 TEXT 存 SHA-256，说明在该文档第 10 节。Codex 解析器来自 [person](https://github.com/ggwenling/person) 的 `codex_usage`，差异见 [`docs/codex-port-notes.md`](docs/codex-port-notes.md)。Antigravity 转写目前只记会话活动，见 [`docs/antigravity-schema-checklist.md`](docs/antigravity-schema-checklist.md)。

## Crate

| 路径 | 作用 |
| :--- | :--- |
| `crates/ledger-core` | 归一化 Token、定价目录、SQLite（WAL，`busy_timeout = 1500ms`）、周期 / 趋势 / 拆分 / 53 周热力 / 游标列表 / 检视 DTO |
| `crates/collector-codex` | person 的增量解析、去重、zstd、WSL2 根目录发现；日志 `rate_limits` 记为 `log_snapshot` |
| `crates/collector-antigravity` | 只读扫描官方示例转写路径，`activity_only` |
| `crates/quota-probes` | 探针 trait 和存根。不启动 `codex app-server`，不改第三方配置 |
| `apps/hook-receiver` | `agent-ledger-hook` 直接退出，不写 `settings.json` |
| `apps/ledger-inspect` | 无 UI 的小命令，用来灌夹具并打印 JSON |
| `apps/desktop-tauri` | Tauri 2 工作台。前端只渲染 ViewModel，不重算时区、价格或分页 |

## 界面以后会调用的查询

都在 `ledger_core::Store` 上，金额在读取时按 `pricing.builtin.json` 计算，不把过期单价写进事实表。

- `period_summary`：`today` / `7d` / `30d` / `all`
- `trend`：今天 24 小时，其余按本地日
- `breakdowns`：按工具、按模型
- `heatmap`：53 周 × 7 天（周一起始），同时给出 Token 和请求次数
- `list_requests`：`ts_utc_ms <= as_of`，游标是 `"{ts}\n{event_uid}"`
- `inspect`：单条请求，附带不晚于该时刻的日志额度快照
- `set_listener`：入库批次结束时收到 `LedgerUpdated { revision, affectedDays }`

未定价模型的费用是「未定价」，不是 `$0.00`。只有活动、没有 Token 的记录费用是「—」。有定价时标注 `api_list_equivalent`（API 清单等价），不是订阅账单。

## 打开桌面工作台

需要 Rust 1.83、Node 22，以及系统的 WebKitGTK 4.1（Linux 上是 `libwebkit2gtk-4.1-dev`）。窗口默认 1180×780，最小 900×640。界面文案是中文，浅色 / 深色默认跟随系统，也可以在设置里改。

```text
cd apps/desktop-tauri
npm ci
npm run build
cd ../..
cargo run -p agent-ledger
```

账本文件默认在 `$XDG_DATA_HOME/agent-ledger/ledger.sqlite3`（否则 `~/.local/share/agent-ledger/ledger.sqlite3`）。Windows 用 `%APPDATA%\agent-ledger\ledger.sqlite3`。`AGENT_LEDGER_DB` 可以改这个路径。

空账本里可以「载入随附示例日志」。那是仓库里的样例会话，走真实扫描，不是界面上写死的数字。这一版不探测实时额度：Codex 配额只来自日志里的 `rate_limits` 快照，没有快照就显示离线。Antigravity 只记会话活动。

快捷键：`/` 搜索，`1–4` 切换 Today / 7D / 30D / All，`R` 刷新，`↑↓` 移动请求行，`Esc` 关闭检视或设置。

```text
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
ledger-inspect ingest --db ledger.sqlite3 --codex /path/to/.codex
ledger-inspect summary --db ledger.sqlite3 --period today
```

这台 Linux 环境没有用户的 Windows 机器，也没有真实的 WSL 日志，所以没有测量 Windows 内存占用（工作台 < 180 MB、托盘 < 30 MB 仍是目标，不是这里的实测）。
