import { type MouseEvent, useMemo, useSyncExternalStore } from "react";
import type { Tab } from "../layout/detail/TabBar";
import { isDemo } from "./demo-mode";

export type EvidenceKind = "entry" | "span" | "snapshot" | "interaction" | "warning";
export interface EvidenceFocus {
  kind: EvidenceKind;
  id: number;
}
export interface EvidenceLocation {
  runId: string;
  testId?: string;
  tab: Tab;
  focus?: EvidenceFocus;
  pointer?: string;
  traceId?: string;
  errorOpen: boolean;
  full: boolean;
  context: number;
  metrics?: { name: string; labels: string };
}
export type Location =
  | { kind: "home" }
  | { kind: "admin" }
  | { kind: "invalid" }
  | { kind: "evidence"; value: EvidenceLocation };
export function basePath(): string {
  if (typeof document === "undefined") return "";
  if (isDemo) return window.location.pathname.replace(/\/(?:index\.html)?$/, "");
  return document.querySelector('meta[name="stove-base"]')?.getAttribute("content") ?? "";
}
export const appPath = (path: string) =>
  `${basePath()}${isDemo && !path.startsWith("/api/") ? "/#" : ""}${path}`;
export const encodeComponent = (value: string) =>
  encodeURIComponent(value).replace(
    /[!'()*]/g,
    (char) => `%${char.charCodeAt(0).toString(16).toUpperCase()}`,
  );
export const evidencePath = (run: string, test?: string) =>
  `/runs/${encodeComponent(run)}${test === undefined ? "" : `/tests/${encodeComponent(test)}`}`;
export const focusTab = (kind: EvidenceKind): Tab =>
  (
    ({
      entry: "timeline",
      span: "trace",
      snapshot: "snapshots",
      interaction: "mocks",
      warning: "mocks",
    }) as const
  )[kind];

export function parseLocation(pathname: string, search: string): Location {
  const path = pathname.replace(/\/+$/, "") || "/";
  if (path === "/") return { kind: "home" };
  if (path === "/admin") return { kind: "admin" };
  const match = /^\/runs\/([^/]+)(?:\/tests\/([^/]+))?$/.exec(path);
  if (!match) return { kind: "invalid" };
  try {
    const runId = decodeURIComponent(match[1]);
    const testId = match[2] === undefined ? undefined : decodeURIComponent(match[2]);
    if (!runId || testId === "") return { kind: "invalid" };
    const params = new URLSearchParams(search);
    for (const key of ["tab", "focus", "pointer", "full", "context", "trace"])
      if (params.getAll(key).length > 1) return { kind: "invalid" };
    const tab = params.get("tab") ?? "timeline";
    if (!["timeline", "trace", "snapshots", "mocks", "flow"].includes(tab))
      return { kind: "invalid" };
    let focus: EvidenceFocus | undefined;
    const target = params.get("focus");
    if (target !== null && target !== "error") {
      const parts = /^(entry|span|snapshot|interaction|warning):([1-9]\d*)$/.exec(target);
      if (!parts || !Number.isSafeInteger(Number(parts[2]))) return { kind: "invalid" };
      focus = { kind: parts[1] as EvidenceKind, id: Number(parts[2]) };
      if (!testId && ["entry", "snapshot"].includes(focus.kind)) return { kind: "invalid" };
    }
    if (target === "error" && !testId) return { kind: "invalid" };
    const traceId = params.get("trace") ?? undefined;
    if (traceId !== undefined && (!traceId.trim() || tab !== "trace" || target !== null))
      return { kind: "invalid" };
    const pointer = params.get("pointer") ?? undefined;
    if (
      pointer !== undefined &&
      (focus?.kind !== "snapshot" ||
        (pointer !== "" && (!pointer.startsWith("/") || /~(?![01])/u.test(pointer))))
    )
      return { kind: "invalid" };
    if (params.has("full") && params.get("full") !== "1") return { kind: "invalid" };
    if (params.has("context") && !/^(0|[1-9]\d*)$/.test(params.get("context") ?? ""))
      return { kind: "invalid" };
    const context = params.has("context") ? Number(params.get("context")) : 10;
    if (!Number.isInteger(context) || context < 0 || context > 100) return { kind: "invalid" };
    return {
      kind: "evidence",
      value: {
        runId,
        ...(params.has("metric") && !testId
          ? {
              metrics: { name: params.get("metric") ?? "", labels: params.get("labels") ?? "" },
            }
          : {}),
        testId,
        tab: focus ? focusTab(focus.kind) : (tab as Tab),
        focus,
        pointer,
        traceId,
        errorOpen: target === "error",
        context,
        full: params.get("full") === "1",
      },
    };
  } catch {
    return { kind: "invalid" };
  }
}

const subscribe = (listener: () => void) => {
  window.addEventListener("popstate", listener);
  window.addEventListener("hashchange", listener);
  return () => {
    window.removeEventListener("popstate", listener);
    window.removeEventListener("hashchange", listener);
  };
};
const snapshot = () =>
  isDemo ? window.location.hash.slice(1) || "/" : window.location.pathname + window.location.search;
export function locationSearch(): string {
  const location = snapshot();
  const index = location.indexOf("?");
  return index < 0 ? "" : location.slice(index);
}
export function useLocation(): Location {
  const location = useSyncExternalStore(subscribe, snapshot);
  const prefix = isDemo ? "" : basePath();
  return useMemo(() => {
    const index = location.indexOf("?");
    const pathname = index < 0 ? location : location.slice(0, index);
    const search = index < 0 ? "" : location.slice(index);
    let relative = pathname;
    if (prefix && pathname.startsWith(`${prefix}/`)) {
      relative = pathname.slice(prefix.length);
    } else if (pathname === prefix) {
      relative = "/";
    }
    return parseLocation(relative, search);
  }, [location, prefix]);
}
export function navigateTo(path: string, replace = false) {
  const destination = appPath(path);
  if ((isDemo ? path : destination) === snapshot()) return;
  window.history[replace ? "replaceState" : "pushState"](null, "", destination);
  window.dispatchEvent(new PopStateEvent("popstate"));
}

/** Leave modified clicks to the browser so links can still open in a new tab. */
export function navigateLink(event: MouseEvent<HTMLAnchorElement>, path: string) {
  if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey)
    return;
  event.preventDefault();
  navigateTo(path);
}
