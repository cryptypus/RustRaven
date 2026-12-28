import { FileSearch, Power } from "lucide-react";
import { useCallback, useMemo, useState } from "react";

import { type Column, DataTable, FilterField, Toolbar } from "../components/DataTable";
import { Severity, SEVERITY_RANK } from "../components/Severity";
import type { RuleOrigin } from "../ipc/bindings/RuleOrigin";
import type { RuleSummary } from "../ipc/bindings/RuleSummary";
import { request } from "../ipc/client";
import { openRule } from "../stores/navigation";
import { confirmDone, notify, run } from "../stores/notifications";
import { chooseFile, chooseFolder } from "../utils/choosePath";
import { useRequest } from "../utils/useRequest";

export function originText(origin: RuleOrigin): string {
  switch (origin.from) {
    case "built_in":
      return "Built in";
    case "changed":
      return "Changed";
    case "user":
      return "Yours";
    case "extension":
      return origin.name;
  }
}

const columnsFor = (toggle: (rule: RuleSummary) => void): Column<RuleSummary>[] => [
  {
    title: "On",
    width: "2rem",
    cell: (rule) => (
      <input
        type="checkbox"
        aria-label={`Use ${rule.name}`}
        className="block accent-accent"
        checked={rule.enabled}
        onChange={() => toggle(rule)}
      />
    ),
  },
  {
    title: "Rule",
    width: "minmax(16rem, 1.2fr)",
    main: true,
    cell: (r) => r.name,
    sort: (r) => r.name,
  },
  {
    title: "Severity",
    width: "4.5rem",
    cell: (r) => <Severity level={r.severity} />,
    sort: (r) => -SEVERITY_RANK[r.severity],
  },
  {
    title: "Origin",
    width: "6rem",
    cell: (r) => originText(r.origin),
    sort: (r) => originText(r.origin),
  },
  { title: "Description", width: "minmax(14rem, 2fr)", cell: (r) => r.description },
];

export default function RulesEditor() {
  const load = useCallback(() => request("rule.list"), []);
  const { data: rules, error, reload } = useRequest(load);
  const [filter, setFilter] = useState("");

  const toggle = useCallback(
    ({ id, enabled }: RuleSummary) =>
      run(async () => {
        await request("rule.switch", { id, enabled: !enabled });
        reload();
      }),
    [reload],
  );
  const columns = useMemo(() => columnsFor(toggle), [toggle]);

  const importRules = () =>
    run(async () => {
      const path = await chooseFile("Import rules", "Rules", ["yaml", "yml"]);
      if (!path) return;
      const { imported, problems } = await request("rule.import", { path });
      reload();
      if (problems.length > 0) notify(problems.join("\n"));
      else
        confirmDone(
          imported.length === 1 ? "Imported 1 rule" : `Imported ${imported.length} rules`,
        );
    });
  const exportRules = () =>
    run(async () => {
      const folder = await chooseFolder("Export rules to");
      if (!folder) return;
      const { files } = await request("rule.export", { folder });
      confirmDone(`Exported ${files} rules`);
    });

  const text = filter.trim().toLowerCase();
  const shown = (rules ?? []).filter((rule) =>
    `${rule.name} ${rule.id} ${rule.description} ${rule.tags.join(" ")}`
      .toLowerCase()
      .includes(text),
  );
  return (
    <div className="flex h-full flex-col">
      <Toolbar>
        <FilterField
          label="Filter rules"
          placeholder="Filter rules"
          value={filter}
          onChange={setFilter}
        />
        {error && <span className="text-critical">{error}</span>}
        <div className="ml-auto flex gap-2">
          <button type="button" className="button" onClick={() => openRule(undefined)}>
            New rule
          </button>
          <button type="button" className="button" onClick={importRules}>
            Import
          </button>
          <button type="button" className="button" onClick={exportRules}>
            Export
          </button>
        </div>
      </Toolbar>
      <DataTable
        label="Rules"
        rows={shown}
        id={(rule) => rule.id}
        columns={columns}
        onOpen={(rule) => openRule(rule.id)}
        menu={(rule) => [
          { label: "Open", icon: FileSearch, run: () => openRule(rule.id) },
          {
            label: rule.enabled ? "Switch off" : "Switch on",
            icon: Power,
            run: () => toggle(rule),
          },
        ]}
      />
    </div>
  );
}
