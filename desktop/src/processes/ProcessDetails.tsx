import { type ReactNode, useEffect, useRef } from "react";

import { Fact, Facts, FilePath, Section, Title } from "../components/Details";
import { ProgramIcon } from "../components/ProgramIcon";
import { Menu } from "../components/Menu";
import type { ImagePath } from "../ipc/bindings/ImagePath";
import type { ProcessInfo } from "../ipc/bindings/ProcessInfo";
import { processMenu } from "../menus/processMenu";
import { openProcess, type ProcessSection, useNavigation } from "../stores/navigation";
import { childrenOf, keyId } from "../stores/processes";
import { formatBytes, formatCount, formatTimestamp } from "../utils/format";
import { ancestry } from "./arrange";
import { Connections } from "./Connections";
import { LiveDetails } from "./LiveDetails";

interface ProcessDetailsProps {
  process: ProcessInfo;
  processes: ProcessInfo[];
  /** Controls beside the name. */
  actions?: ReactNode;
}

/** Everything known about one process, for its own tab and beside the process list. */
export function ProcessDetails({ process, processes, actions }: ProcessDetailsProps) {
  const children = childrenOf(process, processes);
  const { ancestors, endedPid } = ancestry(process, processes);
  return (
    <>
      <div className="flex items-start justify-between gap-3">
        <Menu entries={() => processMenu(process)}>
          <div className="flex min-w-0 items-start gap-3 wrap-anywhere">
            <ProgramIcon path={process.path} size={32} />
            <Title detail={`Process ${process.key.pid}`}>{process.name}</Title>
          </div>
        </Menu>
        {actions}
      </div>
      <Facts>
        <Fact name="Path">
          <Path path={process.path} />
        </Fact>
        <Fact name="Started">
          {process.created_at === null ? (
            "Not reported by Windows"
          ) : (
            <span className="data">{formatTimestamp(process.created_at)}</span>
          )}
        </Fact>
        <Fact name="Memory">{formatBytes(process.memory_bytes)}</Fact>
        <Fact name="CPU">
          {process.cpu_percent === null ? "Not measured yet" : `${process.cpu_percent.toFixed(1)}%`}
        </Fact>
        <Fact name="Threads">{formatCount(process.threads)}</Fact>
        <Fact name="Session">{process.session_id}</Fact>
        <LiveDetails processKey={process.key} />
      </Facts>

      <Section title="Started by">
        {endedPid !== undefined && (
          <p className="py-0.5 text-secondary">Process {endedPid}, no longer running</p>
        )}
        {ancestors.map((ancestor, depth) => (
          <ProcessLink key={keyId(ancestor.key)} process={ancestor} depth={depth} />
        ))}
        {ancestors.length === 0 && endedPid === undefined && (
          <p className="text-secondary">The system</p>
        )}
      </Section>

      {children.length > 0 && (
        <Target section="children">
          <Section title={children.length === 1 ? "1 child" : `${children.length} children`}>
            {children.map((child) => (
              <ProcessLink key={keyId(child.key)} process={child} depth={0} />
            ))}
          </Section>
        </Target>
      )}

      <Target section="connections">
        <Section title="Network connections">
          <Connections key={keyId(process.key)} pid={process.key.pid} />
        </Section>
      </Target>
    </>
  );
}

/** Scrolls to its content when a menu asked for this part of the page. */
function Target({ section, children }: { section: ProcessSection; children: ReactNode }) {
  const wanted = useNavigation((state) => state.processSection === section);
  const element = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!wanted) return;
    element.current?.scrollIntoView({ block: "start" });
    useNavigation.setState({ processSection: undefined });
  }, [wanted]);
  return <div ref={element}>{children}</div>;
}

export function ProcessLink({ process, depth }: { process: ProcessInfo; depth: number }) {
  return (
    <Menu entries={() => processMenu(process)}>
      <button
        type="button"
        className="flex w-full items-center gap-2 rounded-[3px] py-0.5 text-left hover:bg-hover"
        style={{ paddingLeft: depth * 16 }}
        onClick={() => openProcess(process)}
      >
        <ProgramIcon path={process.path} />
        <span className="truncate">{process.name}</span>{" "}
        <span className="data text-secondary">{process.key.pid}</span>
      </button>
    </Menu>
  );
}

function Path({ path }: { path: ImagePath }) {
  switch (path.state) {
    case "known":
      return <FilePath>{path.path}</FilePath>;
    case "none":
      return "No executable file";
    case "access_denied":
      return <span className="text-medium">Access denied</span>;
    case "unknown":
      return <span className="text-medium">Could not read: {path.reason}</span>;
  }
}
