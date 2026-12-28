import { useEffect, useState } from "react";

import type { ExtensionInfo } from "../ipc/bindings/ExtensionInfo";
import type { IndicatorListInfo } from "../ipc/bindings/IndicatorListInfo";
import { request } from "../ipc/client";
import { confirmDone, run } from "../stores/notifications";
import { useOverlay } from "../stores/overlay";
import { chooseFile, chooseFolder } from "../utils/choosePath";
import { formatCount, formatTimestamp } from "../utils/format";

/** Indicator lists and extensions: what the user adds to RustRaven's own rules. */
export function LibrarySettings() {
  const [lists, setLists] = useState<IndicatorListInfo[]>([]);
  const [extensions, setExtensions] = useState<ExtensionInfo[]>([]);
  useEffect(() => {
    run(async () => {
      setLists(await request("indicator.lists"));
      setExtensions(await request("extension.list"));
    });
  }, []);

  const importList = () =>
    run(async () => {
      const path = await chooseFile("Import a list", "Lists", ["txt", "csv", "json", "stix"]);
      if (!path) return;
      setLists(await request("indicator.import", { path }));
      confirmDone("List imported");
    });
  const download = () =>
    useOverlay.getState().show({
      kind: "prompt",
      title: "Download a list",
      message:
        "RustRaven asks this address for the list once. The server learns your network address, and nothing else is sent.",
      value: "https://",
      action: "Download",
      submit: async (address) =>
        setLists(await request("indicator.download", { address: address.trim() })),
    });
  const install = () =>
    run(async () => {
      const folder = await chooseFolder("Add an extension");
      if (folder) setExtensions(await request("extension.install", { folder }));
    });

  return (
    <>
      <section>
        <h2 className="font-semibold">Indicator lists</h2>
        <p className="mb-2 text-secondary">
          Addresses, domains and SHA-256 hashes. An event that contains one raises an alert.
        </p>
        {lists.map((list) => (
          <div key={list.name} className="flex items-start gap-3 py-1">
            <div className="min-w-0 flex-1">
              <p className="truncate">{list.name}</p>
              <p className="text-secondary">
                {formatCount(list.indicators)} entries, received {formatTimestamp(list.received_at)}
              </p>
              {list.problems.length > 0 && (
                <p className="text-medium" title={list.problems.join("\n")}>
                  Some lines were left out: {list.problems[0]}
                </p>
              )}
            </div>
            {list.address && (
              <button
                type="button"
                className="button"
                onClick={() =>
                  run(async () => {
                    setLists(await request("indicator.download", { address: list.address ?? "" }));
                    confirmDone("List updated");
                  })
                }
              >
                Update
              </button>
            )}
            <button
              type="button"
              className="button"
              onClick={() =>
                run(async () => setLists(await request("indicator.delete", { name: list.name })))
              }
            >
              Remove
            </button>
          </div>
        ))}
        <div className="mt-2 flex gap-2">
          <button type="button" className="button" onClick={importList}>
            Import
          </button>
          <button type="button" className="button" onClick={download}>
            Download
          </button>
        </div>
      </section>
      <section>
        <h2 className="font-semibold">Extensions</h2>
        <p className="mb-2 text-secondary">
          Folders with rules and lists. RustRaven never runs code from an extension.
        </p>
        {extensions.map((extension) => (
          <ExtensionRow key={extension.id} extension={extension} onChange={setExtensions} />
        ))}
        <button type="button" className="button mt-2" onClick={install}>
          Add extension
        </button>
      </section>
    </>
  );
}

interface ExtensionRowProps {
  extension: ExtensionInfo;
  onChange: (extensions: ExtensionInfo[]) => void;
}

function ExtensionRow({ extension, onChange }: ExtensionRowProps) {
  const { id, name, version, author, description, provides, state } = extension;
  const approve = (allow: boolean) =>
    run(async () => onChange(await request("extension.approve", { id, allow })));
  return (
    <div className="flex items-start gap-3 py-1">
      <div className="min-w-0 flex-1">
        <p>
          {name} <span className="text-secondary">{version}</span>
        </p>
        {author && <p className="text-secondary">By {author}</p>}
        {description && <p className="text-secondary">{description}</p>}
        {provides.length > 0 && <p>Adds {provides.join(" and ")}</p>}
        {state.state === "changed" && (
          <p className="text-medium">Its content changed since you allowed it, so it is off</p>
        )}
        {state.state === "refused" && <p className="text-critical">{state.reason}</p>}
      </div>
      {state.state !== "refused" && (
        <button type="button" className="button" onClick={() => approve(state.state !== "allowed")}>
          {state.state === "allowed" ? "Switch off" : "Allow"}
        </button>
      )}
      <button
        type="button"
        className="button"
        onClick={() => run(async () => onChange(await request("extension.remove", { name: id })))}
      >
        Remove
      </button>
    </div>
  );
}
