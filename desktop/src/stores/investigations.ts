import { create } from "zustand";

import type { InvestigationSummary } from "../ipc/bindings/InvestigationSummary";
import { request } from "../ipc/client";

export const useInvestigations = create<{ items: InvestigationSummary[]; revision: number }>()(
  () => ({ items: [], revision: 0 }),
);

/** Reads the list again. `revision` tells open pages to read theirs as well. */
export async function refreshInvestigations() {
  const items = await request("investigation.list");
  useInvestigations.setState(({ revision }) => ({ items, revision: revision + 1 }));
}
