import { useCallback, useEffect, useRef, useState } from "react";

import { Pick } from "../components/DataTable";
import { Severity } from "../components/Severity";
import type { Diagnostic } from "../ipc/bindings/Diagnostic";
import type { RuleTestResult } from "../ipc/bindings/RuleTestResult";
import { request, toBackendError } from "../ipc/client";
import { useEditors } from "../stores/editors";
import { openRule } from "../stores/navigation";
import { confirmDone, run } from "../stores/notifications";
import { useOverlay } from "../stores/overlay";
import { formatStarted, formatTimestamp } from "../utils/format";
import { useRequest } from "../utils/useRequest";
import { applyTheme, monaco } from "./monaco";
import { originText } from "./RulesEditor";

const TEMPLATE = `schema: 1
id: my-rule
name: My rule
description: What this rule looks for.
version: 1
severity: low
severity_reason: Why it has this severity.
confidence: 50
source: process_created
conditions:
  all:
    - field: process.name
      operator: equals
      value: example.exe
false_positives: What harmless activity looks the same.
`;

/** Unsaved text by rule, kept while a tab is not shown. */
const drafts = new Map<string, string>();

export default function RuleEditor({ id }: { id: string | null }) {
  const load = useCallback(
    async () =>
      id === null
        ? { info: undefined, source: TEMPLATE, versions: [] }
        : {
            ...(await request("rule.get", { id })),
            versions: await request("rule.versions", { id }),
          },
    [id],
  );
  const { data, error, reload } = useRequest(load);
  const [source, setSource] = useState<string>();
  const [problems, setProblems] = useState<Diagnostic[]>([]);
  const [result, setResult] = useState<RuleTestResult>();
  const [testError, setTestError] = useState<string>();
  const key = id ?? "";
  const saved = data?.source;
  const text = source ?? drafts.get(key) ?? saved;
  const changed = text !== saved || id === null;
  const broken = problems.some((problem) => problem.severity === "error");

  const change = useCallback(
    (next: string) => {
      drafts.set(key, next);
      setSource(next);
    },
    [key],
  );

  useEffect(() => {
    if (text === undefined) return;
    let current = true;
    const timer = setTimeout(async () => {
      const found = await request("rule.check", { source: text }).catch(() => undefined);
      if (current && found) setProblems(found);
    }, 250);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [text]);

  if (error) return <p className="p-7 text-critical">{error}</p>;
  if (!data || text === undefined) return null;
  const { info, versions } = data;

  const save = () =>
    run(async () => {
      const rule = await request("rule.save", { source: text });
      drafts.delete(key);
      setSource(undefined);
      confirmDone("Rule saved");
      if (rule.id === id) reload();
      else {
        openRule(rule.id);
        // A new rule now has its own tab. A known one was saved as another rule and stays.
        if (id === null) useEditors.getState().close({ type: "rule", id });
      }
    });
  const test = async () => {
    setTestError(undefined);
    try {
      const since = Date.now() * 1000 - 7 * 86_400_000_000;
      setResult(await request("rule.test", { source: text, since }));
    } catch (cause) {
      setTestError(toBackendError(cause).message);
    }
  };
  const remove = () =>
    useOverlay.getState().show({
      kind: "confirm",
      title: info?.origin.from === "changed" ? "Discard your changes?" : "Delete this rule?",
      message: "Earlier versions are kept and come back if you save a rule with this id again.",
      action: info?.origin.from === "changed" ? "Discard" : "Delete",
      confirm: async () => {
        await request("rule.delete", { id: key });
        drafts.delete(key);
        setSource(undefined);
        if (info?.origin.from === "changed") reload();
        else useEditors.getState().open({ type: "rules" });
      },
    });

  return (
    <div className="flex h-full flex-col">
      <div className="flex flex-none flex-wrap items-center gap-2 px-4 py-2">
        <button
          type="button"
          className="button button-primary"
          disabled={!changed || broken}
          onClick={save}
        >
          Save
        </button>
        <button type="button" className="button" disabled={broken} onClick={() => void test()}>
          Test on the last 7 days
        </button>
        {(info?.origin.from === "changed" || info?.origin.from === "user") && (
          <button type="button" className="button" onClick={remove}>
            {info.origin.from === "changed" ? "Discard changes" : "Delete"}
          </button>
        )}
        {versions.length > 0 && (
          <Pick
            label="Earlier versions"
            value=""
            options={[
              ["", "Earlier versions"],
              ...versions.map(
                (version) => [String(version.id), formatTimestamp(version.saved_at)] as const,
              ),
            ]}
            onChange={(chosen) => {
              const version = versions.find((candidate) => String(candidate.id) === chosen);
              if (version) change(version.source);
            }}
          />
        )}
        <span className="ml-auto text-secondary">
          {info ? originText(info.origin) : "Not saved yet"}
          {info && changed && ", not saved"}
        </span>
      </div>
      <YamlEditor value={text} problems={problems} onChange={change} />
      <div className="max-h-[40%] flex-none overflow-y-auto border-t border-border px-4 py-2 empty:hidden">
        {problems.map((problem) => (
          <p key={`${problem.line}:${problem.message}`}>
            <span className={problem.severity === "error" ? "text-critical" : "text-medium"}>
              Line {problem.line}
            </span>{" "}
            {problem.message}
          </p>
        ))}
        {testError && <p className="text-critical">{testError}</p>}
        {result && <TestResult result={result} />}
      </div>
    </div>
  );
}

function TestResult({ result: { findings, events, limited } }: { result: RuleTestResult }) {
  const open = useEditors((state) => state.open);
  return (
    <>
      <p>
        {findings.length === 1 ? "1 alert" : `${findings.length} alerts`} from {events} recorded
        events{limited && ", the latest ones only"}. None was saved.
      </p>
      {findings.slice(0, 100).map((finding) => (
        <button
          key={finding.event_ids.join()}
          type="button"
          className="flex w-full gap-4 rounded-[3px] py-0.5 text-left hover:bg-hover"
          onClick={() => {
            const id = finding.event_ids.at(-1);
            if (id !== undefined) open({ type: "event", id });
          }}
        >
          <span className="data flex-none text-secondary">
            {formatStarted(finding.occurred_at)}
          </span>
          <Severity level={finding.severity} />
          <span className="truncate">{finding.summary}</span>
        </button>
      ))}
    </>
  );
}

interface YamlEditorProps {
  value: string;
  problems: Diagnostic[];
  onChange: (value: string) => void;
}

function YamlEditor({ value, problems, onChange }: YamlEditorProps) {
  const container = useRef<HTMLDivElement>(null);
  const editor = useRef<monaco.editor.IStandaloneCodeEditor>(null);
  const initial = useRef(value);
  const changed = useRef(onChange);
  useEffect(() => {
    changed.current = onChange;
  }, [onChange]);

  useEffect(() => {
    if (!container.current) return;
    applyTheme();
    const created = monaco.editor.create(container.current, {
      value: initial.current,
      language: "yaml",
      automaticLayout: true,
      fontFamily: "JetBrains Mono Variable",
      fontSize: 13,
      minimap: { enabled: false },
      scrollBeyondLastLine: false,
      tabSize: 2,
      ariaLabel: "Rule",
    });
    editor.current = created;
    created.onDidChangeModelContent(() => changed.current(created.getValue()));
    return () => {
      created.getModel()?.dispose();
      created.dispose();
    };
  }, []);

  useEffect(() => {
    // Only for text that did not come from typing, such as an earlier version.
    if (editor.current && editor.current.getValue() !== value) editor.current.setValue(value);
  }, [value]);

  useEffect(() => {
    const model = editor.current?.getModel();
    if (!model) return;
    monaco.editor.setModelMarkers(
      model,
      "rustraven",
      problems.map(({ line, column, severity, message }) => ({
        message,
        severity:
          severity === "error" ? monaco.MarkerSeverity.Error : monaco.MarkerSeverity.Warning,
        startLineNumber: line,
        endLineNumber: line,
        startColumn: column,
        endColumn: model.getLineMaxColumn(Math.min(Math.max(line, 1), model.getLineCount())),
      })),
    );
  }, [problems]);

  return <div ref={container} className="min-h-0 flex-1" />;
}
