import { invoke } from "@tauri-apps/api/core";
import type {
  InspectorView,
  LedgerPage,
  LocateResult,
  PeriodId,
  SettingsDraft,
  Workbench,
} from "./dto";

export interface ViewArgs {
  period: PeriodId;
  tools: string[];
  asOfUtcMs: number | null;
}

export function loadWorkbench(args: ViewArgs): Promise<Workbench> {
  return invoke<Workbench>("workbench", { args });
}

export function loadPage(args: {
  asOfUtcMs: number;
  limit: number;
  cursor: string | null;
  tools: string[];
  localDay: string | null;
  fromDay: string | null;
  toDay: string | null;
  keyword: string | null;
}): Promise<LedgerPage> {
  return invoke<LedgerPage>("request_page", { args });
}

export function loadInspector(eventUid: string, asOfUtcMs: number): Promise<InspectorView | null> {
  return invoke<InspectorView | null>("inspect_request", {
    args: { eventUid, asOfUtcMs },
  });
}

export function refreshSources(args: ViewArgs): Promise<Workbench> {
  return invoke<Workbench>("refresh_sources", { args });
}

export function saveSettings(settings: SettingsDraft, view: ViewArgs): Promise<Workbench> {
  return invoke<Workbench>("save_settings", { args: { settings, view } });
}

export function discoverSources(args: ViewArgs): Promise<Workbench> {
  return invoke<Workbench>("discover_sources", { args });
}

export function loadFixtures(args: ViewArgs): Promise<Workbench> {
  return invoke<Workbench>("load_fixtures", { args });
}

export function locateSource(eventUid: string, asOfUtcMs: number): Promise<LocateResult> {
  return invoke<LocateResult>("locate_source", { args: { eventUid, asOfUtcMs } });
}
