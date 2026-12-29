import { ArrowRight, Columns2, ExternalLink, History, Pencil, Plus } from "lucide-react";
import { useEffect } from "react";

import { promptRename, runCommand } from "../commands/commands";
import { VIEW_INFO } from "../components/ActivityBar";
import { EDITOR_ICON, WorkspaceIcon } from "../components/icons";
import type { MenuEntry } from "../components/Menu";
import { Tree, type TreeRow } from "../components/Tree";
import { editorTitle } from "../editors/Editor";
import type { EditorInput } from "../layout/editors";
import type { ViewId } from "../layout/shell";
import { deleteEntries } from "../menus/deleteEntries";
import { createInvestigation } from "../menus/evidence";
import { captures, deleteCaptures, usePacketView } from "../packets/store";
import { useAlerts } from "../stores/alerts";
import { useEditors } from "../stores/editors";
import {
  deleteInvestigations,
  refreshInvestigations,
  useInvestigations,
} from "../stores/investigations";
import { openBeside, openEvents, openInvestigation } from "../stores/navigation";
import { run } from "../stores/notifications";
import { deleteWorkspaces, openWorkspace, useWorkspaces } from "../stores/workspaces";
import { formatBytes, formatTimestamp } from "../utils/format";

const SYSTEM: EditorInput[] = [
  { type: "overview" },
  { type: "usage" },
  { type: "processes" },
  { type: "network" },
  { type: "services" },
];
const MONITORING: EditorInput[] = [
  { type: "events" },
  { type: "alerts" },
  { type: "rules" },
  { type: "packets" },
];
const PLACES = [...SYSTEM, ...MONITORING];

/** The views that list places, investigations or workspaces. */
export type ListView = Exclude<ViewId, "search" | "http">;

export function ExplorerView({ view }: { view: ListView }) {
  const { names, current } = useWorkspaces();
  const open = useEditors((state) => state.open);
  const { data: alerts } = useAlerts();
  const investigations = useInvestigations((state) => state.items);
  useEffect(() => run(refreshInvestigations), []);
  const { data: captured } = captures.use();
  const newAlerts = (alerts ?? []).filter(({ status }) => status === "new").length;
  const placeRow = (input: EditorInput): TreeRow => ({
    id: `place:${input.type}`,
    label: editorTitle(input),
    depth: 0,
    icon: EDITOR_ICON[input.type],
    ...(input.type === "alerts" && newAlerts > 0 ? { detail: String(newAlerts) } : {}),
  });
  const lists: Record<ListView, () => TreeRow[]> = {
    explorer: () => SYSTEM.map(placeRow),
    monitoring: () => [
      ...MONITORING.map(placeRow),
      ...(captured ?? []).map(({ session, started_at, size_bytes }) => ({
        id: `capture:${session}`,
        label: formatTimestamp(started_at).slice(0, 16),
        detail: formatBytes(size_bytes),
        depth: 0,
        icon: History,
      })),
    ],
    investigations: () => [
      ...investigations.map(({ id, name, status }) => ({
        id: `investigation:${id}`,
        label: name,
        depth: 0,
        icon: EDITOR_ICON.investigation,
        ...(status === "closed" ? { detail: "closed" } : {}),
      })),
      { id: "new-investigation", label: "New investigation", depth: 0, icon: Plus },
    ],
    workspaces: () => [
      ...names.map((name) => ({
        id: `workspace:${name}`,
        label: name,
        depth: 0,
        icon: WorkspaceIcon,
        current: name === current,
      })),
      { id: "new-workspace", label: "New workspace", depth: 0, icon: Plus },
    ],
  };
  const rows = lists[view]();

  const place = (row: TreeRow) => PLACES.find(({ type }) => row.id === `place:${type}`);
  const investigation = (row: TreeRow) =>
    investigations.find(({ id }) => row.id === `investigation:${id}`);

  const capture = (row: TreeRow) =>
    captured?.find(({ session }) => row.id === `capture:${session}`);

  const onOpen = (row: TreeRow) => {
    const input = place(row);
    const found = investigation(row);
    const saved = capture(row);
    if (saved) {
      usePacketView.setState({ session: saved.session, selected: undefined });
      open({ type: "packets" });
      return;
    }
    // The page itself shows the running or latest capture.
    if (input?.type === "packets") usePacketView.setState({ session: undefined });
    if (input?.type === "events") openEvents();
    else if (input) open(input);
    else if (found) openInvestigation(found.id, found.name);
    else if (row.id === "new-investigation") createInvestigation();
    else if (row.id === "new-workspace") runCommand("workspace.new");
    else if (row.label !== current) run(() => openWorkspace(row.label));
  };

  const isSaved = (row: TreeRow) =>
    !row.id.startsWith("new-") && place(row) === undefined && view !== "explorer";
  const remove = (chosen: TreeRow[]) => {
    const has = (id: string) => chosen.some((row) => row.id === id);
    if (view === "monitoring") {
      deleteCaptures((captured ?? []).filter(({ session }) => has(`capture:${session}`)));
    } else if (view === "investigations") {
      deleteInvestigations(investigations.filter(({ id }) => has(`investigation:${id}`)));
    } else deleteWorkspaces(names.filter((name) => has(`workspace:${name}`)));
  };

  const menu = (row: TreeRow, all: TreeRow[]): MenuEntry[] => {
    const deleting = deleteEntries(all, rows.filter(isSaved), remove);
    if (all.length > 1) return deleting;
    if (capture(row)) {
      return [
        { label: "Open", icon: ExternalLink, run: () => onOpen(row) },
        "separator",
        ...deleting,
      ];
    }
    const input = place(row);
    if (input) {
      return [
        { label: "Open", icon: ExternalLink, run: () => onOpen(row) },
        { label: "Open to the side", icon: Columns2, run: () => openBeside(input) },
      ];
    }
    const found = investigation(row);
    if (found) {
      const { id, name } = found;
      return [
        { label: "Open", icon: ExternalLink, run: () => onOpen(row) },
        {
          label: "Open to the side",
          icon: Columns2,
          run: () => openBeside({ type: "investigation", id, name }),
        },
        "separator",
        ...deleting,
      ];
    }
    if (row.id.startsWith("new-")) return [];
    const entries: MenuEntry[] = [];
    if (row.label !== current) {
      entries.push({ label: "Switch to this", icon: ArrowRight, run: () => onOpen(row) });
    }
    entries.push({ label: "Rename", icon: Pencil, run: () => promptRename(row.label) });
    if (names.length > 1) entries.push("separator", ...deleting);
    return entries;
  };

  return (
    <Tree
      label={VIEW_INFO[view].title}
      rows={rows}
      onOpen={onOpen}
      onToggle={() => undefined}
      menu={menu}
      selectable={isSaved}
      onDelete={remove}
    />
  );
}
