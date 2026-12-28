import { ExternalLink, Pencil, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";

import { Page, Section, Title } from "../components/Details";
import { Graph } from "../components/Graph";
import { Menu, type MenuEntry } from "../components/Menu";
import type { Alert } from "../ipc/bindings/Alert";
import type { Evidence } from "../ipc/bindings/Evidence";
import type { InvestigationDetail } from "../ipc/bindings/InvestigationDetail";
import type { Note } from "../ipc/bindings/Note";
import type { ProcessRecord } from "../ipc/bindings/ProcessRecord";
import type { StoredEvent } from "../ipc/bindings/StoredEvent";
import { request } from "../ipc/client";
import { revealFile } from "../menus/fileMenu";
import { useEditors } from "../stores/editors";
import { refreshInvestigations, useInvestigations } from "../stores/investigations";
import { openFile } from "../stores/navigation";
import { confirmDone, notify, run } from "../stores/notifications";
import { useOverlay } from "../stores/overlay";
import { chooseFolder } from "../utils/choosePath";
import { formatTimestamp } from "../utils/format";
import { useRequest } from "../utils/useRequest";

const change = (action: () => Promise<unknown>) =>
  run(async () => {
    await action();
    await refreshInvestigations();
  });

export default function InvestigationEditor({ id }: { id: number }) {
  const load = useCallback(() => request("investigation.get", { id }), [id]);
  const { data, error, reload } = useRequest(load);
  useEffect(
    () =>
      useInvestigations.subscribe((state, previous) => {
        if (state.revision !== previous.revision) reload();
      }),
    [reload],
  );
  if (error) return <p className="p-7 text-critical">{error}</p>;
  return data ? <Content detail={data} /> : null;
}

function Content({ detail: { investigation, graph } }: { detail: InvestigationDetail }) {
  const { summary, evidence, notes, exports } = investigation;
  const { id, name, description, status } = summary;
  const show = useOverlay((state) => state.show);

  const update = (next: Partial<typeof summary>) =>
    request("investigation.update", { id, name, description, status, ...next });
  const rename = () =>
    show({
      kind: "prompt",
      title: "Rename investigation",
      value: name,
      action: "Rename",
      submit: async (text) => {
        await update({ name: text });
        await refreshInvestigations();
      },
    });
  const remove = () =>
    show({
      kind: "confirm",
      title: `Delete “${name}”?`,
      message: "Its evidence and notes are deleted as well. Exported reports are not.",
      action: "Delete",
      confirm: async () => {
        await request("investigation.delete", { id });
        await refreshInvestigations();
        useEditors.getState().close({ type: "investigation", id, name });
      },
    });
  const exportReport = () =>
    run(async () => {
      const folder = await chooseFolder("Export the report to");
      if (!folder) return;
      const result = await request("investigation.export", { id, folder });
      await refreshInvestigations();
      confirmDone(`Report written, ${result.files} files`);
    });

  return (
    <Page id={`investigation:${id}`}>
      <Title
        detail={`Started ${formatTimestamp(summary.created_at)}${status === "closed" ? ", closed" : ""}`}
      >
        {name}
      </Title>
      <div className="flex flex-wrap gap-2">
        <button type="button" className="button" onClick={exportReport}>
          Export report
        </button>
        <button type="button" className="button" onClick={rename}>
          Rename
        </button>
        <button
          type="button"
          className="button"
          onClick={() => change(() => update({ status: status === "open" ? "closed" : "open" }))}
        >
          {status === "open" ? "Close" : "Reopen"}
        </button>
        <button type="button" className="button" onClick={remove}>
          Delete
        </button>
      </div>
      <Section title="Timeline">
        {evidence.length === 0 && (
          <p className="text-secondary">
            Nothing added yet. Right-click an event, alert, process, file or connection to add it.
          </p>
        )}
        <ol>
          {evidence.map((item) => (
            <EvidenceRow key={item.id} evidence={item} />
          ))}
        </ol>
      </Section>
      <Section title="Relationships">
        <Graph graph={graph} />
      </Section>
      <Section title="Notes">
        <Notes investigation={id} notes={notes} />
      </Section>
      {exports.length > 0 && (
        <Section title="Exported reports">
          {exports.map(({ folder, exported_at }) => (
            <div key={folder} className="flex items-baseline gap-4 py-0.5">
              <span className="data flex-none text-secondary">{formatTimestamp(exported_at)}</span>
              <button
                type="button"
                className="truncate hover:text-accent"
                onClick={() => revealFile(folder)}
              >
                {folder}
              </button>
              <button
                type="button"
                className="ml-auto flex-none text-secondary hover:text-primary"
                onClick={() => verify(folder)}
              >
                Verify
              </button>
            </div>
          ))}
        </Section>
      )}
    </Page>
  );
}

function verify(folder: string) {
  run(async () => {
    const { intact, problems } = await request("export.verify", { folder });
    if (intact) confirmDone("The files are unchanged");
    else notify(`The files are not as exported:\n${problems.join("\n")}`);
  });
}

function openEvidence({ kind, content }: Evidence) {
  const { open } = useEditors.getState();
  switch (kind) {
    case "event":
      return open({ type: "event", id: (content as StoredEvent).id });
    case "alert": {
      const alert = content as Alert;
      return open({ type: "alert", id: alert.id, name: alert.rule_name });
    }
    case "process": {
      const { key, name } = content as ProcessRecord;
      return open({ type: "process", key, name });
    }
    case "file":
      return openFile((content as { path: string }).path);
  }
}

function EvidenceRow({ evidence }: { evidence: Evidence }) {
  const { id, title, source, occurred_at, collected_at, intact, sha256 } = evidence;
  const entries = (): MenuEntry[] => [
    ...(evidence.kind === "connection"
      ? []
      : [{ label: "Open", icon: ExternalLink, run: () => openEvidence(evidence) }]),
    {
      label: "Remove from investigation",
      icon: Trash2,
      run: () => change(() => request("evidence.remove", { id })),
    },
  ];
  return (
    <Menu entries={entries}>
      <li className="rounded-[3px] py-1 hover:bg-hover" title={`SHA-256 ${sha256}`}>
        <button
          type="button"
          className="flex w-full items-baseline gap-4 text-left"
          onClick={() => openEvidence(evidence)}
        >
          <span className="data w-36 flex-none text-secondary">
            {formatTimestamp(occurred_at ?? collected_at)}
          </span>
          <span className="min-w-0">
            <span className="block truncate">{title}</span>
            <span className="block truncate text-secondary">{source}</span>
            {!intact && (
              <span className="block text-critical">
                The stored content was changed after it was collected
              </span>
            )}
          </span>
        </button>
      </li>
    </Menu>
  );
}

function Notes({ investigation, notes }: { investigation: number; notes: Note[] }) {
  const [text, setText] = useState("");
  const [editing, setEditing] = useState<number>();
  const save = () =>
    change(async () => {
      await request("note.save", { investigation, note: editing ?? null, text });
      setText("");
      setEditing(undefined);
    });
  return (
    <div className="space-y-3">
      {notes.map((note) => (
        <div key={note.id} className="group flex items-start gap-3">
          <p className="min-w-0 flex-1 whitespace-pre-wrap wrap-anywhere select-text">
            {note.text}
            <span className="data block text-secondary">{formatTimestamp(note.updated_at)}</span>
          </p>
          <span className="flex opacity-0 group-focus-within:opacity-100 group-hover:opacity-100">
            <button
              type="button"
              aria-label="Edit note"
              className="icon-button"
              onClick={() => {
                setEditing(note.id);
                setText(note.text);
              }}
            >
              <Pencil size={14} />
            </button>
            <button
              type="button"
              aria-label="Delete note"
              className="icon-button"
              onClick={() => change(() => request("note.delete", { id: note.id }))}
            >
              <Trash2 size={14} />
            </button>
          </span>
        </div>
      ))}
      <textarea
        aria-label="Note"
        placeholder="Write a note"
        rows={3}
        className="field h-auto w-full py-1.5"
        value={text}
        onChange={(event) => setText(event.target.value)}
      />
      <button type="button" className="button" disabled={text.trim() === ""} onClick={save}>
        {editing === undefined ? "Add note" : "Save note"}
      </button>
    </div>
  );
}
