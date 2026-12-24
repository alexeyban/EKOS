import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import React from "react";
import ReactDOM from "react-dom/client";
import { createBrowserRouter, RouterProvider } from "react-router-dom";
import { Layout } from "./Layout";
// RFC 0261 §2.7: the fonts ship in the bundle; an offline console or app cannot fetch them.
import "@fontsource-variable/inter";
import "@fontsource/jetbrains-mono/400.css";
import "@fontsource/jetbrains-mono/600.css";
import "./index.css";
// The page pass (RFC 0261 §2.7): each group of pages keeps its rules in its own file, loaded after
// index.css so a page rule there wins over an older one with the same specificity.
import "./styles/decide.css";
import "./styles/forms.css";
import "./styles/explore.css";

const queryClient = new QueryClient({
  defaultOptions: { queries: { retry: false, refetchOnWindowFocus: false } },
});

// RFC 0136 §7 (performance pass) — every page used to be a top-level `import`, so the whole
// console (every page's own dependencies, `recharts` for `Dashboard` included) shipped as one
// eagerly-loaded bundle regardless of which single page a visit actually needed. React Router's
// per-route `lazy` (v6.4+) splits each page into its own chunk, fetched only when its route is
// visited — the same lazy-loading `GraphCanvas` already used on its own, just applied
// consistently at the route level instead of one component at a time.
const router = createBrowserRouter([
  {
    path: "/",
    element: <Layout />,
    children: [
      {
        index: true,
        lazy: () => import("./pages/Workspaces").then((m) => ({ Component: m.Workspaces })),
      },
      {
        path: "schedules",
        lazy: () => import("./pages/Schedules").then((m) => ({ Component: m.Schedules })),
      },
      {
        path: "admin",
        lazy: () => import("./pages/Admin").then((m) => ({ Component: m.Admin })),
      },
      {
        path: "channels",
        lazy: () => import("./pages/Channels").then((m) => ({ Component: m.Channels })),
      },
      {
        path: "settings",
        lazy: () => import("./pages/Settings").then((m) => ({ Component: m.Settings })),
      },
      {
        path: "runs/:runId",
        lazy: () => import("./pages/RunDetail").then((m) => ({ Component: m.RunDetail })),
      },
      {
        path: "w/:id",
        lazy: () =>
          import("./WorkspaceShell").then((m) => ({ Component: m.WorkspaceShell })),
        children: [
          {
            index: true,
            lazy: () => import("./pages/Dashboard").then((m) => ({ Component: m.Dashboard })),
          },
          {
            path: "graph",
            lazy: () => import("./pages/Graph").then((m) => ({ Component: m.Graph })),
          },
          { path: "run", lazy: () => import("./pages/Run").then((m) => ({ Component: m.Run })) },
          {
            path: "runs",
            lazy: () => import("./pages/Runs").then((m) => ({ Component: m.Runs })),
          },
          {
            path: "evals",
            lazy: () => import("./pages/Evals").then((m) => ({ Component: m.Evals })),
          },
          {
            path: "evals/:file",
            lazy: () =>
              import("./pages/EvalDetail").then((m) => ({ Component: m.EvalDetail })),
          },
          {
            path: "semantics",
            lazy: () => import("./pages/Semantics").then((m) => ({ Component: m.Semantics })),
          },
          {
            path: "conflicts",
            lazy: () => import("./pages/Conflicts").then((m) => ({ Component: m.Conflicts })),
          },
          {
            path: "questions",
            lazy: () => import("./pages/Questions").then((m) => ({ Component: m.Questions })),
          },
          {
            path: "interaction",
            lazy: () => import("./pages/Interaction").then((m) => ({ Component: m.Interaction })),
          },
          {
            path: "inbox",
            lazy: () => import("./pages/Inbox").then((m) => ({ Component: m.Inbox })),
          },
          {
            path: "annotations",
            lazy: () =>
              import("./pages/Annotations").then((m) => ({ Component: m.Annotations })),
          },
          {
            path: "integrity",
            lazy: () => import("./pages/Integrity").then((m) => ({ Component: m.Integrity })),
          },
          {
            path: "catalog",
            lazy: () => import("./pages/Catalog").then((m) => ({ Component: m.Catalog })),
          },
          {
            path: "catalog/asset",
            lazy: () => import("./pages/CatalogAsset").then((m) => ({ Component: m.CatalogAsset })),
          },
          {
            path: "catalog/lineage",
            lazy: () => import("./pages/CatalogLineage").then((m) => ({ Component: m.CatalogLineage })),
          },
          {
            path: "catalog/quality",
            lazy: () => import("./pages/CatalogQuality").then((m) => ({ Component: m.CatalogQuality })),
          },
          {
            path: "catalog/products",
            lazy: () => import("./pages/CatalogProduct").then((m) => ({ Component: m.CatalogProducts })),
          },
          {
            path: "catalog/product",
            lazy: () => import("./pages/CatalogProduct").then((m) => ({ Component: m.CatalogProduct })),
          },
          {
            path: "catalog/openlineage",
            lazy: () => import("./pages/CatalogOpenLineage").then((m) => ({ Component: m.CatalogOpenLineage })),
          },
          {
            path: "catalog/policies",
            lazy: () => import("./pages/CatalogAccess").then((m) => ({ Component: m.CatalogPolicies })),
          },
          {
            path: "catalog/policy",
            lazy: () => import("./pages/CatalogAccess").then((m) => ({ Component: m.CatalogPolicy })),
          },
          {
            path: "catalog/requests",
            lazy: () => import("./pages/CatalogAccess").then((m) => ({ Component: m.CatalogRequests })),
          },
          {
            path: "catalog/audit",
            lazy: () => import("./pages/CatalogAccess").then((m) => ({ Component: m.CatalogAudit })),
          },
          {
            path: "catalog/health",
            lazy: () => import("./pages/CatalogHealth").then((m) => ({ Component: m.CatalogHealth })),
          },
          {
            path: "catalog/glossary",
            lazy: () => import("./pages/Glossary").then((m) => ({ Component: m.Glossary })),
          },
          {
            path: "catalog/term",
            lazy: () => import("./pages/GlossaryTerm").then((m) => ({ Component: m.GlossaryTerm })),
          },
          {
            path: "transformations",
            lazy: () =>
              import("./pages/Transformations").then((m) => ({ Component: m.Transformations })),
          },
          {
            path: "sparql",
            lazy: () => import("./pages/Sparql").then((m) => ({ Component: m.Sparql })),
          },
          {
            path: "sources",
            lazy: () => import("./pages/Sources").then((m) => ({ Component: m.Sources })),
          },
          {
            path: "review",
            lazy: () => import("./pages/Review").then((m) => ({ Component: m.Review })),
          },
          {
            path: "config",
            lazy: () => import("./pages/Config").then((m) => ({ Component: m.Config })),
          },
          {
            path: "chat",
            lazy: () => import("./pages/Chat").then((m) => ({ Component: m.Chat })),
          },
          {
            path: "commands",
            lazy: () => import("./pages/Commands").then((m) => ({ Component: m.Commands })),
          },
          {
            // RFC 0320 §4.2 (P7.16): Superset framed in the shell, deep links by `?path=`.
            path: "bi",
            lazy: () => import("./pages/Bi").then((m) => ({ Component: m.Bi })),
          },
          {
            // RFC 0198: pages declared by the binary's extensions.
            path: "x/:ext/:page",
            lazy: () =>
              import("./pages/ExtensionPage").then((m) => ({ Component: m.ExtensionPage })),
          },
        ],
      },
    ],
  },
]);

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  </React.StrictMode>,
);
