import { useState } from "react";

import type { IntegrityReport } from "../ipc/bindings/IntegrityReport";
import { request, toBackendError } from "../ipc/client";

type State =
  | { step: "idle" }
  | { step: "running" }
  | { step: "done"; report: IntegrityReport }
  | { step: "failed"; message: string };

export function IntegrityCheck() {
  const [state, setState] = useState<State>({ step: "idle" });

  const run = async () => {
    setState({ step: "running" });
    try {
      setState({ step: "done", report: await request("database.check") });
    } catch (error) {
      setState({ step: "failed", message: toBackendError(error).message });
    }
  };

  return (
    <div className="flex flex-wrap items-center gap-3">
      <button
        type="button"
        className="button"
        disabled={state.step === "running"}
        onClick={() => void run()}
      >
        Check database
      </button>
      <output>
        <Outcome state={state} />
      </output>
    </div>
  );
}

function Outcome({ state }: { state: State }) {
  switch (state.step) {
    case "idle":
      return null;
    case "running":
      return "Checking every page…";
    case "failed":
      return <span className="text-critical">{state.message}</span>;
    case "done":
      return state.report.problems.length === 0 ? (
        `No damage found (${state.report.duration_ms} ms)`
      ) : (
        <span className="text-critical">{state.report.problems.join("; ")}</span>
      );
  }
}
