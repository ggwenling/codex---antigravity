import { useCallback, useEffect, useMemo, useRef, useState, type UIEvent } from "react";
import {
  discoverSources,
  loadFixtures,
  loadInspector,
  loadPage,
  loadWorkbench,
  locateSource,
  refreshSources,
  saveSettings,
  type ViewArgs,
} from "./api";
import type {
  HeatCell,
  InspectorView,
  LedgerRow,
  PeriodId,
  SettingsDraft,
  SettingsView,
  Workbench,
} from "./dto";
import {
  completenessLabel,
  formatCount,
  formatRate,
  formatTokens,
  modelLabel,
  toolLabel,
} from "./format";

const PAGE = 80;
const WINDOW = 100;

function listArgs(
  next: Workbench,
  tools: string[],
  day: string | null,
  query: string,
  cursor: string | null,
) {
  return {
    asOfUtcMs: next.asOfUtcMs,
    limit: PAGE,
    cursor,
    tools,
    localDay: day,
    fromDay: day ? null : next.summary.rangeStartDay,
    toDay: day ? null : next.summary.rangeEndDay,
    keyword: query.trim() ? query.trim() : null,
  };
}
const PERIODS: { id: PeriodId; label: string; key: string }[] = [
  { id: "today", label: "Today", key: "1" },
  { id: "7d", label: "7D", key: "2" },
  { id: "30d", label: "30D", key: "3" },
  { id: "all", label: "All", key: "4" },
];

function message(error: unknown): string {
  if (typeof error === "string" && error.trim()) return error;
  if (error instanceof Error && error.message) return error.message;
  return "操作没有完成。可以再试一次。";
}

function toDraft(settings: SettingsView): SettingsDraft {
  return {
    timezone: settings.timezone,
    wslEnabled: settings.wslEnabled,
    codexRoots: settings.codexRoots,
    antigravityRoots: settings.antigravityRoots,
    appearance: settings.appearance,
  };
}

