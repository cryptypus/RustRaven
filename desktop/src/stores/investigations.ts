import { create } from "zustand";

import type { InvestigationSummary } from "../ipc/bindings/InvestigationSummary";
import { request } from "../ipc/client";
import { confirmDeletion } from "./deletion";
import { useEditors } from "./editors";

export const useInvestigations = create<{ items: InvestigationSummary[]; revision: number }>()(
  () => ({ items: [], revision: 0 }),
);

/** Reads the list again. `revision` tells open pages to read theirs as well. */
export async function refreshInvestigations() {
  const items = await request("investigation.list");
  useInvestigations.setState(({ revision }) => ({ items, revision: revision + 1 }));
}

export function deleteInvestigations(items: InvestigationSummary[]) {
  confirmDeletion({
    items,
    names: ["investigation", "investigations"],
    message: "The evidence and notes in it are deleted as well. Exported reports are not.",
    nameOf: ({ name }) => name,
    remove: async ({ id, name }) => {
      await request("investigation.delete", { id });
      useEditors.getState().close({ type: "investigation", id, name });
    },
    done: refreshInvestigations,
  });
}
