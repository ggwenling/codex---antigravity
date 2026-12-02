# Agent 用量台（Agent Ledger）：需求书与架构规划 v2.0

> **文档状态**：立项基线（已纳入架构审查修正与 Operate-Mode 前端审美约束）  
> **日期**：2026-12-02（Asia/Hong_Kong, UTC+8）  
> **适用平台**：Windows 优先（兼顾 WSL2 与跨平台路径设计）  
> **交付定位**：本机离线优先的 Agent Token 账本与配额观测台（非网关、不做模型转发、不上云）

---

## 1. 决策摘要（写代码前的五条铁律）

| # | 决策 | 约束说明 |
| :--- | :--- | :--- |
| 1 | **独立新仓库，不锁在冥想门槛后面** | `person`（Meditation Gate）是安静的个人冥想入口，其主线包含每日冥想校验；「Agent 用量台」需要开机零门槛直达，权限边界与发布节奏完全独立。 |
| 2 | **复用成熟引擎，禁止从零重踩坑** | `person` 现有 `src-tauri/src/codex_usage/` 已完整覆盖 Codex 的增量锚点、Modern/Legacy 双写去重、Fork 父线程去重、Zstd 解压、流式单行防 OOM 与游标分页。Phase 0 直接将其抽离为独立 Rust Core Crate，而不是重写简版解析器。 |
| 3 | **诚实区分「只读拉取」与「显式授权钩子」** | 本地会话日志严格只读；Antigravity CLI 的 `statusLine` 属于 **Push 外部命令钩子**，启用前必须由用户显式点击授权，自动备份原配置并提供一键卸载，绝不静默篡改第三方工具配置。 |
| 4 | **哑前端（Thin UI）+ Rust 单事实源** | 所有时区换算、Token 归一化、费用计算、筛选聚合与游标分页全部在 Rust 层完成，前端仅消费稳定 ViewModel DTO。以此压低 WebView2 内存，并保留未来无痛替换原生 UI 壳（如 Slint）的真实可行性。 |
| 5 | **精密仪器美学（Operate Mode）** | 界面定位为「高信噪比开发者观测仪」：拒绝装饰性渐变卡片墙、居中模态框详情和入场动画；采用单工作台 + 右侧滑出检视抽屉 + 等宽数字 + 顶部紧凑配额地平线。 |

---

## 2. 背景、目标与对标边界

### 2.1 产品目标
为高频使用多个 AI Coding Agent 的开发者提供一个**启动快、算账准、内存低、离线可用**的桌面用量观测台。一期聚焦 **Codex** 与 **Antigravity**，并通过统一的 `Collector` 接口预留 Claude Code、OpenCode 等工具的扩展位。

