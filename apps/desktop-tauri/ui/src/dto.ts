export interface CostView {
  usd: number | null;
  priced: boolean;
  label: string;
  priceVersion: string | null;
  basis: string | null;
  basisLabel: string | null;
}

export interface PeriodSummary {
  period: string;
  timezone: string;
  rangeStartDay: string | null;
  rangeEndDay: string | null;
  asOfUtcMs: number;
  totalTokens: number;
  uncachedInput: number;
  cachedInput: number;
  cacheWrite: number;
  visibleOutput: number;
  reasoningOutput: number;
  cacheHitRate: number | null;
  requests: number;
  estimatedCostUsd: number | null;
  costState: string;
  costLabel: string;
  unpricedRequests: number;
  pricedRequests: number;
  activityOnlyRequests: number;
  totalOnlyRequests: number;
  uncertainRequests: number;
  priceVersion: string;
  costBasis: string;
  costBasisLabel: string;
  priceNote: string;
}

export interface TrendPoint {
  key: string;
  axisLabel: string;
  totalTokens: number;
  requests: number;
  tokenShare: number;
  requestShare: number;
  costLabel: string;
}

export interface BreakdownItem {
  key: string;
  label: string;
  totalTokens: number;
  requests: number;
  tokenShare: number;
  costLabel: string;
}

export interface BreakdownView {
  byTool: BreakdownItem[];
  byModel: BreakdownItem[];
}

export interface HeatCell {
  localDay: string;
  weekIndex: number;
  weekday: number;
  totalTokens: number;
  requests: number;
  covered: boolean;
  inFuture: boolean;
  tokenLevel: number;
  requestLevel: number;
}

export interface HeatView {
  startDay: string;
  endDay: string;
  weekStartsOn: string;
  cells: HeatCell[];
}

export interface QuotaBucket {
  bucketId: string;
  title: string;
  remainingRatio: number | null;
  remainingText: string;
  resetLabel: string;
  pressure: string;
}

export interface QuotaLane {
  tool: string;
  title: string;
  plan: string | null;
  buckets: QuotaBucket[];
  freshness: string;
  freshnessLabel: string;
  note: string;
}

export interface SettingsView {
  timezone: string;
  wslEnabled: boolean;
  codexRoots: string[];
  antigravityRoots: string[];
  appearance: string;
  fixturesAvailable: boolean;
}

export interface SettingsDraft {
  timezone: string;
  wslEnabled: boolean;
  codexRoots: string[];
  antigravityRoots: string[];
  appearance: string;
}

export interface Workbench {
  revision: number;
  asOfUtcMs: number;
  settings: SettingsView;
  summary: PeriodSummary;
  trend: TrendPoint[];
  breakdowns: BreakdownView;
  heatmap: HeatView;
  quotas: QuotaLane[];
  warnings: string[];
  notices: string[];
  incompleteFiles: number;
  sourceFiles: number;
}

export interface LedgerRow {
  eventUid: string;
  tsUtcMs: number;
  localDay: string;
  localHour: number;
  tool: string;
  modelActual: string | null;
  modelRequested: string | null;
  status: string;
  displayStatus: string;
  displayStatusLabel: string;
  tokenCompleteness: string;
  totalTokens: number;
  uncachedInput: number;
  cachedInput: number;
  cacheWrite: number;
  visibleOutput: number;
  reasoningOutput: number;
  cacheHitRate: number | null;
  cost: CostView;
  sessionId: string;
  isUncertain: boolean;
  localTime: string;
}

export interface LedgerPage {
  asOfUtcMs: number;
  rows: LedgerRow[];
  nextCursor: string | null;
}

export interface InspectorView {
  row: LedgerRow;
  threadId: string | null;
  parentThreadId: string | null;
  accountKey: string | null;
  workspacePath: string | null;
  durationMs: number | null;
  sourceRoot: string;
  sourceRelPath: string;
  dedupShadowOf: string | null;
  quotas: unknown[];
  localTime: string;
  sourcePath: string;
}

export interface LocateResult {
  path: string;
  opened: boolean;
}

export type PeriodId = "today" | "7d" | "30d" | "all";
