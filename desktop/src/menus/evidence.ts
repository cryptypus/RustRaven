import { FolderPlus } from "lucide-react";

import type { MenuEntry } from "../components/Menu";
import type { EvidenceSource } from "../ipc/bindings/EvidenceSource";
import { request } from "../ipc/client";
import { refreshInvestigations, useInvestigations } from "../stores/investigations";
import { openInvestigation } from "../stores/navigation";
import { confirmDone, run } from "../stores/notifications";
import { useOverlay } from "../stores/overlay";

async function add(investigation: number, name: string, source: EvidenceSource) {
  await request("evidence.add", { investigation, source });
  await refreshInvestigations();
  confirmDone(`Added to ${name}`);
}

/** Asks which investigation, and offers a new one. */
export function addToInvestigation(source: EvidenceSource, suggestedName = "") {
  const open = useInvestigations.getState().items.filter(({ status }) => status === "open");
  useOverlay.getState().show({
    kind: "pick",
    placeholder: "Add to investigation",
    items: [
      ...open.map(({ id, name }) => ({ label: name, run: () => run(() => add(id, name, source)) })),
      { label: "New investigation…", run: () => createInvestigation(suggestedName, source) },
    ],
  });
}

export function createInvestigation(suggestedName = "", source?: EvidenceSource) {
  useOverlay.getState().show({
    kind: "prompt",
    title: "New investigation",
    value: suggestedName,
    action: "Create",
    submit: async (name) => {
      const { id } = await request("investigation.create", { name, description: "" });
      if (source) await request("evidence.add", { investigation: id, source });
      await refreshInvestigations();
      openInvestigation(id, name.trim());
    },
  });
}

export function evidenceEntry(source: EvidenceSource, suggestedName?: string): MenuEntry {
  return {
    label: "Add to investigation",
    icon: FolderPlus,
    run: () => addToInvestigation(source, suggestedName),
  };
}
