import { useState } from "react";

import { Fact, Facts, Section } from "../components/Details";
import { Severity } from "../components/Severity";
import type { ExecutableAnalysis } from "../ipc/bindings/ExecutableAnalysis";
import type { FileAnalysis } from "../ipc/bindings/FileAnalysis";
import type { Signature } from "../ipc/bindings/Signature";
import { request, toBackendError } from "../ipc/client";
import { copy } from "../menus/copy";
import { formatBytes } from "../utils/format";

function signatureText(signature: Signature): string {
  switch (signature.state) {
    case "valid":
      return `Valid, by ${signature.signer}`;
    case "unsigned":
      return "Not signed";
    case "invalid":
      return `Not valid: ${signature.reason}`;
    case "unknown":
      return `Could not check: ${signature.reason}`;
  }
}

/** Reads the whole file, so it only runs when asked for. */
export function FileAnalysisSection({ path }: { path: string }) {
  const [analysis, setAnalysis] = useState<FileAnalysis>();
  const [state, setState] = useState<"idle" | "running" | string>("idle");
  const analyze = async () => {
    setState("running");
    try {
      setAnalysis(await request("file.analyze", { path }));
    } catch (error) {
      setState(toBackendError(error).message);
    }
  };
  if (!analysis) {
    return (
      <div>
        <button
          type="button"
          className="button"
          disabled={state === "running"}
          onClick={() => void analyze()}
        >
          {state === "running" ? "Reading the file…" : "Analyze"}
        </button>
        {state !== "idle" && state !== "running" && <p className="mt-2 text-critical">{state}</p>}
      </div>
    );
  }
  const { signature, sha256, entropy, executable, findings } = analysis;
  return (
    <>
      <Section title="Analysis">
        <Facts>
          <Fact name="Signature">
            <span className={signature.state === "invalid" ? "text-high" : ""}>
              {signatureText(signature)}
            </span>
          </Fact>
          <Fact name="SHA-256">
            <button
              type="button"
              title="Copy"
              className="data text-left wrap-anywhere hover:text-accent"
              onClick={() => copy(sha256, "SHA-256")}
            >
              {sha256}
            </button>
          </Fact>
          <Fact name="Entropy">{entropy.toFixed(2)} of 8</Fact>
        </Facts>
      </Section>
      <Section title="Noticeable">
        {findings.length === 0 && <p className="text-secondary">Nothing unusual was found</p>}
        {findings.map((finding) => (
          <div key={`${finding.title}:${finding.location}`} className="py-1.5">
            <p>
              <Severity level={finding.severity} /> {finding.title}
            </p>
            <p className="wrap-anywhere">
              {finding.evidence}{" "}
              <span className="text-secondary">
                ({finding.location}, confidence {finding.confidence} of 100)
              </span>
            </p>
            <p className="text-secondary">{finding.reasoning}</p>
          </div>
        ))}
      </Section>
      {executable && <Structure executable={executable} />}
    </>
  );
}

function Structure({ executable }: { executable: ExecutableAnalysis }) {
  const { aslr, dep, cfg, sections, imports, exports, incomplete } = executable;
  const protections = [aslr && "ASLR", dep && "DEP", cfg && "CFG"].filter(Boolean);
  return (
    <>
      <Section title="Sections">
        <table className="w-full text-left">
          <thead className="text-secondary">
            <tr>
              {["Name", "Size", "Rights", "Entropy"].map((title) => (
                <th key={title} className="py-0.5 pr-4 font-normal">
                  {title}
                </th>
              ))}
            </tr>
          </thead>
          <tbody className="data">
            {sections.map((section) => (
              <tr key={`${section.name}:${section.address}`}>
                <td className="py-0.5 pr-4">{section.name}</td>
                <td className="pr-4">{formatBytes(section.size_in_file)}</td>
                <td className="pr-4">
                  {[
                    section.readable && "read",
                    section.writable && "write",
                    section.executable && "run",
                  ]
                    .filter(Boolean)
                    .join(", ")}
                </td>
                <td>{section.entropy?.toFixed(2)}</td>
              </tr>
            ))}
          </tbody>
        </table>
        <p className="mt-1 text-secondary">
          Protections: {protections.join(", ") || "none"}
          {incomplete && ". Parts of the file could not be read"}
        </p>
      </Section>
      <Section title={`Imports from ${imports.length} libraries`}>
        {imports.map((library) => (
          <details key={library.name}>
            <summary>
              {library.name} <span className="text-secondary">{library.functions.length}</span>
            </summary>
            <p className="data pb-1 pl-4 wrap-anywhere text-secondary">
              {library.functions.join(", ")}
            </p>
          </details>
        ))}
      </Section>
      {exports.length > 0 && (
        <Section title={`${exports.length} exports`}>
          <details>
            <summary>Show names</summary>
            <p className="data pl-4 wrap-anywhere text-secondary">{exports.join(", ")}</p>
          </details>
        </Section>
      )}
    </>
  );
}
