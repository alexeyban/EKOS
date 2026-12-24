// RFC 0320 §4.2 (P7.16): only a path under /bi/ is framed, and an extension's link stays in the workspace.
import { describe, expect, it } from "vitest";
import { BI_HOME, biPath, dashboardPath } from "./Bi";
import { workspaceHref } from "./extension-view";

describe("the BI frame", () => {
  it("frames a path under /bi/ and nothing else", () => {
    expect(biPath("/bi/superset/dashboard/2/")).toBe("/bi/superset/dashboard/2/");
    for (const bad of [null, "", "https://evil.example/", "//evil.example/x", "/bi/../api/v1", "/api/v1/me", "/bi/a b", "/bi//x"]) {
      expect(biPath(bad)).toBe(BI_HOME);
    }
    expect(dashboardPath(2)).toBe("/bi/superset/dashboard/2/");
    expect(dashboardPath(2, true)).toBe("/bi/superset/dashboard/2/?standalone=1");
  });

  it("keeps an extension's link inside the workspace", () => {
    expect(workspaceHref("doli", "/bi?path=/bi/superset/dashboard/2/")).toBe("/w/doli/bi?path=/bi/superset/dashboard/2/");
    for (const bad of ["https://evil.example", "//evil.example", "javascript:alert(1)", "bi", "/a b", 7, null]) {
      expect(workspaceHref("doli", bad)).toBeNull();
    }
  });
});
