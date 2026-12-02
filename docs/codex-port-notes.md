# Codex 解析器移植说明

来源：<https://github.com/ggwenling/person> 的 `src-tauri/src/codex_usage/{mod,parser,pricing}.rs` 与 `tests.rs`，以及 `src-tauri/src/main.rs` 里的文档源校验。`analytics.rs` 在该仓库当前树里不存在，聚合逻辑在 `mod.rs` 的 `query_today`。

没有冥想门槛。`require_today_completion` 和每日解锁没有搬过来。

## 保持不变的语义

- 流式按行解析，单行前缀有界，超长行跳过正文里的大字符串。
- `.jsonl` 与 `.jsonl.zst`，zstd `window_log_max = 23`。
- 未换行的尾部半行：`waiting_tail`，`byte_offset` 停在最后一个完整行。
- Modern / Legacy 双写：同一回合、Token 一致时把 Legacy 行的 `shadow` 指向 Modern 键；时间差超过 2 秒且累计计数器不一致时标 `uncertain`。
- Fork：`forked_from_id`、`history_base.thread_id`、subagent `parent_thread_id` 记父线程。父线程里已有相同 counter 与 Token 的 Legacy 行时，子线程重放不进入聚合。
- 父线程文件还没扫到时，`unresolved_forks > 0`，coverage 为 `partial`。
- 增量：创建时间相同、文件变长、头尾摘要一致才从偏移续读。压缩文件只在长度和时间戳都没变时跳过。
- `auth.json` 不是 `.jsonl`，扫描直接跳过，内容不会进库。
- 定价数字与 person 的 `openai-standard-2026-11-27` 卡片一致，含长上下文阈值 272_000 与 cache write 的 30 分钟 / 12 小时倍率。

## 和 person 不同的地方

| 点 | person | 本账本 |
| :--- | :--- | :--- |
| 锚点 | `DefaultHasher` 收成 `i64` | SHA-256 十六进制 TEXT。新库，不读旧的 person sqlite。 |
| `busy_timeout` | 800ms | 1500ms，并且 `journal_mode = WAL`。 |
| Token 列 | `input` 含 cached 与 cache write，`output` 含 reasoning | 投影成互斥的 `uncached_input` / `cached_input` / `cache_write` / `visible_output` / `reasoning_output`。厂商 `total` 原样保留。 |
| 只有 total、分项全 0 | `Tokens::valid` 失败，该行丢弃并记 partial | 另记一条 `token_completeness = total_only` 的请求，不进入 Legacy 高水位，避免猜分项。不改 total。 |
| 分项之和不等于 total | 解析阶段拒绝 | `normalize_codex_inclusive` 标成非 `full`，total 保持厂商值。 |
| 费用合计 | 未知 cache-write TTL 时仍把部分金额加进合计 | 产品查询只加完整报价。`query_today` 兼容函数仍按 person 规则加，现存夹具没有 cache write，数字一致。 |
| `rate_limits` | 解析器忽略 | 从 `token_count.rate_limits` 写入 `quota_snapshots`，`source_kind = log_snapshot`。窗口按 `window_minutes` 命名（300 → `5h_window`，10080 → `weekly`），不按 primary/secondary 槽位猜。`used_percent / 100` 得到 `used_ratio`。 |
| 文件被整段改写后的旧键 | 不删除 | 同样不删除。这是原扫描器的行为，不是新的清理策略。 |
| 可信窗口 | Tauri `is_trusted` | `ledger_core::trusted_document_url` 保留同一套 URL 规则，没有窗口壳，也没有冥想校验。 |

`query_today(root, db, at)` 的 `at` 只决定香港日历日；纳入截止仍是调用时的 `Utc::now()`，与 person 一致。产品查询用调用方传入的 `as_of_utc_ms`。
