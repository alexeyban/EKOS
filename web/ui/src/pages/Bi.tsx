// RFC 0320 §4.2 (P7.16): Superset in the shell — the console's own origin serves it at /bi/, signed in once
// (P7.14), so the page frames it. `?path=` deep-links into Superset (a dashboard, a chart); only a path under
// /bi/ is framed, never another origin or an escape from /bi/.

import { useQuery } from "@tanstack/react-query";
import { useCallback } from "react";
import { type NavigateFunction, useNavigate, useSearchParams } from "react-router-dom";
import { api } from "../api/client";
import { Empty, PageHead, Skeleton } from "../ui";

export const BI_HOME = "/bi/superset/welcome/";

/** The path to frame: `path` when it is a plain path under /bi/, else Superset's welcome page. */
export function biPath(path: string | null): string {
  if (!path?.startsWith("/bi/") || path.includes("..") || path.includes("//") || /[\\\s]/.test(path)) {
    return BI_HOME;
  }
  return path;
}

/** A dashboard's path in Superset, framed alone (`standalone`) or as Superset shows it. */
export function dashboardPath(id: number, standalone = false): string {
  return `/bi/superset/dashboard/${id}/${standalone ? "?standalone=1" : ""}`;
}

/** A link inside Superset that names a console page (same origin, under `/w/`): its path, else null. */
export function consolePathOf(href: string, origin: string): string | null {
  let url: URL;
  try {
    url = new URL(href, origin);
  } catch {
    return null;
  }
  if (url.origin !== origin || !url.pathname.startsWith("/w/")) return null;
  return url.pathname + url.search + url.hash;
}

/** RFC 0320 §4.2: a framed Superset page does not leave its frame, so a link back to a console page (the health
 * header's mart links, a description's trace link) would go nowhere. The frame shares the console's origin: on
 * load, a click on such a link is caught and opened in the console instead. Other links are left as they are. */
export function useConsoleLinks(): (frame: HTMLIFrameElement | null) => void {
  const navigate = useNavigate();
  // A ref callback: the listener is added to the element, so the frame carries no JSX event handler.
  return useCallback(
    (frame) => frame?.addEventListener("load", () => catchConsoleLinks(frame, navigate)),
    [navigate],
  );
}

function catchConsoleLinks(frame: HTMLIFrameElement, navigate: NavigateFunction) {
  let doc: Document | null = null;
  try {
    doc = frame.contentDocument;
  } catch {
    return; // another origin: nothing to do
  }
  doc?.addEventListener(
    "click",
    (ev) => {
      if (ev.defaultPrevented || ev.button !== 0 || ev.metaKey || ev.ctrlKey || ev.shiftKey || ev.altKey) return;
      const a = (ev.target as Element | null)?.closest?.("a[href]");
      if (!a || a.getAttribute("target") === "_blank") return;
      const path = consolePathOf(a.getAttribute("href") ?? "", window.location.origin);
      if (!path) return;
      ev.preventDefault();
      ev.stopPropagation();
      navigate(path);
    },
    true,
  );
}

export function useBiStatus() {
  return useQuery({
    queryKey: ["bi-status"],
    queryFn: () => api<{ enabled: boolean; base: string }>("/bi/status"),
    staleTime: 60_000,
  });
}

export function Bi() {
  const [params] = useSearchParams();
  const status = useBiStatus();
  const frameRef = useConsoleLinks();
  const src = biPath(params.get("path"));
  if (status.isPending) return <Skeleton rows={4} label="loading BI" />;
  if (!status.data?.enabled) {
    return (
      <Empty title="No BI module here" icon="dashboard">
        This install has no Superset behind the console, or your sign-in cannot open it (an API token never
        can).
      </Empty>
    );
  }
  return (
    <div className="bi-page">
      <PageHead title="BI" sub="Superset, signed in with your console sign-in." />
      <iframe className="bi-frame" title="Superset" src={src} ref={frameRef} />
    </div>
  );
}
