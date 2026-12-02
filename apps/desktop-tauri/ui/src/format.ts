const countFormat = new Intl.NumberFormat("zh-Hans");

export function formatCount(value: number): string {
  if (!Number.isFinite(value)) return "—";
  return countFormat.format(Math.round(value));
}

export function formatTokens(value: number): string {
  if (!Number.isFinite(value)) return "—";
  const n = Math.round(value);
  if (Math.abs(n) >= 1_000_000) {
    const text = (n / 1_000_000).toFixed(2).replace(/0+$/, "").replace(/\.$/, "");
    return `${text}M`;
  }
  if (Math.abs(n) >= 10_000) {
    const text = (n / 1_000).toFixed(1).replace(/\.0$/, "");
    return `${text}k`;
  }
  return countFormat.format(n);
}

export function formatRate(rate: number | null): string {
  if (rate == null || !Number.isFinite(rate)) return "—";
  return `${(rate * 100).toFixed(1)}%`;
}

export function toolLabel(tool: string): string {
  if (tool === "codex") return "Codex";
  if (tool === "antigravity") return "Antigravity";
  return tool;
}

export function modelLabel(row: { modelActual: string | null; modelRequested: string | null }): string {
  return row.modelActual || row.modelRequested || "—";
}

export function completenessLabel(value: string): string {
  if (value === "full") return "分项完整";
  if (value === "total_only") return "仅有合计";
  if (value === "activity_only") return "仅会话活动";
  return value;
}