### 2.2 对标与非目标
对标 [Magpie](https://usemagpie.ai/docs/usage) 的「用量与请求」信息密度与可核对体验，但明确划清边界：

- **我们要做**：顶部多窗口配额仪、Today / 7D / 30D / All 周期总览、工具/模型拆解、近一年（53 周）按日热力图、虚拟滚动请求账本、单条请求的简化用量检视卡。
- **我们不做**：不做本地代理网关与模型路由转发；不复刻 Magpie 品牌界面或第三方登录页；不捕获、存储或展示 Prompt/Response 对话正文；不做云端同步与排行榜。

### 2.3 核心使用场景
1. **开机 3 秒看额度**：开始编码前，扫一眼顶部配额地平线，确认 Codex（5 小时窗 / 周窗）和 Antigravity（模型分组窗）剩余比例与重置倒计时。
2. **收工复盘今日消耗**：按小时/按日查看总 Token、缓存命中率、估算清单费用与模型占比，对照 53 周热力图观察工作节奏。
3. **快速排查异常请求**：点击热力图某一天收敛列表，通过每行的「Token 构成微条」定位缓存失效或输出激增的请求，在右侧抽屉用键盘 `↑ / ↓` 连续核对分项与所属会话。
4. **断网/离线核账**：所有已落盘历史指标、热力图与请求明细完全离线可用；配额探针不可用时优雅展示带时间戳的上次快照。

---

## 3. 数据来源与采集通道规范

> **前置门禁（Phase 0 必做）**：在进入 UI 编码前，必须先对本机 Antigravity（IDE 与 CLI）真实落盘文件做一次抽样实测，确认转写日志中是否存在逐次 Token 字段，避免 P0 交付空壳。

### 3.1 Codex（OpenAI Codex CLI / ChatGPT Codex）
| 维度 | 采集方式与已知事实 | 约束与降级策略 |
| :--- | :--- | :--- |
| **本地路径** | `$CODEX_HOME/sessions` 与 `$CODEX_HOME/archived_sessions`（默认 `%USERPROFILE%\.codex`）；同时支持发现与配置 **WSL2 路径**（`\\wsl.localhost\<distro>\home\<user>\.codex`）。 | 支持 `.jsonl` 与 `.jsonl.zst`；以共享只读模式打开，容忍正在追加写入的末尾半行 JSON。 |
| **逐次 Token** | 复用 `person` 现有解析引擎：处理 Modern 事件、Legacy 累计高水位差值（delta）、Modern/Legacy 同回合双写 shadow 去重、Fork 父子线程重放去重、跨行 `turn_context` 模型归属。 | 仅含 `total` 无分项的回合标记 `token_completeness = total_only`，不猜测费用。 |
| **P0 本地额度快照** | 从会话 `token_count` 事件的 `rate_limits` 提取最近窗口快照（如 `primary_limits` 的 `used_percent`、`window_minutes`、`resets_at`）。 | 明确标注「日志快照 · 采样时间」，绝不冒充实时额度。 |
| **P1 实时额度** | 用户已完成官方 `codex login` 后，通过官方 `codex app-server`（如 `account/rateLimits/read`）探测。 | 需独立兼容适配器；Windows 启动子进程必带 `CREATE_NO_WINDOW`、超时熔断与 Job Object 清理；失败自动回退本地快照。严禁读取 `auth.json` 仿造网页私有请求或窃取 Cookie。 |

### 3.2 Antigravity
| 维度 | 采集方式与通道区分 | 约束与降级策略 |
| :--- | :--- | :--- |
| **通道 A：IDE 本地转写（只读）** | 扫描本地 Antigravity 会话转写目录（如 `.gemini/antigravity/brain/<id>/.system_generated/logs/transcript.jsonl`，以 Phase 0 实测路径与字段为准）。 | 若含逐次 Token 则入明细账；若仅含会话与时间戳，则如实记为「会话活动记录」，不伪造 Token 与费用。 |
| **通道 B：CLI `statusLine` 钩子（显式授权 Push）** | 用户在设置页点击「启用 Antigravity 实时额度」后，由本应用自动备份其 CLI 配置并注册轻量本地接收器（`agent-ledger-hook.exe`），将 CLI 推送至 stdin 的 `statusLine` quota JSON 写入本应用数据目录。 | 仅在用户显式授权后写入配置，提供「一键停用并恢复原配置」。未授权时前端展示简洁接入指引，绝不静默修改外部配置。 |
| **安全红线** | 不探测未公开的内部 Language Server 端口，不抓取浏览器 Cookie。 | 实时额度不可用时保留上次有效快照并标明采样时间。 |

---

## 4. 功能需求与请求详情规范

### 4.1 功能分级（P0 / P1 / P2）

| 优先级 | 模块 | 功能说明 |
| :--- | :--- | :--- |
| **P0** | 顶部配额地平线 | 展示 Codex 与 Antigravity 双轨配额条。P0 即展示 Codex 本地 `rate_limits` 快照（标明采样时间）；Antigravity 若尚无实时来源，以紧凑的「未接入实时探针 · 点击配置」状态条呈现，不铺大块空骨架。 |
| **P0** | 周期与核心总览 | 支持 `Today`、`7D`、`30D`、`All` 四档（东八区零点分界，支持设置页切本地时区）。展示：总 Token、缓存命中率、估算清单费用（旁注未定价条数）、请求次数。 |
| **P0** | 趋势与拆分 | `Today` 按小时分桶，其余按日分桶；右侧展示按工具与按模型的横向占比拆解。 |
| **P0** | 53 周热力账本 | 固定展示近 53 周按日矩阵，支持切换 `Tokens / 请求次数`；点击任意日期激活筛选 Chip，直接收敛下方请求列表。 |
| **P0** | 虚拟滚动请求列表 | Keyset 游标分页 + 虚拟滚动，支持按工具、模型、状态、日期与关键词筛选。 |
| **P0** | 右侧检视抽屉 | 点击任意请求行从右侧滑出 Inspector Drawer（非模态），支持 `↑ / ↓` 连续切换、`Esc` 关闭。 |
| **P0** | 多源本地采集 | Codex（Windows 原生 + WSL2）全量/增量扫描；Antigravity 已验证本地通道采集；支持手动触发刷新与文件系统变更去抖增量扫描。 |
| **P1** | 实时额度探针 | Codex `app-server` 探针 + Antigravity 授权版 `statusLine` 接收器；支持手动刷新、来源徽章（Live / Snapshot / Stale）与健康诊断面板。 |
| **P1** | 账本导出与定价管理 | 当前筛选条件下导出 CSV（严格不含正文）；支持用户本地覆写 `pricing.override.json` 并一键重算历史估算费用。 |
| **P2** | 生态扩展与提醒 | 基于同一 `Collector` Trait 扩展 Claude Code 等工具；配额达阈值（如 80% / 95%）时触发 Windows 原生通知；可选的托盘静默常驻模式。 |

### 4.2 请求详情（Inspector Drawer）字段取舍
本产品不是代理网关，详情面板聚焦「核对单次消耗与定位会话」：

| 级别 | 字段 | 规则说明 |
| :--- | :--- | :--- |
| **必留** | 时间（精确到秒）、工具、账号标识（如有）、会话 ID | 定位谁、何时、哪次会话；提供一键复制会话 ID。 |
| **必留** | 模型（实际响应模型） | 若存在请求模型与实际回答模型差异，主显示回答模型，副注请求模型。 |
| **必留** | 状态 | `成功` / `失败` / `部分（信息不全）` / `未定价`。 |
| **必留** | 归一化 Token 分项 | `未缓存输入`、`缓存读取`（附缓存命中率）、`缓存写入`、`可见输出`、`推理输出`、`总计`；明确标注各子项互斥关系，绝不重复相加。 |
| **必留** | 估算费用与定价版本 | 订阅套餐明确标注为「API 清单等价」；查无单价时显示「未定价」，不计入总费用也不显示 `$0.00`。 |
| **建议留** | 耗时、工作区路径、当时额度快照、来源文件位置 | 有则展示，无则隐藏对应行；提供「在资源管理器中定位来源文件」只读快捷操作。 |
| **严禁** | Prompt / Response 正文、代码 Diff、路由跟踪、TTFT、客户端 IP、网关密钥 | 既无采集来源也涉及隐私敏感信息，采集层直接丢弃不落库。 |

---

## 5. 前端审美约束与设计规范（Operate Mode）

> 本节为前端实现的**硬性验收标准**，不是可选建议。

### 5.1 视觉定位与反模板准则
- **界面模式**：**Operate Mode（精密观测仪器）**。扫视效率、数字对齐和状态诚实度绝对优先于视觉表演。
- **明确禁止（Anti-Slop Redlines）**：
  - 禁止紫黑赛博发光、重度毛玻璃（Glassmorphism）、霓虹渐变大卡片墙。
  - 禁止在数据标签、按钮、表格中使用展示型衬线体或无意义的全大写宽字距装饰。
  - 禁止页面加载时的卡片依次淡入/弹性编排动画（用户打开工具要立刻看到数字）。
  - 禁止用居中模态框（Modal）查看请求详情（会遮挡并打断对照列表的视线）。
  - 禁止把“费用/Token 上升”标成红色（消耗高不是错误）。

### 5.2 Design Tokens（双层中性底板 + 语义色隔离）

默认跟随系统浅/深色模式；层级主要依靠 **1px 细实线边界（Hairline Border）+ 间距留白**，浮层抽屉才允许使用克制阴影。

| 语义 Token | 深色模式建议值 | 浅色模式建议值 | 用途约束 |
| :--- | :--- | :--- | :--- |
| `--bg-canvas` | `#0F1115` | `#F6F7F9` | 窗口主底板 |
| `--bg-chrome` | `#14171D` | `#EFEFF3` | 顶栏、工具条与状态栏 |
| `--bg-surface` | `#181C24` | `#FFFFFF` | 指标带、图表区、表格与抽屉底面 |
| `--bg-hover` / `--bg-selected` | `#202632` / `#262F40` | `#F1F3F7` / `#E8EEF9` | 列表行悬停与键盘选中态 |
| `--border-subtle` / `--border-strong` | `#262C38` / `#384254` | `#E2E5EC` / `#C5CCD9` | 1px 区块分割线 / 控件边框 |
| `--text-primary` / `--text-muted` | `#EEF1F6` / `#8B95A7` | `#161B24` / `#5D6778` | 主正文与数值 / 辅助标签与单位 |
| `--tool-codex` | `#34D399` | `#059669` | Codex 6px 圆点、配额条与图例（禁铺满背景） |
| `--tool-antigravity` | `#60A5FA` | `#2563EB` | Antigravity 6px 圆点、配额条与图例 |
| `--status-warn` / `--status-danger` | `#F59E0B` / `#F87171` | `#D97706` / `#DC2626` | 仅用于配额逼近（≥75%/≥90%）、未定价提示与请求失败 |
| `--heat-0` ~ `--heat-4` | `#1D222C` → `#1E4D3D` → `#1F7A5A` → `#27A878` → `#4ADE80` | `#EBEEF4` → `#C6F0DE` → `#7DD9B4` → `#2BB680` → `#0E7C53` | 5 阶单色热力阶梯；`无采集覆盖` 使用斜纹空框独立区分 |
| `--focus-ring` | `#93C5FD` (`2px`, offset `2px`) | `#2563EB` (`2px`, offset `2px`) | 键盘焦点外轮廓，高对比度模式自动回落系统 `Highlight` |

### 5.3 排版与数字工程
- **单家族系统无衬线**：`"Segoe UI Variable", "Segoe UI", "Microsoft YaHei UI", "Microsoft YaHei", system-ui, sans-serif`。不加载外部 WebFont。
- **固定 `rem` 紧凑字阶（禁止 `clamp` 流式字号）**：
  - `12px` (`0.75rem`)：表格单元格、坐标轴刻度、时间戳、徽章（可读底线，不低于 12px）
  - `13px–14px`：筛选控件、列表主文本、抽屉属性行
  - `15px–16px` (`600`)：区域标题
  - `24px–28px` (`600`, 行高 `1.15`)：顶部 4 列核心大数字，单位 `12px` 基线对齐
- **强制等宽数字**：所有数字、金额、百分比、时间、倒计时必须应用 `font-variant-numeric: tabular-nums lining-nums`；数据列严格右对齐，文本列左对齐。

### 5.4 空间布局与 Signature 交互模型

采用**「单工作台 + 右侧滑出检视抽屉」**，消除页面切换带来的上下文断裂：

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ Agent 用量台    [Today | 7D | 30D | All]   [工具筛选 v]     [↻ 刷新] [⚙ 设置] │
├──────────────────────────────────────────────────────────────────────────────┤
│ 配额地平线 (Quota Horizon Strip · 紧凑双轨，高度 ≤ 76px)                      │
│  ● Codex (Plus)     [████████░░] 5h 剩 78% · 1h42m重置 │ 周窗 62%  快照·3分前 │
│  ● Antigravity      [███████░░░] Gemini 70% │ Claude/GPT 85%      实时·刚刚   │
├──────────────────────────────────────────────────────────────────────────────┤
│ 总 Token            缓存命中率          估算清单费用           请求次数        │
│ 14.82M              68.4%              $18.42 (2 未定价)     312 次          │
├──────────────────────────────────────────┬───────────────────────────────────┤
│ 趋势图（Today 按小时 / 多日按天，自绘 SVG） │ 工具与模型拆分（横向占比条）       │
│ ▂▄▆█▅▃▂▁▂▅▇▆▄▃▂                          │ gpt-5.3-codex     █████████  58%  │
│                                          │ gemini-2.5-pro    █████      31%  │
│                                          │ claude-sonnet     ██         11%  │
├──────────────────────────────────────────┴───────────────────────────────────┤
│ 53 周活动热力账本 [按 Token | 按次数]              [已选: 2026-12-02 ×]       │
│ ■□■■■□■■■■□■... (53 列 × 7 行自绘 SVG · 点击某日直接过滤下方请求总账)          │
├───────────────────────────────────────────┬──────────────────────────────────┤
│ 请求总账（虚拟滚动 · 固定表头）             │ 检视抽屉 (Inspector · 390px) [×] │
│ 时间    工具  模型     Token构成    费用   │ ● Codex · 成功  15:42:18         │
│ >15:42  ●CDX  codex   [██▓░] 42.5k $0.14 │ 模型: gpt-5.3-codex              │
│  15:39  ●AGY  gem2.5  [█▓▓░] 18.2k $0.06 │ 会话: sess_9a2f... [复制]        │
│  15:31  ●CDX  codex   [███░] 89.1k $0.31 │ ──────────────────────────────── │
│                                           │ 未缓存输入               12,400  │
│                                           │ 缓存读取 (71%)           30,100  │
│                                           │ 输出 / 推理        4,820 (2,100) │
│                                           │ 估算费用      $0.14 (清单等价)    │
│                                           │ [定位来源文件]                    │
└───────────────────────────────────────────┴──────────────────────────────────┘
```

- **两个克制而高效的 Signature 设计**：
  1. **顶部「配额地平线」**：用高密度双轨分段进度条把双工具多窗口剩余比例、重置倒计时与来源新鲜度收在 76px 高度内，打开即一眼看清。
  2. **列表行「Token 构成微条」**：每行配一条 `48px × 6px` 微型堆叠条（未缓存输入 / 缓存命中 / 输出），无需逐行点开就能扫出缓存异常或长输出请求。
- **响应与断点**：最小窗口 `900 × 640`（默认 `1180 × 780`）。宽屏（`≥ 1160px`）抽屉与列表并排分栏；窄屏（`< 1160px`）抽屉自动切换为右侧滑入覆盖层，不挤压表格列宽。

### 5.5 完整六态设计与键盘优先交互
| 状态 | 表现规范 |
| :--- | :--- |
| **Loading** | 局部骨架占位（Skeleton），先展示本地缓存，绝不在画面正中放阻塞型转圈。 |
| **Empty** | 给出明确行动入口：「自动探测本机与 WSL2 目录」或「手动添加日志目录」。 |
| **Partial** | 存在未定价模型、损坏/半写入文件或 fork 不确定记录时，展示可点击的微弱告警角标，展开透明诊断列表。 |
| **Stale / Offline** | 保留上次成功额度数值，灰化时间徽章并注明“离线”或“采样失败 · 点击重试”，本地账本照常使用。 |
| **Error** | 使用冷静具体的工具语态写明原因与修复办法（如“无法读取 `\\wsl.localhost\Ubuntu\...`，请确认 WSL 实例已启动”）。 |
| **Motion & Keys** | 仅 120–180ms 状态过渡，严格遵循系统 `prefers-reduced-motion`。全局快捷键：`/` 聚焦搜索、`1–4` 切周期、`R` 刷新、`↑ / ↓` 切请求行、`Esc` 关抽屉。 |

---

## 6. 系统架构与数据模型

### 6.1 模块分层（Rust Workspace）
```text
agent-ledger/
├── crates/
│   ├── ledger-core/           # 领域模型、Token 归一化校验、定价目录引擎、SQLite 存储与聚合查询
│   ├── collector-codex/       # 抽离自 person/codex_usage + WSL2 多根目录扫描
│   ├── collector-antigravity/ # IDE 本地转写只读解析 + 可选授权的 statusLine 本地接收器
│   └── quota-probes/          # P1 隔离探针层（协议兼容适配器、防黑框子进程封装、超时与回退）
└── apps/
    ├── desktop-tauri/         # Tauri 2 外壳、安全 IPC、轻量 React/Solid 哑前端
    └── hook-receiver/         # 极轻 CLI（供 Antigravity statusLine 授权回调写本地 JSON）
```

### 6.2 统一归一化 Token 口径（写入前强不变量）
为防止不同 Agent 的统计口径冲突，所有 `Collector` 输出必须归一化为**互斥分项**：
- `uncached_input`：未命中缓存的输入 Token
- `cached_input`：缓存读取命中的输入 Token
- `cache_write`：缓存写入 Token（若厂商将其计入 input，需先从 `uncached_input` 剥离）
- `visible_output`：常规可见输出 Token
- `reasoning_output`：推理思考输出 Token（若厂商将其计入 output，需先从 `visible_output` 剥离）
- **恒等校验**：当 `token_completeness == 'full'` 时，必有 `uncached_input + cached_input + cache_write + visible_output + reasoning_output == total_tokens`；缓存命中率统一定义为 `cached_input / (uncached_input + cached_input + cache_write)`。

### 6.3 SQLite 核心 Schema（WAL 模式 + `busy_timeout = 1500ms`）

```sql
-- 1. 扫描根目录与文件检查点（解决归档移动与重写问题）
CREATE TABLE source_files (
  file_id          INTEGER PRIMARY KEY,
  tool             TEXT NOT NULL,            -- 'codex' | 'antigravity'
  source_root      TEXT NOT NULL,
  rel_path         TEXT NOT NULL,
  is_compressed    INTEGER NOT NULL DEFAULT 0,
  file_size        INTEGER NOT NULL,
  mtime_ns         INTEGER NOT NULL,
  head_tail_anchor INTEGER NOT NULL,         -- 头尾各 1KB 哈希，检测覆写/截断
  byte_offset      INTEGER NOT NULL DEFAULT 0,
  parser_state     TEXT NOT NULL DEFAULT '{}',
  is_incomplete    INTEGER NOT NULL DEFAULT 0,
  UNIQUE(tool, source_root, rel_path)
);

-- 2. 请求明细事实源（SSOT，禁止存正文，不存死价格）
CREATE TABLE requests (
  event_uid          TEXT PRIMARY KEY,       -- 语义幂等键，独立于文件路径防归档双计
  tool               TEXT NOT NULL,
  account_key        TEXT,                   -- 可空，预留多账号维度
  session_id         TEXT NOT NULL,
  thread_id          TEXT,
  parent_thread_id   TEXT,
  source_file_id     INTEGER NOT NULL REFERENCES source_files(file_id) ON DELETE CASCADE,
  ts_utc_ms          INTEGER NOT NULL,       -- 统一 UTC 毫秒，派生按配置时区聚合
  local_day          TEXT NOT NULL,          -- YYYY-MM-DD（按当前配置时区物化，切时区可全量重算）
  local_hour         INTEGER NOT NULL,       -- 0..23
  model_requested    TEXT,
  model_actual       TEXT,
  status             TEXT NOT NULL,          -- 'ok' | 'error' | 'partial'
  token_completeness TEXT NOT NULL,          -- 'full' | 'total_only' | 'activity_only'
  uncached_input     INTEGER NOT NULL DEFAULT 0,
  cached_input       INTEGER NOT NULL DEFAULT 0,
  cache_write        INTEGER NOT NULL DEFAULT 0,
  visible_output     INTEGER NOT NULL DEFAULT 0,
  reasoning_output   INTEGER NOT NULL DEFAULT 0,
  total_tokens       INTEGER NOT NULL DEFAULT 0,
  duration_ms        INTEGER,
  workspace_path     TEXT,
  dedup_shadow_of    TEXT,                   -- 非空表示被 Modern/父线程记录遮蔽，聚合排除
  is_uncertain       INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_req_day_ts ON requests(local_day, ts_utc_ms DESC, event_uid) WHERE dedup_shadow_of IS NULL;
CREATE INDEX idx_req_tool_day ON requests(tool, local_day) WHERE dedup_shadow_of IS NULL;
CREATE INDEX idx_req_file ON requests(source_file_id);

-- 3. 事务一致的按日/按模型派生缓存（随受影响 local_day 同事务重建，防脏账）
CREATE TABLE agg_daily_model (
  local_day          TEXT NOT NULL,
  tool               TEXT NOT NULL,
  model_actual       TEXT NOT NULL,          -- 空模型规范化为 '__unknown__'
  requests_count     INTEGER NOT NULL,
  uncached_input     INTEGER NOT NULL,
  cached_input       INTEGER NOT NULL,
  cache_write        INTEGER NOT NULL,
  visible_output     INTEGER NOT NULL,
  reasoning_output   INTEGER NOT NULL,
  total_tokens       INTEGER NOT NULL,
  total_only_count   INTEGER NOT NULL,
  PRIMARY KEY (local_day, tool, model_actual)
);

-- 4. 配额快照表（支持多窗口与来源追溯）
CREATE TABLE quota_snapshots (
  tool               TEXT NOT NULL,
  account_key        TEXT NOT NULL DEFAULT 'default',
  bucket_id          TEXT NOT NULL,          -- 如 '5h_window' | 'weekly' | 'gemini_group'
  used_ratio         REAL,                   -- 0.0..1.0
  remaining_label    TEXT,
  resets_at_utc_ms   INTEGER,
  sampled_at_utc_ms  INTEGER NOT NULL,
  source_kind        TEXT NOT NULL,          -- 'live_cli' | 'statusline' | 'log_snapshot'
  PRIMARY KEY (tool, account_key, bucket_id)
);
```

### 6.4 定价治理与一致性机制
- **定价目录（Pricing Catalog）**：二进制内置版本化 `pricing.builtin.json`（含 `effective_from`、`price_version`），同时支持加载应用数据目录下的 `pricing.override.json`。费用在聚合查询与单条详情读取时按 `agg_daily_model` / `requests` 实时计算（365 天 × 几十个模型计算耗时 `< 1ms`），实现**更新单价后历史费用零成本无损重算**。
- **分页快照一致性**：列表接口采用 **Keyset 游标分页 + `as_of_utc_ms` 快照锚点**（`WHERE ts_utc_ms <= :as_of AND (ts_utc_ms, event_uid) < (:cursor_ts, :cursor_uid)`），后台持续写入新请求时，前端滚动绝不出现重复行或跳行。
- **增量事件推送**：后台扫描器完成单批入库后，向前端广播轻量化 `ledger-updated { revision, affectedDays }` 事件，前端仅按需刷新受影响的局部视图。

---

## 7. 安全基线、Windows 工程细节与内存策略

### 7.1 Tauri 2 安全基线
- **最小 Capabilities**：前端不授予任意文件系统读写权限或任意 Shell 执行权限；所有文件读取与子进程探测封装在受限 Rust Command 内部。
- **严格 CSP**：禁止远程脚本与外部网络资源加载（`default-src 'self'`），前端零外联请求。
- **可信调用校验**：保留类似 `person` 的 `is_trusted(window)` 校验，确保 IPC 仅接受主窗口受信任文档源的调用，且所有查询参数在 Rust 层做边界检查。
- **零凭证接触**：不复制、不读取、不存储账号密码或 Cookie；日志正文在流式解析时直接跳过（`IgnoredAny`），永不入库。

### 7.2 Windows 平台专项保障
- **WSL2 兼容**：内置路径发现器自动检测已安装的 WSL2 发行版路径，并允许用户在设置页勾选启用/停用或手动添加路径；WSL 未启动或不可达时降级记录诊断信息，不阻塞原生目录扫描。
- **文件共享锁与半行保护**：Windows 下日志被写入端打开时，Rust 需以共享读模式访问；若读取末尾遇到非换行结尾的半行 JSON，回退 `byte_offset` 至上一完整行并标记 `waiting_tail`，下一轮增量自动补齐。
- **静默子进程**：P1 探测子进程必须设置 Windows `CREATE_NO_WINDOW` (`0x08000000`)、配置硬超时（如 `4000ms`）、单飞行锁（防并发风暴）并绑定 Windows Job Object 防止主程序退出后残留僵尸进程。

### 7.3 前端低内存红线
1. **零重型前端库**：禁用 ECharts / AntD / MUI；热力图、趋势图、微堆叠条全部纯轻量 SVG 自绘；表格仅引入轻量虚拟滚动器（如 `@tanstack/react-virtual` 或无依赖虚拟列表）。
2. **有界内存模型**：前端状态仅持有当前周期汇总、≤371 格热力图数据、当前虚拟窗口（50–100 行）与当前打开的 1 条抽屉详情。
3. **托盘休眠释放（可选）**：当用户最小化至系统托盘超过 5 分钟，可销毁 WebView 仅保留 Rust 后台增量采集与托盘图标（进程内存 `< 25 MB`），点击托盘图标时秒开窗口直接读取 SQLite 缓存。

---

## 8. 分阶段交付路线与量化验收门禁（SLO）

| 阶段 | 核心交付内容 | 量化验收门禁（必须通过方可进入下一阶段） |
| :--- | :--- | :--- |
| **Phase 0<br>实测与抽库（2–3 天）** | 1. 抽样实测本机 Antigravity IDE/CLI 真实日志与 `statusLine` JSON，输出 Schema 确认单。<br>2. 从 `person` 抽离 `codex_usage` 形成 `ledger-core` + `collector-codex` 并迁移全部单元测试。 | - Antigravity 本地字段边界 100% 明确（不再靠猜测）。<br>- Codex 历史解析、去重、边界单测 100% 通过。 |
| **Phase 1 (P0)<br>本地账本 MVP** | 1. 新仓库 Tauri 2 桌面端 + 单工作台与右侧 Inspector Drawer 完整实现（含浅/深双色与键盘流）。<br>2. Codex 原生 + WSL2 增量采集与本地 `rate_limits` 快照展示。<br>3. Antigravity 已验证本地通道接入。<br>4. WAL + 游标分页 + Tauri 安全基线落地。 | - 冷启动首屏出图（基于缓存）：`< 500 ms`<br>- 10 万条请求下热力图/翻页查询：`< 50 ms`<br>- Windows 真机（10 万条数据常规操作）WebView2 + Rust 进程树常驻内存：`< 180 MB`<br>- 最小化托盘休眠后内存：`< 30 MB` |
| **Phase 2 (P1)<br>实时额度与导出** | 1. Codex `app-server` 探针（含兼容层与降级回退）。<br>2. Antigravity 显式授权版 `statusLine` 一键安装/卸载与本地接收器。<br>3. CSV 导出（无正文）与本地 `pricing.override.json` 重算。<br>4. **架构复核点**：依据真机内存观测决定是否需要启动 `desktop-slint` 原生壳。 | - 探针断网/超时 100% 无损回退上次快照，无黑框闪烁、无僵尸进程。<br>- 仅当优化后常驻内存持续 `> 220 MB` 且不可接受时，才启动 Slint 换壳。 |
| **Phase 3 (P2)<br>扩展与提醒** | 1. 基于 `Collector` Trait 接入 Claude Code 等更多工具。<br>2. 配额达阈值 Windows 原生通知。<br>3. 可选的定价表编辑界面。 | - 新增一个 `Collector` 无需修改核心查询层与前端渲染结构。 |

---

## 9. 参考与复用基线

- **可复用本地引擎**：`person` 仓库 [src-tauri/src/codex_usage/mod.rs](https://github.com/ggwenling/person/blob/main/src-tauri/src/codex_usage/mod.rs)、[parser.rs](https://github.com/ggwenling/person/blob/main/src-tauri/src/codex_usage/parser.rs) 与 [main.rs](https://github.com/ggwenling/person/blob/main/src-tauri/src/main.rs)（文档源校验与游标分页模式）。该树没有 `analytics.rs`，聚合在 `mod.rs` 的 `query_today`。
- **对标参考**：[Magpie Usage Docs](https://usemagpie.ai/docs/usage) · [Magpie Quota Docs](https://usemagpie.ai/docs/quota) · [Magpie Request Table Discussion #3391](https://github.com/yetone/magpie/issues/3391)。
- **官方文档**：[Codex 环境变量](https://learn.chatgpt.com/docs/config-file/environment-variables) · [Codex 会话路径排查](https://learn.chatgpt.com/docs/reference/troubleshooting) · [Codex CLI 命令](https://learn.chatgpt.com/docs/developer-commands.md?surface=cli) · [ChatGPT & Codex 限额说明](https://help.openai.com/en/articles/20001625-understanding-chatgpt-and-codex-usage-limits) · [Antigravity Plans](https://antigravity.google/docs/plans/) · [Antigravity CLI /usage](https://antigravity.google/docs/cli/commands/usage/) · [Antigravity statusLine JSON](https://antigravity.google/docs/cli/statusline/) · [Tauri 2 Docs](https://v2.tauri.app/start/)。

---

## 10. 实现修正（Phase 0 / Phase 1 后端，2026-12-02 Asia/Hong_Kong）

本节记录相对第 6.3 节草稿、在本仓库落地时必须改掉的点。上文原文保留，作为立项基线。

### 10.1 `head_tail_anchor` 改为 TEXT

草稿把 `source_files.head_tail_anchor` 写成 `INTEGER`。检查点是「已扫描前缀的头部至多 1KB + 尾部至多 1KB」的摘要，64 位整数装不下，而且 `person` 用的 `DefaultHasher` 不能跨进程比较。本实现列为 `TEXT NOT NULL`，存 SHA-256 小写十六进制（64 字符）。比较语义不变：只在创建时间一致、文件变长、且该前缀摘要仍匹配时，才从 `byte_offset` 续扫。压缩文件仍按 person 的规则在长度或时间戳变化时整文件重读，同时把压缩字节的头尾摘要写入该列。

### 10.2 查询费用不收录不完整报价

`person` 在缓存写入 TTL 未知时，仍把「不含写入价」的部分金额加进 `estimated_usd`，并同时增加 `unpriced_requests`。账本查询 API（周期总览、热力图之外的费用、检视抽屉）只累加 `complete == true` 的报价。未定价、`total_only`、`activity_only` 的金额是 `null`，标签分别是「未定价」或「—」，不会变成 `$0.00`。`collector_codex::query_today` 为了保住 person 既有夹具数字，仍沿用 person 的部分报价加法；那些夹具没有 cache write，两套算法结果相同。

### 10.3 本 PR 不做的事

桌面壳在 `apps/desktop-tauri`：Tauri 2 只转发 ViewModel，不在前端重算时区、价格或分页。仍然没有 `codex app-server` 子进程，也没有 Antigravity `statusLine` 配置写入。`quota-probes` 与 `apps/hook-receiver` 只保留接口和拒绝执行的存根。Codex 的 P0 额度来自会话日志 `rate_limits`，`source_kind = log_snapshot`，展示为日志快照加采样时间。第 9 节里指向 `file:///d:/Person/...` 的链接已改成 GitHub 上的 `person` 仓库；那个树里没有 `analytics.rs`。