export function App() {
  const [view, setView] = useState<Workbench | null>(null);
  const [period, setPeriod] = useState<PeriodId>("today");
  const [tools, setTools] = useState<string[]>([]);
  const [localDay, setLocalDay] = useState<string | null>(null);
  const [keyword, setKeyword] = useState("");
  const [rows, setRows] = useState<LedgerRow[]>([]);
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [trimmed, setTrimmed] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);
  const [inspector, setInspector] = useState<InspectorView | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [draft, setDraft] = useState<SettingsDraft | null>(null);
  const [heatMetric, setHeatMetric] = useState<"token" | "request">("token");
  const [notesOpen, setNotesOpen] = useState(false);
  const [banner, setBanner] = useState<string | null>(null);
  const [fatal, setFatal] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [instant, setInstant] = useState(false);
  const [copied, setCopied] = useState(false);
  const [locateNote, setLocateNote] = useState<string | null>(null);
  const [drawerOn, setDrawerOn] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const paging = useRef(false);
  const instantTimer = useRef<number | null>(null);

  const appearance = (settingsOpen ? draft?.appearance : view?.settings.appearance) ?? "system";
  const panel = settingsOpen ? "settings" : inspector ? "inspector" : null;

  useEffect(() => {
    const root = document.documentElement;
    if (appearance === "light" || appearance === "dark") root.dataset.theme = appearance;
    else delete root.dataset.theme;
  }, [appearance]);

  const markInstant = useCallback(() => {
    setInstant(true);
    if (instantTimer.current != null) window.clearTimeout(instantTimer.current);
    instantTimer.current = window.setTimeout(() => setInstant(false), 240);
  }, []);

  const viewArgs = useCallback(
    (asOf: number | null): ViewArgs => ({ period, tools, asOfUtcMs: asOf }),
    [period, tools],
  );

  const replacePage = useCallback((incoming: LedgerRow[], cursor: string | null) => {
    setRows(incoming.slice(0, WINDOW));
    setNextCursor(incoming.length > WINDOW ? null : cursor);
    setTrimmed(false);
  }, []);

  const loadList = useCallback(
    async (next: Workbench, day: string | null, query: string) => {
      const page = await loadPage(listArgs(next, tools, day, query, null));
      replacePage(page.rows, page.nextCursor);
      return page.rows;
    },
    [replacePage, tools],
  );

  const openRow = useCallback(
    async (uid: string, asOf: number, keyboard: boolean) => {
      if (keyboard) markInstant();
      else setInstant(false);
      setSelected(uid);
      setCopied(false);
      setLocateNote(null);
      try {
        const detail = await loadInspector(uid, asOf);
        setInspector(detail);
        if (!detail) setBanner("这条请求不在当前快照里。");
      } catch (error) {
        setBanner(message(error));
      }
    },
    [markInstant],
  );

  useEffect(() => {
    let live = true;
    loadWorkbench({ period: "today", tools: [], asOfUtcMs: null })
      .then(async (next) => {
        if (!live) return;
        setView(next);
        setDraft(toDraft(next.settings));
        const page = await loadPage(listArgs(next, [], null, "", null));
        if (!live) return;
        replacePage(page.rows, page.nextCursor);
        keywordArmed.current = true;
      })
      .catch((error: unknown) => {
        if (live) setFatal(message(error));
      })
      .finally(() => {
        if (live) setLoading(false);
      });
    return () => {
      live = false;
    };
  }, [replacePage]);

  useEffect(() => {
    if (!panel) {
      setDrawerOn(false);
      return;
    }
    if (instant) {
      setDrawerOn(true);
      return;
    }
    setDrawerOn(false);
    const frame = window.requestAnimationFrame(() => setDrawerOn(true));
    return () => window.cancelAnimationFrame(frame);
  }, [panel, instant]);

  useEffect(() => {
    const onPointer = () => setInstant(false);
    window.addEventListener("pointerdown", onPointer);
    return () => window.removeEventListener("pointerdown", onPointer);
  }, []);

  const applyWorkbench = useCallback(
    async (next: Workbench) => {
      setView(next);
      setDraft(toDraft(next.settings));
      const pageRows = await loadList(next, localDay, keyword);
      if (selected && !pageRows.some((row) => row.eventUid === selected)) {
        setSelected(null);
        setInspector(null);
      }
    },
    [keyword, loadList, localDay, selected],
  );

  const changePeriod = useCallback(
    async (nextPeriod: PeriodId) => {
      if (!view || busy) return;
      setPeriod(nextPeriod);
      setBusy(true);
      setBanner(null);
      try {
        const next = await loadWorkbench({ period: nextPeriod, tools, asOfUtcMs: view.asOfUtcMs });
        await applyWorkbench(next);
      } catch (error) {
        setBanner(message(error));
      } finally {
        setBusy(false);
      }
    },
    [applyWorkbench, busy, tools, view],
  );

  const changeTools = useCallback(
    async (nextTools: string[]) => {
      if (!view || busy) return;
      setTools(nextTools);
      setBusy(true);
      setBanner(null);
      try {
        const next = await loadWorkbench({
          period,
          tools: nextTools,
          asOfUtcMs: view.asOfUtcMs,
        });
        setView(next);
        setDraft(toDraft(next.settings));
        const page = await loadPage(listArgs(next, nextTools, localDay, keyword, null));
        replacePage(page.rows, page.nextCursor);
        if (selected && !page.rows.some((row) => row.eventUid === selected)) {
          setSelected(null);
          setInspector(null);
        }
      } catch (error) {
        setBanner(message(error));
      } finally {
        setBusy(false);
      }
    },
    [busy, keyword, localDay, period, replacePage, selected, view],
  );

  const refresh = useCallback(async () => {
    if (!view || busy) return;
    setBusy(true);
    setBanner(null);
    try {
      const next = await refreshSources({ period, tools, asOfUtcMs: null });
      await applyWorkbench(next);
    } catch (error) {
      setBanner(message(error));
    } finally {
      setBusy(false);
    }
  }, [applyWorkbench, busy, period, tools, view]);

  const runDiscover = useCallback(async () => {
    if (!view || busy) return;
    setBusy(true);
    setBanner(null);
    try {
      const next = await discoverSources(viewArgs(null));
      await applyWorkbench(next);
    } catch (error) {
      setBanner(message(error));
    } finally {
      setBusy(false);
    }
  }, [applyWorkbench, busy, view, viewArgs]);

  const runFixtures = useCallback(async () => {
    if (!view || busy) return;
    setBusy(true);
    setBanner(null);
    try {
      const next = await loadFixtures(viewArgs(null));
      await applyWorkbench(next);
    } catch (error) {
      setBanner(message(error));
    } finally {
      setBusy(false);
    }
  }, [applyWorkbench, busy, view, viewArgs]);

  const save = useCallback(async () => {
    if (!view || !draft || busy) return;
    setBusy(true);
    setBanner(null);
    try {
      const next = await saveSettings(draft, viewArgs(view.asOfUtcMs));
      await applyWorkbench(next);
      setSettingsOpen(false);
    } catch (error) {
      setBanner(message(error));
    } finally {
      setBusy(false);
    }
  }, [applyWorkbench, busy, draft, view, viewArgs]);

  const selectDay = useCallback(
    async (day: string) => {
      if (!view || busy) return;
      const nextDay = localDay === day ? null : day;
      setLocalDay(nextDay);
      setBusy(true);
      try {
        const page = await loadPage(listArgs(view, tools, nextDay, keyword, null));
        replacePage(page.rows, page.nextCursor);
      } catch (error) {
        setBanner(message(error));
      } finally {
        setBusy(false);
      }
    },
    [busy, keyword, localDay, replacePage, tools, view],
  );

  const queryRef = useRef({ view, tools, localDay, keyword });
  queryRef.current = { view, tools, localDay, keyword };
  const keywordArmed = useRef(false);
  useEffect(() => {
    if (!keywordArmed.current) return;
    const handle = window.setTimeout(() => {
      const current = queryRef.current;
      if (!current.view) return;
      loadPage(listArgs(current.view, current.tools, current.localDay, current.keyword, null))
        .then((page) => replacePage(page.rows, page.nextCursor))
        .catch((error: unknown) => setBanner(message(error)));
    }, 160);
    return () => window.clearTimeout(handle);
  }, [keyword, replacePage]);

  const loadMore = useCallback(async () => {
    if (!view || !nextCursor || paging.current || trimmed) return;
    paging.current = true;
    try {
      const page = await loadPage(listArgs(view, tools, localDay, keyword, nextCursor));
      setRows((current) => {
        const merged = [...current, ...page.rows];
        if (merged.length <= WINDOW) return merged;
        setTrimmed(true);
        return merged.slice(merged.length - WINDOW);
      });
      setNextCursor(page.nextCursor);
    } catch (error) {
      setBanner(message(error));
    } finally {
      paging.current = false;
    }
  }, [keyword, localDay, nextCursor, tools, trimmed, view]);

  const backToLatest = useCallback(async () => {
    if (!view) return;
    setTrimmed(false);
    try {
      await loadList(view, localDay, keyword);
    } catch (error) {
      setBanner(message(error));
    }
  }, [keyword, loadList, localDay, view]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const typing = !!target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT");
      if (event.key === "/" && !typing) {
        event.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
        return;
      }
      if (typing) return;
      if (event.key === "Escape") {
        markInstant();
        if (settingsOpen) {
          setSettingsOpen(false);
          if (view) setDraft(toDraft(view.settings));
        } else {
          setInspector(null);
          setSelected(null);
        }
        return;
      }
      if (event.key === "1") void changePeriod("today");
      if (event.key === "2") void changePeriod("7d");
      if (event.key === "3") void changePeriod("30d");
      if (event.key === "4") void changePeriod("all");
      if (event.key === "r" || event.key === "R") void refresh();
      if ((event.key === "ArrowDown" || event.key === "ArrowUp") && view && rows.length > 0) {
        event.preventDefault();
        const index = rows.findIndex((row) => row.eventUid === selected);
        const nextIndex =
          event.key === "ArrowDown"
            ? Math.min(rows.length - 1, index < 0 ? 0 : index + 1)
            : Math.max(0, index < 0 ? 0 : index - 1);
        const row = rows[nextIndex];
        if (row) void openRow(row.eventUid, view.asOfUtcMs, true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [changePeriod, markInstant, openRow, refresh, rows, selected, settingsOpen, view]);

  const empty = !!view && view.sourceFiles === 0;
  const notes = useMemo(() => {
    if (!view) return [];
    return [...view.warnings, ...view.notices];
  }, [view]);

  return (
    <div className={instant ? "shell motion-instant" : "shell"}>
      <a className="skip" href="#ledger">
        跳到请求总账
      </a>
      <header className="chrome">
        <div className="brand">Agent 用量台</div>
        <div className="segment" role="group" aria-label="时间范围">
          {PERIODS.map((item) => (
            <button
              key={item.id}
              type="button"
              aria-pressed={period === item.id}
              disabled={!view || busy}
              onClick={() => void changePeriod(item.id)}
            >
              {item.label}
            </button>
          ))}
        </div>
        <label className="tool-filter">
          <span>工具</span>
          <select
            value={tools[0] ?? "all"}
            disabled={!view || busy}
            onChange={(event) => {
              const value = event.target.value;
              void changeTools(value === "all" ? [] : [value]);
            }}
          >
            <option value="all">全部</option>
            <option value="codex">Codex</option>
            <option value="antigravity">Antigravity</option>
          </select>
        </label>
        <label className="search">
          <span className="sr">搜索模型或会话</span>
          <input
            ref={searchRef}
            value={keyword}
            placeholder="搜索模型或会话"
            onChange={(event) => setKeyword(event.target.value)}
            disabled={!view}
          />
        </label>
        <button type="button" className="icon-button" onClick={() => void refresh()} disabled={!view || busy || empty}>
          <IconRefresh />
          <span>刷新</span>
        </button>
        <button
          type="button"
          className="icon-button"
          onClick={() => {
            if (!view) return;
            setDraft(toDraft(view.settings));
            setInstant(false);
            setSettingsOpen(true);
          }}
          disabled={!view}
        >
          <IconSettings />
          <span>设置</span>
        </button>
      </header>
      {banner && (
        <div className="banner" role="alert">
          <p>{banner}</p>
          <button type="button" onClick={() => setBanner(null)}>
            关闭
          </button>
        </div>
      )}
      {view && view.warnings.length > 0 && (
        <div className="notes">
          <button type="button" className="text-button" aria-expanded={notesOpen} onClick={() => setNotesOpen((open) => !open)}>
            {view.warnings.length} 条提示
          </button>
          {notesOpen && (
            <ul>
              {notes.map((note) => (
                <li key={note}>{note}</li>
              ))}
            </ul>
          )}
        </div>
      )}
      {loading && !view && <Skeleton />}
      {!loading && !view && (
        <section className="empty">
          <h1>账本没有打开</h1>
          <p>{fatal}</p>
          <button
            type="button"
            onClick={() => {
              setLoading(true);
              setFatal(null);
              loadWorkbench({ period, tools, asOfUtcMs: null })
                .then((next) => {
                  setView(next);
                  setDraft(toDraft(next.settings));
                  return loadList(next, localDay, keyword);
                })
                .catch((error: unknown) => setFatal(message(error)))
                .finally(() => setLoading(false));
            }}
          >
            再试一次
          </button>
        </section>
      )}
      {view && empty && (
        <section className="empty">
          <h1>还没有本地日志</h1>
          <p>用量台只读本机的 Codex 会话和 Antigravity 转写。不上传，也不保存对话正文。</p>
          <div className="actions">
            <button type="button" onClick={() => void runDiscover()} disabled={busy}>
              自动探测本机与 WSL2 目录
            </button>
            <button
              type="button"
              onClick={() => {
                setDraft(toDraft(view.settings));
                setInstant(false);
                setSettingsOpen(true);
              }}
            >
              手动添加日志目录
            </button>
            {view.settings.fixturesAvailable && (
              <button type="button" onClick={() => void runFixtures()} disabled={busy}>
                载入随附示例日志
              </button>
            )}
          </div>
        </section>
      )}
      {view && !empty && (
        <>
          <section className="horizon" aria-label="配额地平线">
            {view.quotas.map((lane) => (
              <div className="lane" key={lane.tool}>
                <span className={lane.tool === "antigravity" ? "dot agy" : "dot cdx"} />
                <span className="lane-name">
                  {lane.title}
                  {lane.plan ? ` ${lane.plan}` : ""}
                </span>
                {lane.buckets.length === 0 ? (
                  <span className="lane-note">{lane.note}</span>
                ) : (
                  <div className="buckets">
                    {lane.buckets.map((bucket) => (
                      <div className="bucket" key={bucket.bucketId}>
                        <Track ratio={bucket.remainingRatio} tool={lane.tool} pressure={bucket.pressure} />
                        <span>
                          {bucket.title} {bucket.remainingText}
                        </span>
                        <span className="muted">{bucket.resetLabel}</span>
                      </div>
                    ))}
                  </div>
                )}
                <span className={lane.freshness === "stale" || lane.freshness === "none" ? "fresh stale" : "fresh"}>
                  {lane.freshnessLabel}
                </span>
              </div>
            ))}
          </section>
          <section className="metrics" aria-label="本期合计">
            <Metric label="总 Token" value={formatTokens(view.summary.totalTokens)} />
            <Metric label="缓存命中率" value={formatRate(view.summary.cacheHitRate)} />
            <Metric
              label="估算清单费用"
              value={view.summary.costLabel}
              note={
                view.summary.costState === "estimated" && view.summary.unpricedRequests > 0
                  ? `${formatCount(view.summary.unpricedRequests)} 未定价`
                  : undefined
              }
              caption={view.summary.priceNote}
            />
            <Metric label="请求次数" value={`${formatCount(view.summary.requests)} 次`} />
          </section>
          <section className="charts">
            <div className="chart">
              <h2>趋势</h2>
              <Trend points={view.trend} />
            </div>
            <div className="chart">
              <h2>工具与模型</h2>
              <Breakdown items={view.breakdowns.byModel.length > 0 ? view.breakdowns.byModel : view.breakdowns.byTool} />
            </div>
          </section>
          <section className="heat-wrap">
            <div className="heat-head">
              <h2>53 周活动</h2>
              <div className="segment" role="group" aria-label="热力口径">
                <button type="button" aria-pressed={heatMetric === "token"} onClick={() => setHeatMetric("token")}>
                  按 Token
                </button>
                <button type="button" aria-pressed={heatMetric === "request"} onClick={() => setHeatMetric("request")}>
                  按次数
                </button>
              </div>
              {localDay && (
                <button type="button" className="chip" onClick={() => void selectDay(localDay)}>
                  已选: {localDay} ×
                </button>
              )}
            </div>
            <div className="heat" role="grid" aria-label="按周的用量">
              <div className="weekdays" aria-hidden="true">
                {"一二三四五六日".split("").map((day) => (
                  <span key={day}>{day}</span>
                ))}
              </div>
              <div className="cells">
                {view.heatmap.cells.map((cell) => (
                  <HeatButton
                    key={cell.localDay}
                    cell={cell}
                    metric={heatMetric}
                    selected={localDay === cell.localDay}
                    onPick={() => void selectDay(cell.localDay)}
                  />
                ))}
              </div>
            </div>
          </section>
          <section className={panel ? "stage has-drawer" : "stage"}>
            <div className="ledger" id="ledger">
              <div className="ledger-head" aria-hidden="true">
                <span>时间</span>
                <span>工具</span>
                <span>模型</span>
                <span>构成</span>
                <span className="num">Token</span>
                <span className="num">费用</span>
              </div>
              {trimmed && (
                <button type="button" className="text-button latest" onClick={() => void backToLatest()}>
                  回到最新
                </button>
              )}
              <List
                rows={rows}
                selected={selected}
                parentRef={listRef}
                onNearEnd={() => void loadMore()}
                onPick={(uid) => view && void openRow(uid, view.asOfUtcMs, false)}
              />
            </div>
            {panel && (
              <aside className={drawerOn ? "drawer open" : "drawer"} aria-label={panel === "settings" ? "设置" : "请求检视"}>
                {panel === "settings" && draft ? (
                  <Settings
                    draft={draft}
                    busy={busy}
                    onChange={setDraft}
                    onClose={() => {
                      markInstant();
                      setSettingsOpen(false);
                      if (view) setDraft(toDraft(view.settings));
                    }}
                    onSave={() => void save()}
                  />
                ) : inspector ? (
                  <Inspector
                    detail={inspector}
                    copied={copied}
                    locateNote={locateNote}
                    onClose={() => {
                      markInstant();
                      setInspector(null);
                      setSelected(null);
                    }}
                    onCopy={async () => {
                      try {
                        await navigator.clipboard.writeText(inspector.row.sessionId);
                        setCopied(true);
                      } catch {
                        setBanner("复制没有完成。会话号可以手动选中。");
                      }
                    }}
                    onLocate={async () => {
                      try {
                        const result = await locateSource(inspector.row.eventUid, view.asOfUtcMs);
                        setLocateNote(result.opened ? result.path : `${result.path}（文件管理器没有打开）`);
                      } catch (error) {
                        setBanner(message(error));
                      }
                    }}
                  />
                ) : null}
              </aside>
            )}
          </section>
        </>
      )}
      {view && empty && settingsOpen && draft && (
        <section className="stage has-drawer settings-only">
          <aside className={drawerOn ? "drawer open" : "drawer"} aria-label="设置">
            <Settings
              draft={draft}
              busy={busy}
              onChange={setDraft}
              onClose={() => {
                markInstant();
                setSettingsOpen(false);
                setDraft(toDraft(view.settings));
              }}
              onSave={() => void save()}
            />
          </aside>
        </section>
      )}
      <footer className="status">
        <span>/ 搜索</span>
        <span>1–4 周期</span>
        <span>R 刷新</span>
        <span>↑↓ 行</span>
        <span>Esc 关闭</span>
        {view && <span className="muted">{view.settings.timezone}</span>}
      </footer>
    </div>
  );
}

function Metric({
  label,
  value,
  note,
  caption,
}: {
  label: string;
  value: string;
  note?: string;
  caption?: string;
}) {
  return (
    <div className="metric">
      <div className="metric-label">{label}</div>
      <div className="metric-value">
        <span>{value}</span>
        {note && <span className="metric-note">{note}</span>}
      </div>
      {caption && <div className="metric-caption">{caption}</div>}
    </div>
  );
}

function Track({ ratio, tool, pressure }: { ratio: number | null; tool: string; pressure: string }) {
  const width = ratio == null ? 0 : Math.max(0, Math.min(1, ratio)) * 72;
  const fill = pressure === "danger" ? "fill-danger" : pressure === "warn" ? "fill-warn" : tool === "antigravity" ? "fill-agy" : "fill-cdx";
  return (
    <svg className="track" viewBox="0 0 72 6" width="72" height="6" aria-hidden="true">
      <rect width="72" height="6" className="track-bg" rx="1" />
      <rect width={width} height="6" className={fill} rx="1" />
    </svg>
  );
}

function Trend({ points }: { points: Workbench["trend"] }) {
  if (points.length === 0) return <p className="muted">这个范围没有趋势点。</p>;
  const n = points.length;
  const labelEvery = n <= 14 ? 1 : Math.ceil(n / 8);
  return (
    <div className="trend-plot">
      <svg viewBox={`0 0 ${n} 100`} preserveAspectRatio="none" role="img" aria-label="用量趋势">
        {points.map((point, index) => {
          const h = point.tokenShare <= 0 ? 0 : Math.max(point.tokenShare * 100, 3);
          return <rect key={point.key} x={index + 0.18} y={100 - h} width={0.64} height={h} className="bar" />;
        })}
      </svg>
      <div className="trend-axis">
        {points.map((point, index) => (
          <span key={point.key}>{index % labelEvery === 0 || index === n - 1 ? point.axisLabel : ""}</span>
        ))}
      </div>
    </div>
  );
}

function Breakdown({ items }: { items: Workbench["breakdowns"]["byModel"] }) {
  if (items.length === 0) return <p className="muted">这个范围没有拆分。</p>;
  const height = items.length * 28;
  return (
    <svg className="split" viewBox={`0 0 360 ${height}`} role="img" aria-label="模型拆分">
      {items.map((item, index) => {
        const y = index * 28;
        const w = item.tokenShare <= 0 ? 0 : Math.max(item.tokenShare * 120, 2);
        return (
          <g key={item.key}>
            <foreignObject x="0" y={y + 4} width="150" height="20">
              <div className="split-label">{item.label}</div>
            </foreignObject>
            <rect x="156" y={y + 8} width={w} height="8" className="bar" />
            <text x="356" y={y + 17} textAnchor="end" className="axis">
              {item.costLabel}
            </text>
          </g>
        );
      })}
    </svg>
  );
}

function HeatButton({
  cell,
  metric,
  selected,
  onPick,
}: {
  cell: HeatCell;
  metric: "token" | "request";
  selected: boolean;
  onPick: () => void;
}) {
  const level = metric === "token" ? cell.tokenLevel : cell.requestLevel;
  const tone = cell.inFuture ? "future" : cell.covered ? `heat-${level}` : "hatch";
  return (
    <button
      type="button"
      className={selected ? `cell ${tone} is-selected` : `cell ${tone}`}
      disabled={cell.inFuture}
      aria-label={`${cell.localDay} ${cell.requests} 次`}
      aria-pressed={selected}
      onClick={onPick}
    />
  );
}

function List({
  rows,
  selected,
  parentRef,
  onNearEnd,
  onPick,
}: {
  rows: LedgerRow[];
  selected: string | null;
  parentRef: { current: HTMLDivElement | null };
  onNearEnd: () => void;
  onPick: (uid: string) => void;
}) {
  const onScroll = (event: UIEvent<HTMLDivElement>) => {
    const el = event.currentTarget;
    if (el.scrollTop + el.clientHeight >= el.scrollHeight - 48) onNearEnd();
  };
  return (
    <div className="rows" ref={parentRef} onScroll={onScroll}>
      {rows.length === 0 ? (
        <p className="muted pad">这个范围内没有请求。</p>
      ) : (
        rows.map((row) => {
          const status = row.displayStatus === "error" ? "danger" : row.displayStatus === "ok" ? "" : "warn";
          return (
            <button
              key={row.eventUid}
              type="button"
              className={selected === row.eventUid ? "row is-selected" : "row"}
              onClick={() => onPick(row.eventUid)}
            >
              <span className="time">{row.localTime}</span>
              <span className="tool">
                <i className={row.tool === "antigravity" ? "dot agy" : "dot cdx"} />
                {toolLabel(row.tool)}
              </span>
              <span className="model">
                {status && <em className={status}>{row.displayStatusLabel}</em>}
                <span>{modelLabel(row)}</span>
              </span>
              <Microbar row={row} />
              <span className="num">{formatTokens(row.totalTokens)}</span>
              <span className={row.cost.label === "未定价" ? "num warn" : "num"}>{row.cost.label}</span>
            </button>
          );
        })
      )}
    </div>
  );
}

function Microbar({ row }: { row: LedgerRow }) {
  const uncached = row.uncachedInput;
  const cached = row.cachedInput + row.cacheWrite;
  const output = row.visibleOutput + row.reasoningOutput;
  const sum = uncached + cached + output;
  if (sum <= 0) {
    return (
      <svg className="micro" viewBox="0 0 48 6" width="48" height="6" aria-hidden="true">
        <rect width="48" height="6" className="micro-empty" rx="1" />
      </svg>
    );
  }
  const a = (uncached / sum) * 48;
  const b = (cached / sum) * 48;
  return (
    <svg className="micro" viewBox="0 0 48 6" width="48" height="6" aria-hidden="true">
      <rect width={a} height="6" className="micro-in" />
      <rect x={a} width={b} height="6" className="micro-cache" />
      <rect x={a + b} width={Math.max(48 - a - b, 0)} height="6" className="micro-out" />
    </svg>
  );
}

function Inspector({
  detail,
  copied,
  locateNote,
  onClose,
  onCopy,
  onLocate,
}: {
  detail: InspectorView;
  copied: boolean;
  locateNote: string | null;
  onClose: () => void;
  onCopy: () => void;
  onLocate: () => void;
}) {
  const row = detail.row;
  const status = row.displayStatus === "error" ? "danger" : row.displayStatus === "ok" ? "" : "warn";
  return (
    <div className="panel">
      <div className="panel-head">
        <div>
          <div className="panel-kicker">
            <i className={row.tool === "antigravity" ? "dot agy" : "dot cdx"} />
            {toolLabel(row.tool)}
            {status ? <em className={status}>{row.displayStatusLabel}</em> : <span>{row.displayStatusLabel}</span>}
          </div>
          <div className="panel-time">{detail.localTime}</div>
        </div>
        <button type="button" className="icon-button" onClick={onClose} aria-label="关闭">
          <IconClose />
        </button>
      </div>
      <dl className="facts">
        <dt>模型</dt>
        <dd>{modelLabel(row)}</dd>
        <dt>会话</dt>
        <dd className="session">
          <span>{row.sessionId}</span>
          <button type="button" onClick={onCopy}>
            {copied ? "已复制" : "复制"}
          </button>
        </dd>
      </dl>
      <dl className="facts nums">
        <dt>未缓存输入</dt>
        <dd>{formatCount(row.uncachedInput)}</dd>
        <dt>缓存读取</dt>
        <dd>{formatCount(row.cachedInput)}</dd>
        <dt>缓存写入</dt>
        <dd>{formatCount(row.cacheWrite)}</dd>
        <dt>可见输出</dt>
        <dd>{formatCount(row.visibleOutput)}</dd>
        <dt>推理输出</dt>
        <dd>{formatCount(row.reasoningOutput)}</dd>
        <dt>合计</dt>
        <dd>{formatCount(row.totalTokens)}</dd>
        <dt>缓存命中</dt>
        <dd>{formatRate(row.cacheHitRate)}</dd>
        <dt>费用</dt>
        <dd>
          {row.cost.label}
          {row.cost.basisLabel ? ` · ${row.cost.basisLabel}` : ""}
        </dd>
        <dt>完整度</dt>
        <dd>{completenessLabel(row.tokenCompleteness)}</dd>
      </dl>
      <p className="path">
        {detail.sourcePath.split("/").map((part, index, all) => (
          <span key={`${part}-${index}`}>
            {index > 0 ? "/" : ""}
            {part}
            {index < all.length - 1 ? <wbr /> : null}
          </span>
        ))}
      </p>
      <button type="button" onClick={onLocate}>
        定位来源文件
      </button>
      {locateNote && <p className="muted">{locateNote}</p>}
    </div>
  );
}

function Settings({
  draft,
  busy,
  onChange,
  onClose,
  onSave,
}: {
  draft: SettingsDraft;
  busy: boolean;
  onChange: (next: SettingsDraft) => void;
  onClose: () => void;
  onSave: () => void;
}) {
  return (
    <form
      className="panel"
      onSubmit={(event) => {
        event.preventDefault();
        onSave();
      }}
    >
      <div className="panel-head">
        <h2>设置</h2>
        <button type="button" className="icon-button" onClick={onClose} aria-label="关闭">
          <IconClose />
        </button>
      </div>
      <label className="field">
        <span>时区</span>
        <input value={draft.timezone} onChange={(event) => onChange({ ...draft, timezone: event.target.value })} />
      </label>
      <label className="field">
        <span>外观</span>
        <select value={draft.appearance} onChange={(event) => onChange({ ...draft, appearance: event.target.value })}>
          <option value="system">跟随系统</option>
          <option value="light">浅色</option>
          <option value="dark">深色</option>
        </select>
      </label>
      <label className="check">
        <input
          type="checkbox"
          checked={draft.wslEnabled}
          onChange={(event) => onChange({ ...draft, wslEnabled: event.target.checked })}
        />
        <span>刷新时扫描 WSL2 目录</span>
      </label>
      <PathList
        label="Codex 目录"
        paths={draft.codexRoots}
        onChange={(codexRoots) => onChange({ ...draft, codexRoots })}
      />
      <PathList
        label="Antigravity 目录"
        paths={draft.antigravityRoots}
        onChange={(antigravityRoots) => onChange({ ...draft, antigravityRoots })}
      />
      <button type="submit" disabled={busy}>
        保存
      </button>
    </form>
  );
}

function PathList({ label, paths, onChange }: { label: string; paths: string[]; onChange: (paths: string[]) => void }) {
  const [value, setValue] = useState("");
  return (
    <div className="field">
      <span>{label}</span>
      <ul className="paths">
        {paths.map((path) => (
          <li key={path}>
            <span>{path}</span>
            <button type="button" onClick={() => onChange(paths.filter((item) => item !== path))}>
              移除
            </button>
          </li>
        ))}
      </ul>
      <div className="add-path">
        <input value={value} onChange={(event) => setValue(event.target.value)} placeholder="目录路径" />
        <button
          type="button"
          onClick={() => {
            const next = value.trim();
            if (!next || paths.includes(next)) return;
            onChange([...paths, next]);
            setValue("");
          }}
        >
          添加
        </button>
      </div>
    </div>
  );
}

function Skeleton() {
  return (
    <div className="skeleton" aria-busy="true" aria-label="正在读取本地账本">
      <div className="block h1" />
      <div className="block h2" />
      <div className="block h3" />
    </div>
  );
}

function IconRefresh() {
  return (
    <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
      <path d="M13.2 8a5.2 5.2 0 1 1-1.5-3.6" fill="none" stroke="currentColor" strokeWidth="1.4" />
      <path d="M13.4 2.4V5.6H10.2" fill="none" stroke="currentColor" strokeWidth="1.4" />
    </svg>
  );
}

function IconSettings() {
  return (
    <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
      <circle cx="8" cy="8" r="2.1" fill="none" stroke="currentColor" strokeWidth="1.4" />
      <path
        d="M8 1.8v1.6M8 12.6v1.6M1.8 8h1.6M12.6 8h1.6M3.4 3.4l1.1 1.1M11.5 11.5l1.1 1.1M12.6 3.4l-1.1 1.1M4.5 11.5l-1.1 1.1"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.4"
      />
    </svg>
  );
}

function IconClose() {
  return (
    <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
      <path d="M4 4l8 8M12 4l-8 8" fill="none" stroke="currentColor" strokeWidth="1.4" />
    </svg>
  );
}
