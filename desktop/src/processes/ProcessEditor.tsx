import { Page } from "../components/Details";
import type { ProcessKey } from "../ipc/bindings/ProcessKey";
import { keyId, sameProcess, useProcesses } from "../stores/processes";
import { EndedProcess } from "./EndedProcess";
import { ProcessDetails } from "./ProcessDetails";

interface ProcessEditorProps {
  processKey: ProcessKey;
  name: string;
}

/** One process in its own tab, to keep it open or compare it with another. */
export default function ProcessEditor({ processKey, name }: ProcessEditorProps) {
  const { data: processes, error } = useProcesses();
  if (!processes) return error ? <p className="p-7 text-critical">{error.message}</p> : null;
  const process = processes.find((candidate) => sameProcess(candidate.key, processKey));
  return (
    <Page id={keyId(processKey)}>
      {process ? (
        <ProcessDetails process={process} processes={processes} />
      ) : (
        <EndedProcess processKey={processKey} name={name} />
      )}
    </Page>
  );
}
