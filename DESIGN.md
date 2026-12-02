# Design

Operate mode. The visual world is the one already fixed in `docs/architecture-v2.md` §5. This file records it so later UI work does not invent a second system.

## Tokens

| Token | Dark | Light |
| :--- | :--- | :--- |
| `--bg-canvas` | `#0F1115` | `#F6F7F9` |
| `--bg-chrome` | `#14171D` | `#EFEFF3` |
| `--bg-surface` | `#181C24` | `#FFFFFF` |
| `--bg-hover` / `--bg-selected` | `#202632` / `#262F40` | `#F1F3F7` / `#E8EEF9` |
| `--border-subtle` / `--border-strong` | `#262C38` / `#384254` | `#E2E5EC` / `#C5CCD9` |
| `--text-primary` / `--text-muted` | `#EEF1F6` / `#8B95A7` | `#161B24` / `#5D6778` |
| `--tool-codex` | `#34D399` | `#059669` |
| `--tool-antigravity` | `#60A5FA` | `#2563EB` |
| `--status-warn` / `--status-danger` | `#F59E0B` / `#F87171` | `#D97706` / `#DC2626` |
| `--heat-0` … `--heat-4` | `#1D222C` `#1E4D3D` `#1F7A5A` `#27A878` `#4ADE80` | `#EBEEF4` `#C6F0DE` `#7DD9B4` `#2BB680` `#0E7C53` |
| `--focus-ring` | `#93C5FD` 2px offset 2px | `#2563EB` 2px offset 2px |

Heat cells with no collection coverage use a diagonal hatch, separate from heat-0. High token counts are not errors. Warn and danger are for quota pressure (≥75% / ≥90%), missing prices, and failed requests.

## Type

`"Segoe UI Variable", "Segoe UI", "Microsoft YaHei UI", "Microsoft YaHei", system-ui, sans-serif`. No remote fonts. Fixed sizes: 12px meta, 13–14px controls and rows, 15–16px / 600 section titles, 24–28px / 600 metrics. All figures use tabular lining numbers.

## Layout

Single workbench. Top chrome, quota horizon (≤76px), four metrics, trend plus breakdown, 53-week heatmap, virtual request list, inspector column 390px. Wide (≥1160px) the inspector sits beside the list. Narrow, it covers from the right and is not a centered modal. Minimum window 900×640, default 1180×780. Regions separate with 1px hairlines. Only the narrow overlay drawer gets a soft offset shadow.

## Motion

120–180ms, ease-out. Drawer curve `--ease-drawer: cubic-bezier(0.32, 0.72, 0, 1)`. Button press `scale(0.97)` on transform only. No `transition: all`, no `ease-in`, no `scale(0)`, no load-in sequence. Keyboard actions (↑↓, 1–4, /, R, Esc) do not animate. `prefers-reduced-motion` removes transitions. Hover styles apply only under `(hover: hover) and (pointer: fine)`.

## Signature

1. Quota horizon: two compact tracks, remaining ratio, reset, and an honest snapshot age.
2. Request microbar: 48×6, uncached / cached / output.
