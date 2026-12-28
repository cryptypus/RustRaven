import { ExternalLink, History, Trash2 } from "lucide-react";

import { EDITOR_ICON } from "../components/icons";
import type { MenuEntry } from "../components/Menu";
import { Tree, type TreeRow } from "../components/Tree";
import { deleteSessions, httpSessions, httpStatus, NO_MARKS, useHttp } from "../http/store";
import { useEditors } from "../stores/editors";
import { formatTimestamp } from "../utils/format";

/** The HTTP inspector's pages, and what it recorded before. */
export function HttpView() {
  const open = useEditors((state) => state.open);
  const { data: sessions } = httpSessions.use();
  const running = httpStatus.use().data?.running;
  const rows: TreeRow[] = [
    {
      id: "http",
      label: "Capture",
      depth: 0,
      icon: EDITOR_ICON.http,
      ...(running ? { detail: "on" } : {}),
    },
    { id: "http_rules", label: "Rules", depth: 0, icon: EDITOR_ICON.http_rules },
    ...(sessions ?? []).map(({ id, started_at, exchanges }) => ({
      id: String(id),
      label: formatTimestamp(started_at).slice(0, 16),
      detail: String(exchanges),
      depth: 0,
      icon: History,
    })),
  ];
  const onOpen = ({ id }: TreeRow) => {
    if (id === "http_rules") {
      open({ type: "http_rules" });
      return;
    }
    useHttp.setState({
      session: id === "http" ? undefined : Number(id),
      selected: undefined,
      marked: NO_MARKS,
    });
    open({ type: "http" });
  };
  return (
    <Tree
      label="HTTP inspector"
      rows={rows}
      onOpen={onOpen}
      onToggle={() => undefined}
      menu={(row) => {
        const entries: MenuEntry[] = [
          { label: "Open", icon: ExternalLink, run: () => onOpen(row) },
        ];
        const session = Number(row.id);
        if (Number.isNaN(session)) return entries;
        entries.push("separator", {
          label: "Delete session",
          icon: Trash2,
          run: () => deleteSessions([session]),
        });
        const all = (sessions ?? []).map(({ id }) => id);
        if (all.length > 1) {
          entries.push({
            label: "Delete all past sessions",
            icon: Trash2,
            run: () => deleteSessions(all),
          });
        }
        return entries;
      }}
    />
  );
}
