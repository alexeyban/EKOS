// RFC 0320 §4.2 (P7.16): Superset in the shell — the console's own origin serves it at /bi/, signed in once
// (P7.14), so the page frames it. `?path=` deep-links into Superset (a dashboard, a chart); only a path under
// /bi/ is framed, never another origin or an escape from /bi/.

import { useQuery } from "@tanstack/react-query";
import { useSearchParams } from "react-router-dom";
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
      <iframe className="bi-frame" title="Superset" src={src} />
    </div>
  );
}
