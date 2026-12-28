import { Copy, ExternalLink, Search, Zap } from "lucide-react";

import type { MenuEntry } from "../components/Menu";
import type { EntityRef } from "../ipc/bindings/EntityRef";
import { useEditors } from "../stores/editors";
import { openEvents, openFile } from "../stores/navigation";
import { copy } from "./copy";

/** Opens the page of an entity, or its events when it has none. */
export function openEntity(entity: EntityRef) {
  const { open } = useEditors.getState();
  switch (entity.kind) {
    case "process": {
      const [pid = "", created = null] = entity.id.split(":");
      const key = { pid: Number(pid), created_filetime: created };
      return open({ type: "process", key, name: entity.label });
    }
    case "file":
      return openFile(entity.label);
    case "event":
      return open({ type: "event", id: Number(entity.id) });
    case "alert":
      return open({ type: "alert", id: Number(entity.id), name: entity.label });
    default:
      return openEvents(entity);
  }
}

export function entityMenu(entity: EntityRef): MenuEntry[] {
  const entries: MenuEntry[] = [
    { label: "Open", icon: ExternalLink, run: () => openEntity(entity) },
  ];
  if (entity.kind !== "event" && entity.kind !== "alert") {
    entries.push({ label: "View related events", icon: Zap, run: () => openEvents(entity) });
  }
  if (entity.kind === "address") {
    entries.push({
      label: "Look for open connections",
      icon: Search,
      run: () => useEditors.getState().open({ type: "network" }),
    });
  }
  entries.push("separator", {
    label: "Copy name",
    icon: Copy,
    run: () => copy(entity.label, "name"),
  });
  return entries;
}
