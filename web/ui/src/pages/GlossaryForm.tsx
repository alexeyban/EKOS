// RFC 0316 §2 (console P6.12) — writing a draft term, or a new version of one, through `ekos govern term add`.
// What is typed is sent as is; the CLI checks the domain exists and every link names an asset. An edit of an
// approved term leaves it `changed` until its owner approves it again.

import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { apiPost } from "../api/client";
import { ErrorNote } from "../ui";
import type { Me } from "../WorkspaceShell";
import { ReviewerField } from "./decide-kit";
import { type Domain, splitList } from "./glossary-shared";
import { loadReviewer, saveReviewer } from "./semantics-shared";

export interface TermDraft {
  domain: string;
  name: string;
  definition: string;
  synonyms: string;
  owner: string;
  links: string;
  from_concept?: string | null;
}

/** Blank, or what it already was. */
function unchanged(now: string, before: string): boolean {
  return now.trim() === "" || now.trim() === before.trim();
}

export function TermForm({
  workspace,
  me,
  domains,
  initial,
  editing,
  onDone,
}: {
  workspace: string;
  me: Me;
  domains: Domain[];
  initial: TermDraft;
  /** An existing term: its domain and name are fixed, and only what is typed changes. */
  editing?: boolean;
  onDone: (key: string) => void;
}) {
  const qc = useQueryClient();
  const [f, setF] = useState(initial);
  const [reviewer, setReviewer] = useState(loadReviewer());
  const set = (k: keyof TermDraft, v: string) => setF((x) => ({ ...x, [k]: v }));
  const key = `${f.domain.trim()}/${f.name.trim()}`;
  const save = useMutation({
    mutationFn: () =>
      apiPost<{ by: string; message: string }>(`/workspaces/${workspace}/glossary/term`, {
        key,
        // Only what was changed: an unchanged value would write a version that changes nothing.
        definition: unchanged(f.definition, initial.definition) ? null : f.definition,
        synonyms: splitList(f.synonyms),
        owner: unchanged(f.owner, initial.owner) ? null : f.owner.trim(),
        links: splitList(f.links),
        from_concept: f.from_concept ?? null,
        reviewer: me.mode !== "oidc" ? reviewer : null,
      }),
    onSuccess: () => {
      if (me.mode !== "oidc") saveReviewer(reviewer);
      void qc.invalidateQueries({ queryKey: ["glossary"] });
      void qc.invalidateQueries({ queryKey: ["glossary-term"] });
      void qc.invalidateQueries({ queryKey: ["catalog-home"] });
      onDone(key);
    },
  });
  const needsName = me.mode !== "oidc" && !reviewer.trim();
  const incomplete = f.domain.trim() === "" || f.name.trim() === "";
  const submit = (e: FormEvent) => {
    e.preventDefault();
    save.mutate();
  };

  return (
    <form className="gl-form" aria-label={editing ? "edit term" : "new term"} onSubmit={submit}>
      {!editing && (
        <>
          <label className="dk-field">
            <span>Domain</span>
            <select aria-label="domain" value={f.domain} onChange={(e) => set("domain", e.target.value)}>
              <option value="">choose a domain</option>
              {domains.map((d) => (
                <option key={d.name} value={d.name}>
                  {d.name}
                </option>
              ))}
            </select>
          </label>
          <label className="dk-field">
            <span>Name</span>
            <input aria-label="name" value={f.name} onChange={(e) => set("name", e.target.value)} />
          </label>
        </>
      )}
      <label className="dk-field">
        <span>Definition</span>
        <textarea
          aria-label="definition"
          rows={3}
          value={f.definition}
          onChange={(e) => set("definition", e.target.value)}
        />
      </label>
      <label className="dk-field">
        <span>Synonyms to add (comma or one per line)</span>
        <input aria-label="synonyms" value={f.synonyms} onChange={(e) => set("synonyms", e.target.value)} />
      </label>
      <label className="dk-field">
        <span>Owner (the person who approves it)</span>
        <input aria-label="owner" value={f.owner} onChange={(e) => set("owner", e.target.value)} />
      </label>
      <label className="dk-field">
        <span>Assets to link: qualified names (comma or one per line)</span>
        <textarea aria-label="links" rows={2} value={f.links} onChange={(e) => set("links", e.target.value)} />
      </label>
      {me.mode !== "oidc" && <ReviewerField who="Your name" ariaLabel="your name" value={reviewer} onChange={setReviewer} />}
      <div className="dk-actions">
        <button type="submit" disabled={save.isPending || needsName || incomplete}>
          {editing ? "Save a new version" : "Add the draft"}
        </button>
      </div>
      {editing && (
        <p className="muted">
          Saving writes a new version. If the term was approved, the approval stops holding until its owner approves
          it again.
        </p>
      )}
      {save.isError && <ErrorNote error={save.error} />}
    </form>
  );
}
