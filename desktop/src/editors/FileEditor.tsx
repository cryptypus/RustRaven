import { useEffect, useState } from "react";

import { Fact, Facts, Page, Section, Title } from "../components/Details";
import { Menu } from "../components/Menu";
import type { FileProperties } from "../ipc/bindings/FileProperties";
import { request, toBackendError } from "../ipc/client";
import { fileMenu, fileName, revealFile } from "../menus/fileMenu";
import { ProcessLink } from "../processes/ProcessDetails";
import { keyId, useProcesses } from "../stores/processes";
import { formatBytes, formatTimestamp } from "../utils/format";
import { FileAnalysisSection } from "./FileAnalysisSection";

/** Read-only details of one file. */
export default function FileEditor({ path }: { path: string }) {
  const [properties, setProperties] = useState<FileProperties>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    let current = true;
    request("file.properties", { path }).then(
      (next) => current && setProperties(next),
      (cause: unknown) => current && setError(toBackendError(cause).message),
    );
    return () => {
      current = false;
    };
  }, [path]);

  return (
    <Page id={`file:${path}`}>
      <Menu entries={() => fileMenu(path, { folder: properties?.folder ?? false, open: true })}>
        <div className="wrap-anywhere">
          <Title detail={<span className="data">{path}</span>}>{fileName(path)}</Title>
        </div>
      </Menu>
      {error && <p className="text-critical select-text">{error}</p>}
      {properties && <Properties properties={properties} />}
    </Page>
  );
}

function Properties({ properties }: { properties: FileProperties }) {
  const { executable, version, created_at, modified_at } = properties;
  return (
    <>
      <Facts>
        <Fact name="Type">{typeOf(properties)}</Fact>
        {!properties.folder && <Fact name="Size">{formatBytes(properties.size_bytes)}</Fact>}
        {created_at !== null && (
          <Fact name="Created">
            <span className="data">{formatTimestamp(created_at)}</span>
          </Fact>
        )}
        {modified_at !== null && (
          <Fact name="Modified">
            <span className="data">{formatTimestamp(modified_at)}</span>
          </Fact>
        )}
        {properties.read_only && <Fact name="Attributes">Read-only</Fact>}
      </Facts>

      {executable && (
        <Section title="Program">
          <Facts>
            <Fact name="Architecture">{executable.architecture}</Fact>
            {executable.subsystem && <Fact name="Kind">{executable.subsystem}</Fact>}
            <Fact name="Sections">{executable.sections}</Fact>
          </Facts>
        </Section>
      )}

      {executable && (
        <Section title="According to its publisher">
          {version ? (
            <Facts>
              {version.description && <Fact name="Description">{version.description}</Fact>}
              {version.company && <Fact name="Company">{version.company}</Fact>}
              {version.product && <Fact name="Product">{version.product}</Fact>}
              {version.file_version && <Fact name="Version">{version.file_version}</Fact>}
              {version.original_name && <Fact name="Original name">{version.original_name}</Fact>}
            </Facts>
          ) : (
            <p className="text-secondary">The file contains no version information</p>
          )}
        </Section>
      )}

      {!properties.folder && <FileAnalysisSection path={properties.path} />}
      {executable && <RunningFrom path={properties.path} />}
      <button type="button" className="button" onClick={() => revealFile(properties.path)}>
        Open file location
      </button>
    </>
  );
}

function typeOf({ folder, executable, name }: FileProperties): string {
  if (folder) return "Folder";
  if (executable) return executable.library ? "Windows library" : "Windows program";
  const extension = /\.([^.]+)$/.exec(name)?.[1];
  return extension ? `${extension.toUpperCase()} file` : "File";
}

function RunningFrom({ path }: { path: string }) {
  const { data: processes } = useProcesses();
  const running = (processes ?? []).filter(
    (process) =>
      process.path.state === "known" && process.path.path.toLowerCase() === path.toLowerCase(),
  );
  if (running.length === 0) return null;
  return (
    <Section title="Running now">
      {running.map((process) => (
        <ProcessLink key={keyId(process.key)} process={process} depth={0} />
      ))}
    </Section>
  );
}
