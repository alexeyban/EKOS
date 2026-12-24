import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Outlet, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import * as client from "../api/client";
import type { Me } from "../WorkspaceShell";
import { CatalogAudit, CatalogPolicies, CatalogPolicy, CatalogRequests } from "./CatalogAccess";
import {
  type PolicyPage,
  type RequestRow,
  auditHref,
  granteeWords,
  maskLines,
  policyHref,
  statusChip,
} from "./access-shared";

const ID = "0d3c2f8e-1b7a-5c4d-9e6f-a1b2c3d4e5f6";

function mount(path: string, me: Me) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={[path]}>
        <Routes>
          <Route path="/w/:id" element={<Outlet context={me} />}>
            <Route path="catalog/policies" element={<CatalogPolicies />} />
            <Route path="catalog/policy" element={<CatalogPolicy />} />
            <Route path="catalog/requests" element={<CatalogRequests />} />
            <Route path="catalog/audit" element={<CatalogAudit />} />
          </Route>
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

const READER: Me = { mode: "oidc", email: "r@x.org", role: "read" };
const OWNER: Me = { mode: "oidc", email: "ann", role: "write", canOperate: true, canReview: true };

const page = (over: Partial<PolicyPage> = {}): PolicyPage => ({
  policy: {
    name: "analysts-read-customers",
    on: { kind: "asset", name: "script/postgres/customer" },
    grant: ["read"],
    to: { kind: "group", name: "analysts" },
    row_filter: "c_customer_sk > 0",
    mask: { email: "hash" },
    min_group_size: 10,
    expires: "2099-06-30",
    author: "ann",
  },
  status: "draft",
  owners: ["ann"],
  not_approver: ["ann"],
  problems: [],
  digest: "d",
  history: [],
  events: [{ at: "2026-12-23T09:00:00Z", by: "ann", subject: "policy analysts-read-customers", what: "written" }],
  enforced_by: ["sql-endpoint", "superset"],
  note: "",
  ...over,
});

const request = (over: Partial<RequestRow> = {}): RequestRow => ({
  id: ID,
  requester: "sam",
  on: "asset:script/postgres/customer",
  purpose: "churn study",
  days: 14,
  raised_at: "2026-12-23T09:00:00Z",
  state: "requested",
  policy: null,
  expires: null,
  decided_by: null,
  reason: null,
  deciders: ["ann"],
  ...over,
});

afterEach(() => vi.restoreAllMocks());

describe("access helpers", () => {
  it("links policies and the audit through the query string", () => {
    expect(policyHref("w", "a-b")).toBe("/w/w/catalog/policy?name=a-b");
    expect(auditHref("w")).toBe("/w/w/catalog/audit");
    expect(auditHref("w", "policy a")).toBe("/w/w/catalog/audit?subject=policy+a");
    expect(statusChip("approved")).toBe("chip ok");
    expect(statusChip("withdrawn")).toBe("chip bad");
    expect(granteeWords({ kind: "group", name: "analysts" })).toBe("group analysts");
    expect(maskLines("email=hash\n\n phone=partial, c=none")).toEqual(["email=hash", "phone=partial", "c=none"]);
  });
});

describe("policies", () => {
  it("says where policies are enforced and offers no form to a reader", async () => {
    vi.spyOn(client, "api").mockResolvedValue({ total: 0, policies: [] });
    mount("/w/w/catalog/policies", READER);
    expect(await screen.findByText("No policy yet")).toBeTruthy();
    expect(screen.getByRole("note").textContent).toMatch(/Enforced where compiled/);
    expect(screen.queryByRole("button", { name: "Write the draft" })).toBeNull();
  });

  it("names who may not approve, and sends an approval and a withdrawal with its reason", async () => {
    vi.spyOn(client, "api").mockResolvedValue(page());
    const post = vi.spyOn(client, "apiPost").mockResolvedValue({ by: "lee" });
    mount("/w/w/catalog/policy?name=analysts-read-customers", OWNER);
    expect(await screen.findByText(/not ann, who wrote it since the last approval/)).toBeTruthy();
    expect(screen.getByText("email: hash")).toBeTruthy();
    const withdraw = screen.getByRole("button", { name: "Withdraw" }) as HTMLButtonElement;
    expect(withdraw.disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Approve as it is now" }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith("/workspaces/w/catalog/policy/approve", {
        name: "analysts-read-customers",
        reason: null,
        reviewer: null,
      }),
    );
    fireEvent.change(screen.getByLabelText("reason to withdraw"), { target: { value: "replaced" } });
    fireEvent.click(withdraw);
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith("/workspaces/w/catalog/policy/withdraw", {
        name: "analysts-read-customers",
        reason: "replaced",
        reviewer: null,
      }),
    );
  });

  it("keeps approval shut while the policy has a problem, and an edit sends only what changed", async () => {
    vi.spyOn(client, "api").mockResolvedValue(page({ problems: ["no asset:script/postgres/customer in the catalog"] }));
    const post = vi.spyOn(client, "apiPost").mockResolvedValue({ by: "ann", message: "" });
    mount("/w/w/catalog/policy?name=analysts-read-customers", OWNER);
    expect(((await screen.findByRole("button", { name: "Approve as it is now" })) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(screen.getByLabelText("minimum group size for aggregates"), { target: { value: "20" } });
    fireEvent.click(screen.getByRole("button", { name: "Save a new version" }));
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith("/workspaces/w/catalog/policy", {
        name: "analysts-read-customers",
        on: null,
        to: null,
        row_filter: null,
        masks: [],
        min_group_size: 20,
        expires: null,
        reviewer: null,
      }),
    );
  });
});

describe("requests and audit", () => {
  it("lets the owner refuse only with a reason and shows a decided request's grant", async () => {
    vi.spyOn(client, "api").mockResolvedValue({
      total: 2,
      requests: [
        request(),
        request({ id: "11111111-1b7a-5c4d-9e6f-a1b2c3d4e5f6", state: "approved", decided_by: "ann", policy: "request-11111111", expires: "2027-01-06" }),
      ],
    });
    const post = vi.spyOn(client, "apiPost").mockResolvedValue({ by: "ann" });
    mount("/w/w/catalog/requests", OWNER);
    expect(await screen.findByRole("link", { name: "request-11111111" })).toBeTruthy();
    const refuse = screen.getByRole("button", { name: "Refuse" }) as HTMLButtonElement;
    expect(refuse.disabled).toBe(true);
    fireEvent.change(screen.getByLabelText(`reason to refuse ${ID}`), { target: { value: "no purpose" } });
    fireEvent.click(refuse);
    await waitFor(() =>
      expect(post).toHaveBeenCalledWith("/workspaces/w/catalog/request/refuse", {
        id: ID,
        reason: "no purpose",
        reviewer: null,
      }),
    );
    expect(screen.getAllByRole("button", { name: /Approve for/ })).toHaveLength(1);
  });

  it("lists the trail and says what is not recorded yet", async () => {
    vi.spyOn(client, "api").mockResolvedValue({
      total: 1,
      events: [{ at: "2026-12-23T10:00:00Z", by: "lee", subject: "policy p", what: "approved" }],
      not_yet: ["access decisions at the SQL endpoint"],
    });
    mount("/w/w/catalog/audit?subject=policy%20p", READER);
    expect(await screen.findByText("lee")).toBeTruthy();
    expect(screen.getByText(/Not recorded yet: access decisions/)).toBeTruthy();
  });
});
