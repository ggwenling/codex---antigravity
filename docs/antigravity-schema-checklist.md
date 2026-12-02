# Antigravity 字段核对单

日期：2026-12-02（Asia/Hong_Kong，UTC+8）  
本环境没有用户的 Windows Antigravity 落盘文件。下面只区分「官方文档写了什么」和「还不能当逐次 Token 入账」。

## 已核对（官方 status line 文档，2026-12-02 抓取）

来源：<https://antigravity.google/docs/cli/statusline/>

| 项 | 结论 |
| :--- | :--- |
| CLI 配置位置 | `~/.gemini/antigravity-cli/settings.json` 的 `statusLine` 对象。本 PR **不写**这个文件。 |
| 钩子行为 | CLI 用 `sh -c`（Windows 为 `cmd /c`）启动命令，把会话 JSON 打进 stdin。这是显式授权的 Push 通道，不是只读扫描。 |
| 官方示例 `transcript_path` | `/home/user/.gemini/antigravity/brain/<conversation_id>/.system_generated/logs/transcript.jsonl` |
| status line JSON 里的额度 | `quota.<bucket>.remaining_fraction` / `remaining_amount`、`reset_time`、`reset_in_seconds`。这是钩子载荷，不是转写文件。 |
| status line JSON 里的 Token | `context_window.total_input_tokens`、`total_output_tokens`、`current_usage.input_tokens`、`output_tokens`、`cache_creation_input_tokens`、`cache_read_input_tokens`。同样只出现在钩子载荷。 |
| 费用字段 | `cost.total_usd` 等被文档标明为清单估算，不是账单。本 PR 不接收这条载荷。 |
| 隐私 | 载荷含 `email`。接收器一旦实现，也不能入库。当前存根直接退出。 |

采集器只扫描上面这条官方示例路径（以及 `ANTIGRAVITY_BRAIN`、WSL 家目录下的同构路径）：

`{home}/.gemini/antigravity/brain/<id>/.system_generated/logs/transcript.jsonl`

## 未证实，因此不入 Token

| 项 | 状态 |
| :--- | :--- |
| `transcript.jsonl` 每一行的官方 schema | 官方文档没有给出。 |
| 行内是否有互斥的 `input` / `cache_read` / `cache_write` / `output` / `reasoning` / `total` | 未证实。第三方笔记（例如公开 issue 里对 `PLANNER_RESPONSE` 的 `input_tokens`、`cache_read_tokens`、`output_tokens`）互相之间也不给出 `total`，也不能证明缓存读取是否已经含在 input 里。 |
| 转写里的模型 id、推理 Token、请求耗时 | 未在官方转写说明中出现。status line 的 `model.id` 不能反推转写行。 |
| IDE 与 CLI 是否同一路径、Windows 是否还有别的目录 | 未在本机抽样。`~/.gemini/antigravity-cli/conversations/` 一类路径只在非官方文章里出现，**本 PR 不扫描**。 |
| 用户真实文件 | 构建环境里没有，不能把公开样本当成已锁定的解析器。 |

## 本 PR 的入库规则

- 能解析出时间戳的完整行，记为 `tool = antigravity`、`token_completeness = activity_only`。
- 六个 Token 列和 `total_tokens` 都是 0。费用是 `null`，标签「—」，不是 `$0.00`。
- `content`、`thinking`、工具参数、`email` 不进入结构体，也不写入 SQLite。
- 没有换行结尾的最后半行留在 `byte_offset` 之外，下一轮再读。
- 模型列保持空。即使行里出现 `input_tokens` 或 `model`，当前解析器也故意不读。

下一次在用户机器上抽样之后，才能把「已证实的互斥分项」接进归一化，并改掉这条降级。
