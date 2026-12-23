// EKOS Studio spike (P7.2): a dashboard banner and a chart panel contributed by an extension, both fed by the
// extension's own backend route, which calls EKOS over MCP as the signed-in person.
import React, { useEffect, useState } from "react";
import { views } from "@apache-superset/core";

type State = { user?: string; object?: string; ekos?: unknown; error?: string };

function useEkos(kind: "dashboard" | "chart", id: string | null): State | null {
  const [s, setS] = useState<State | null>(null);
  useEffect(() => {
    if (!id) return;
    // Superset may be served under a prefix (SUPERSET_APP_ROOT): keep whatever precedes its own pages.
    const root = window.location.pathname.replace(/\/(superset|explore|dashboard)\/.*$/, "");
    fetch(`${root}/extensions/ekos/studio-spike/state?kind=${kind}&id=${encodeURIComponent(id)}`, {
      credentials: "same-origin",
    })
      .then((r) => r.json())
      .then((j) => setS(j.result ?? { error: JSON.stringify(j) }))
      .catch((e) => setS({ error: String(e) }));
  }, [kind, id]);
  return s;
}

function Banner() {
  const m = window.location.pathname.match(/\/dashboard\/([^/]+)/);
  const s = useEkos("dashboard", m ? m[1] : null);
  return (
    <div data-testid="ekos-banner" style={{ padding: "8px 16px", background: "#eef6ee", borderBottom: "1px solid #9c9" }}>
      <strong>EKOS (extension banner)</strong> · dashboard {m ? m[1] : "?"} ·{" "}
      {s ? (s.error ? `error: ${s.error}` : `asked EKOS as ${s.user}: ${JSON.stringify(s.ekos)}`) : "asking EKOS…"}
    </div>
  );
}

function Lineage() {
  const p = new URLSearchParams(window.location.search);
  const id = p.get("slice_id") ?? p.get("form_data_key") ?? null;
  const s = useEkos("chart", id);
  return (
    <div data-testid="ekos-lineage" style={{ padding: 12 }}>
      <h4>Where does this number come from (extension panel)</h4>
      <div>chart {id ?? "?"}</div>
      <pre style={{ whiteSpace: "pre-wrap" }}>{s ? JSON.stringify(s, null, 1) : "asking EKOS…"}</pre>
    </div>
  );
}

views.registerView({ id: "ekos.studio-spike.banner", name: "EKOS state" }, "dashboard.panel", () => <Banner />);
views.registerView({ id: "ekos.studio-spike.lineage", name: "Where does this number come from" }, "explore.panel", () => <Lineage />);
