import {
  ArrowDown,
  ArrowUp,
  Copy,
  type LucideIcon,
  Plus,
  Power,
  PowerOff,
  Trash2,
  X,
} from "lucide-react";
import {
  type KeyboardEvent,
  lazy,
  type ReactNode,
  Suspense,
  useCallback,
  useEffect,
  useState,
} from "react";

import { Pick } from "../components/DataTable";
import { Hint } from "../components/Hint";
import { SplitView } from "../components/SplitView";
import type { Highlight } from "../ipc/bindings/Highlight";
import type { HttpAction } from "../ipc/bindings/HttpAction";
import type { HttpCondition } from "../ipc/bindings/HttpCondition";
import type { HttpField } from "../ipc/bindings/HttpField";
import type { HttpOperator } from "../ipc/bindings/HttpOperator";
import type { HttpRule } from "../ipc/bindings/HttpRule";
import type { MessageKind } from "../ipc/bindings/MessageKind";
import type { RuleMatches } from "../ipc/bindings/RuleMatches";
import { request, toBackendError } from "../ipc/client";
import { confirmDone } from "../stores/notifications";
import { useOverlay } from "../stores/overlay";
import { type How, howOf, select, type Selection } from "../utils/multiSelect";
import { useRequest } from "../utils/useRequest";
import { HIGHLIGHT, httpSessions, httpStatus, newRule, useHttp } from "./store";

const CodeView = lazy(() => import("../components/CodeView"));

const FIELDS: [HttpField, string][] = [
  ["host", "Host"],
  ["path", "Path"],
  ["url", "Address"],
  ["method", "Method"],
  ["query_parameter", "Parameter"],
  ["process", "Program"],
  ["request_header", "Request header"],
  ["request_body", "Request body"],
  ["status", "Status"],
  ["response_header", "Response header"],
  ["response_body", "Response body"],
  ["response_size", "Response size"],
  ["wait_time", "Wait in ms"],
];
const NAMED: HttpField[] = ["query_parameter", "request_header", "response_header"];

const OPERATORS: [HttpOperator, string, string][] = [
  ["equals", "is", "is not"],
  ["contains", "contains", "does not contain"],
  ["starts_with", "starts with", "does not start with"],
  ["ends_with", "ends with", "does not end with"],
  ["matches", "fits pattern", "does not fit pattern"],
  ["greater", "is above", "is not above"],
  ["less", "is below", "is not below"],
  ["exists", "exists", "does not exist"],
];

type Kind = HttpAction["action"];
const ACTIONS: [Kind, string][] = [
  ["highlight", "Highlight"],
  ["hide", "Hide in the list"],
  ["break", "Hold until I decide"],
  ["block", "Block"],
  ["respond", "Answer instead of the server"],
  ["delay", "Wait before sending"],
  ["replace_url", "Replace in address"],
  ["set_header", "Set header"],
  ["remove_header", "Remove header"],
  ["replace_body", "Replace in body"],
  ["set_status", "Set status"],
];
const GROUPS: [string, Kind[]][] = [
  ["Mark", ["highlight", "hide"]],
  ["Stop", ["break", "block", "respond", "delay"]],
  ["Change", ["replace_url", "set_header", "remove_header", "replace_body", "set_status"]],
];
const COLORS = Object.keys(HIGHLIGHT).map(
  (color) => [color as Highlight, color[0]?.toUpperCase() + color.slice(1)] as const,
);
const MESSAGES: [MessageKind, string][] = [
  ["request", "Request"],
  ["response", "Response"],
];

function newAction(kind: Kind): HttpAction {
  switch (kind) {
    case "highlight":
      return { action: kind, color: "blue" };
    case "hide":
    case "block":
      return { action: kind };
    case "break":
      return { action: kind, message: "request" };
    case "respond":
      return { action: kind, status: 200, content_type: "text/plain", body: "" };
    case "delay":
      return { action: kind, milliseconds: 1_000 };
    case "replace_url":
      return { action: kind, find: "", replace: "" };
    case "set_header":
      return { action: kind, message: "request", name: "", value: "" };
    case "remove_header":
      return { action: kind, message: "request", name: "" };
    case "replace_body":
      return { action: kind, message: "response", find: "", replace: "" };
    case "set_status":
      return { action: kind, status: 200 };
  }
}

/** Rows need an identity that survives moving and editing. */
interface Draft {
  id: number;
  rule: HttpRule;
}
let lastId = 0;
const draft = (rule: HttpRule): Draft => {
  lastId += 1;
  return { id: lastId, rule };
};

const replaceAt = <T,>(items: T[], index: number, item: T) =>
  items.map((other, i) => (i === index ? item : other));
const without = <T,>(items: T[], index: number) => items.filter((_, i) => i !== index);

/** Starting points for common wishes. */
const TEMPLATES: [string, () => HttpRule][] = [
  ["Empty rule", () => newRule("New rule", undefined, [newAction("highlight")])],
  [
    "Highlight errors",
    () => ({
      ...newRule("Highlight errors", undefined, [{ action: "highlight", color: "red" }]),
      conditions: [newCondition("status", "greater", "399")],
    }),
  ],
  [
    "Highlight slow requests",
    () => ({
      ...newRule("Highlight slow requests", undefined, [{ action: "highlight", color: "orange" }]),
      conditions: [newCondition("wait_time", "greater", "1000")],
    }),
  ],
  ["Block a host", () => newRule("Block a host", "example.com", [{ action: "block" }])],
  [
    "Hold requests that send data",
    () => ({
      ...newRule("Hold requests that send data", undefined, [
        { action: "break", message: "request" },
      ]),
      matching: "any",
      conditions: [
        newCondition("method", "equals", "POST"),
        newCondition("method", "equals", "PUT"),
      ],
    }),
  ],
  [
    "Answer with own JSON",
    () => ({
      ...newRule("Answer with own JSON", undefined, [
        {
          action: "respond",
          status: 200,
          content_type: "application/json",
          body: '{\n  "ok": true\n}\n',
        },
      ]),
      conditions: [newCondition("url", "matches", "https://api.example.com/users*")],
    }),
  ],
  [
    "Send to another server",
    () => ({
      ...newRule("Send to another server", "example.com", [
        { action: "replace_url", find: "https://example.com", replace: "http://localhost:3000" },
      ]),
    }),
  ],
  [
    "Add a request header",
    () =>
      newRule("Add a request header", "example.com", [
        { action: "set_header", message: "request", name: "X-Debug", value: "1" },
      ]),
  ],
  [
    "Slow down a host",
    () => newRule("Slow down a host", "example.com", [{ action: "delay", milliseconds: 2_000 }]),
  ],
];

function newCondition(field: HttpField, operator: HttpOperator, value: string): HttpCondition {
  return { field, name: "", negated: false, operator, value };
}

export default function HttpRulesEditor() {
  const load = useCallback(() => request("http.rules"), []);
  const { data, error } = useRequest(load);
  if (error) return <p className="p-7 text-critical">{error}</p>;
  return data ? <Rules saved={data} /> : null;
}

function Rules({ saved }: { saved: HttpRule[] }) {
  const [drafts, setDrafts] = useState(() => saved.map(draft));
  const [stored, setStored] = useState(saved);
  const wanted = useHttp((state) => state.rule);
  const [selected, setSelected] = useState(
    () => (drafts.findLast(({ rule }) => rule.name === wanted) ?? drafts[0])?.id,
  );
  const [followed, setFollowed] = useState(wanted);
  // The user came from a request, to see the rule that applied to it.
  if (wanted !== followed) {
    setFollowed(wanted);
    const target = drafts.findLast(({ rule }) => rule.name === wanted);
    if (target) setSelected(target.id);
  }
  const [marks, setMarks] = useState<Selection<number>>({ ids: new Set(), anchor: undefined });
  const [problem, setProblem] = useState<string>();
  const [dragged, setDragged] = useState<number>();
  const rules = drafts.map(({ rule }) => rule);
  const changed = JSON.stringify(rules) !== JSON.stringify(stored);
  const index = drafts.findIndex(({ id }) => id === selected);
  const current = drafts[index];

  const edit = (next: Draft[]) => {
    setDrafts(next);
    setProblem(undefined);
  };
  const store = async (next: HttpRule[]) => {
    try {
      setStored(await request("http.rules_save", { rules: next }));
      setProblem(undefined);
      return true;
    } catch (cause) {
      setProblem(toBackendError(cause).message);
      return false;
    }
  };
  const move = (from: number, to: number) => {
    const next = [...drafts];
    const [moved] = next.splice(from, 1);
    if (moved) next.splice(to, 0, moved);
    edit(next);
  };
  const add = () =>
    useOverlay.getState().show({
      kind: "pick",
      placeholder: "Start with",
      items: TEMPLATES.map(([label, create]) => ({
        label,
        run: () => {
          const added = draft(create());
          edit([...drafts, added]);
          setSelected(added.id);
        },
      })),
    });

  const chosen = drafts.filter(({ id }) => marks.ids.has(id));
  const choose = (id: number, how: How) => {
    const order = drafts.map((other) => other.id);
    setMarks(select(marks, order, id, how));
    if (how === "only") setSelected(id);
  };
  const removeChosen = () => {
    const left = drafts.filter(({ id }) => !marks.ids.has(id));
    edit(left);
    setMarks({ ids: new Set(), anchor: undefined });
    if (!left.some(({ id }) => id === selected)) setSelected(left[0]?.id);
  };
  const switchChosen = (enabled: boolean) =>
    edit(
      drafts.map(({ id, rule }) =>
        marks.ids.has(id) ? { id, rule: { ...rule, enabled } } : { id, rule },
      ),
    );
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Delete" && chosen.length > 0) removeChosen();
    else if (event.key === "a" && event.ctrlKey) {
      setMarks({ ids: new Set(drafts.map(({ id }) => id)), anchor: drafts[0]?.id });
    } else return;
    event.preventDefault();
  };

  const list = (
    <div className="flex h-full flex-col">
      <div className="flex flex-none items-center gap-2 px-3 py-2">
        <button type="button" className="button inline-flex items-center gap-1.5" onClick={add}>
          <Plus size={14} /> New rule
        </button>
        {chosen.length > 1 ? (
          <div className="ml-auto flex items-center gap-1">
            <span className="mr-1 text-secondary">{chosen.length} selected</span>
            <Tool label="Switch on" icon={Power} onClick={() => switchChosen(true)} />
            <Tool label="Switch off" icon={PowerOff} onClick={() => switchChosen(false)} />
            <Tool label="Delete selected" icon={Trash2} onClick={removeChosen} />
          </div>
        ) : (
          <span className="ml-auto truncate text-secondary">Applied from top to bottom</span>
        )}
      </div>
      <ul aria-label="HTTP rules" className="min-h-0 flex-1 overflow-y-auto">
        {drafts.map(({ id, rule }, position) => (
          // oxlint-disable-next-line jsx-a11y/no-noninteractive-element-interactions -- buttons in the form do the same
          <li
            key={id}
            draggable
            className={`flex items-start gap-2 border-l-2 px-3 py-1.5 ${
              id === selected ? "border-accent" : "border-transparent"
            } ${
              id === selected || marks.ids.has(id) ? "bg-active" : "hover:bg-hover"
            } ${rule.enabled ? "" : "opacity-60"} ${dragged === position ? "opacity-40" : ""}`}
            onDragStart={() => setDragged(position)}
            onDragEnd={() => setDragged(undefined)}
            onDragOver={(event) => dragged !== undefined && event.preventDefault()}
            onDrop={() => dragged !== undefined && move(dragged, position)}
          >
            <input
              type="checkbox"
              className="mt-1 accent-accent"
              aria-label={`Use ${rule.name}`}
              checked={rule.enabled}
              onChange={() =>
                edit(replaceAt(drafts, position, { id, rule: { ...rule, enabled: !rule.enabled } }))
              }
            />
            <button
              type="button"
              aria-current={id === selected}
              className="min-w-0 flex-1 text-left"
              onClick={(event) => choose(id, howOf(event))}
              onKeyDown={onKeyDown}
            >
              <span className="block truncate">{rule.name || "Without a name"}</span>
              <span className="block truncate text-secondary">{summary(rule)}</span>
            </button>
          </li>
        ))}
      </ul>
      {drafts.length === 0 && (
        <p className="flex-1 px-3 text-secondary">
          There are no rules yet. A rule can highlight, hide, hold, block, change or answer requests
          that pass the HTTP capture.
        </p>
      )}
    </div>
  );

  return (
    <div className="flex h-full flex-col">
      <div className="flex h-11 flex-none items-center gap-2 border-b border-border px-3">
        <button
          type="button"
          className="button button-primary"
          disabled={!changed}
          onClick={() => void store(rules).then((done) => done && confirmDone("Rules saved"))}
        >
          Save
        </button>
        <button
          type="button"
          className="button"
          disabled={!changed}
          onClick={() => {
            const next = stored.map(draft);
            edit(next);
            setSelected(next[0]?.id);
          }}
        >
          Discard
        </button>
        {problem ? (
          <span role="alert" className="min-w-0 truncate text-critical" title={problem}>
            {problem}
          </span>
        ) : (
          <span className="text-secondary">
            {changed ? "Not saved yet" : "New requests follow these rules"}
          </span>
        )}
      </div>
      <SplitView
        name="http-rules"
        beside
        share={0.68}
        first={list}
        second={
          current && (
            <RuleForm
              key={current.id}
              rule={current.rule}
              first={index === 0}
              last={index === drafts.length - 1}
              onChange={(rule) => edit(replaceAt(drafts, index, { id: current.id, rule }))}
              onMove={(by) => move(index, index + by)}
              onCopy={() => {
                const copied = draft({ ...current.rule, name: `${current.rule.name} (copy)` });
                edit(drafts.toSpliced(index + 1, 0, copied));
                setSelected(copied.id);
              }}
              onDelete={() => {
                edit(without(drafts, index));
                setSelected((drafts[index + 1] ?? drafts[index - 1])?.id);
              }}
            />
          )
        }
      />
    </div>
  );
}

const nameOf = <T extends string>(options: readonly (readonly [T, string])[], id: T) =>
  options.find(([other]) => other === id)?.[1] ?? id;

/** The rule in one line, as a person would say it. */
function summary({ matching, conditions, actions }: HttpRule): string {
  const when = conditions.map(({ field, name, negated, operator, value }) => {
    const words = OPERATORS.find(([id]) => id === operator);
    const subject = NAMED.includes(field) && name ? name : nameOf(FIELDS, field);
    return `${subject} ${words?.[negated ? 2 : 1]}${operator === "exists" ? "" : ` ${value}`}`;
  });
  const then = actions.map(({ action }) => nameOf(ACTIONS, action).toLowerCase()).join(", ");
  const joined = when.join(matching === "all" ? " and " : " or ");
  return `${joined || "Every request"}: ${then || "nothing"}`;
}

interface RuleFormProps {
  rule: HttpRule;
  first: boolean;
  last: boolean;
  onChange: (rule: HttpRule) => void;
  onMove: (by: 1 | -1) => void;
  onCopy: () => void;
  onDelete: () => void;
}

function RuleForm({ rule, first, last, onChange, onMove, onCopy, onDelete }: RuleFormProps) {
  const { name, matching, conditions, actions } = rule;
  return (
    <section aria-label="Rule" className="h-full space-y-6 overflow-y-auto p-5">
      <div className="flex items-center gap-1">
        <input
          aria-label="Name"
          placeholder="Name of the rule"
          className="field min-w-0 flex-1 font-semibold"
          maxLength={100}
          value={name}
          onChange={(event) => onChange({ ...rule, name: event.target.value })}
        />
        <Tool label="Move up" disabled={first} onClick={() => onMove(-1)} icon={ArrowUp} />
        <Tool label="Move down" disabled={last} onClick={() => onMove(1)} icon={ArrowDown} />
        <Tool label="Duplicate" onClick={onCopy} icon={Copy} />
        <Tool label="Delete rule" onClick={onDelete} icon={Trash2} />
      </div>

      <div>
        <div className="mb-2 flex items-center gap-3">
          <h3 className="font-semibold">When</h3>
          {conditions.length > 1 && (
            <Pick
              label="How conditions combine"
              value={matching}
              options={[
                ["all", "all of these hold"],
                ["any", "any of these holds"],
              ]}
              onChange={(next) => onChange({ ...rule, matching: next })}
            />
          )}
        </div>
        {conditions.length === 0 && <p className="mb-2">Every request</p>}
        <div className="space-y-2">
          {conditions.map((each, index) => (
            <Row
              // oxlint-disable-next-line react/no-array-index-key -- conditions have no identity
              key={index}
              remove="Remove condition"
              onRemove={() => onChange({ ...rule, conditions: without(conditions, index) })}
            >
              <Condition
                condition={each}
                onChange={(next) =>
                  onChange({ ...rule, conditions: replaceAt(conditions, index, next) })
                }
              />
            </Row>
          ))}
        </div>
        <Add
          label="Add condition"
          onClick={() =>
            onChange({ ...rule, conditions: [...conditions, newCondition("host", "equals", "")] })
          }
        />
        <Preview rule={rule} />
      </div>

      <div>
        <h3 className="mb-2 font-semibold">Then</h3>
        <div className="space-y-3">
          {actions.map((action, index) => (
            <Row
              // oxlint-disable-next-line react/no-array-index-key -- actions have no identity
              key={index}
              remove="Remove action"
              onRemove={() => onChange({ ...rule, actions: without(actions, index) })}
            >
              <select
                aria-label="Action"
                className="field w-56"
                value={action.action}
                onChange={(event) =>
                  onChange({
                    ...rule,
                    actions: replaceAt(actions, index, newAction(event.target.value as Kind)),
                  })
                }
              >
                {GROUPS.map(([title, kinds]) => (
                  <optgroup key={title} label={title}>
                    {kinds.map((kind) => (
                      <option key={kind} value={kind}>
                        {nameOf(ACTIONS, kind)}
                      </option>
                    ))}
                  </optgroup>
                ))}
              </select>
              <Action
                action={action}
                onChange={(next) => onChange({ ...rule, actions: replaceAt(actions, index, next) })}
              />
            </Row>
          ))}
        </div>
        <Add
          label="Add action"
          onClick={() => onChange({ ...rule, actions: [...actions, newAction("highlight")] })}
        />
      </div>
    </section>
  );
}

/** How many recorded requests the conditions fit, so that a mistake shows at once. */
function Preview({ rule }: { rule: HttpRule }) {
  const { data: status } = httpStatus.use();
  const { data: sessions } = httpSessions.use();
  const session = status?.running?.session ?? sessions?.[0]?.id;
  const [found, setFound] = useState<RuleMatches>();
  const { matching, conditions } = rule;
  useEffect(() => {
    if (session === undefined) return;
    let current = true;
    const timer = setTimeout(async () => {
      const tried = { name: "Preview", enabled: true, matching, conditions, actions: [] };
      const next = await request("http.try_rule", { session, rule: tried }).catch(() => undefined);
      if (current) setFound(next);
    }, 250);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [session, matching, conditions]);
  if (!found || found.total === 0) return null;
  return (
    <output className="mt-2 block text-secondary tabular-nums">
      Fits {found.matching} of {found.total} requests in the latest session
      {found.unsure > 0 && `. For ${found.unsure} more it depends on the body`}
    </output>
  );
}

interface ToolProps {
  label: string;
  icon: LucideIcon;
  disabled?: boolean;
  onClick: () => void;
}

function Tool({ label, icon: Icon, disabled = false, onClick }: ToolProps) {
  return (
    <Hint text={label}>
      <button
        type="button"
        aria-label={label}
        className="icon-button size-7 disabled:opacity-40"
        disabled={disabled}
        onClick={onClick}
      >
        <Icon size={15} />
      </button>
    </Hint>
  );
}

function Row(props: { children: ReactNode; remove: string; onRemove: () => void }) {
  return (
    <div className="flex items-start gap-2">
      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">{props.children}</div>
      <button
        type="button"
        aria-label={props.remove}
        className="icon-button mt-0.5 flex-none"
        onClick={props.onRemove}
      >
        <X size={14} />
      </button>
    </div>
  );
}

function Add({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      className="mt-2 flex items-center gap-1 text-secondary hover:text-primary"
      onClick={onClick}
    >
      <Plus size={14} /> {label}
    </button>
  );
}

interface TextProps {
  label: string;
  value: string;
  wide?: boolean;
  onChange: (value: string) => void;
}

function Text({ label, value, wide = false, onChange }: TextProps) {
  return (
    <input
      aria-label={label}
      placeholder={label}
      spellCheck={false}
      className={`field data min-w-0 ${wide ? "min-w-56 flex-1" : "w-40"}`}
      value={value}
      onChange={(event) => onChange(event.target.value)}
    />
  );
}

interface ConditionProps {
  condition: HttpCondition;
  onChange: (condition: HttpCondition) => void;
}

function Condition({ condition, onChange }: ConditionProps) {
  const { field, name, negated, operator, value } = condition;
  return (
    <>
      <Pick
        label="Field"
        value={field}
        options={FIELDS}
        onChange={(next) => onChange({ ...condition, field: next })}
      />
      {NAMED.includes(field) && (
        <Text
          label="Name"
          value={name}
          onChange={(next) => onChange({ ...condition, name: next })}
        />
      )}
      <Pick
        label="Comparison"
        value={`${negated ? "not " : ""}${operator}`}
        options={OPERATORS.flatMap(([id, is, isNot]) => [
          [id as string, is] as const,
          [`not ${id}`, isNot] as const,
        ])}
        onChange={(next) =>
          onChange({
            ...condition,
            negated: next.startsWith("not "),
            operator: next.replace("not ", "") as HttpOperator,
          })
        }
      />
      {operator !== "exists" && (
        <Text
          label={operator === "matches" ? "Pattern with *" : "Value"}
          wide
          value={value}
          onChange={(next) => onChange({ ...condition, value: next })}
        />
      )}
    </>
  );
}

function languageFor(type: string) {
  const known = ["json", "html", "xml", "css", "javascript"] as const;
  return known.find((language) => type.includes(language)) ?? "plaintext";
}

function Action({
  action,
  onChange,
}: {
  action: HttpAction;
  onChange: (action: HttpAction) => void;
}) {
  const message = "message" in action && (
    <Pick
      label="Message"
      value={action.message}
      options={MESSAGES}
      onChange={(next) => onChange({ ...action, message: next })}
    />
  );
  const number = (text: string) => Number(text.replaceAll(/\D/g, "").slice(0, 5));
  switch (action.action) {
    case "highlight":
      return (
        <>
          <Pick
            label="Colour"
            value={action.color}
            options={COLORS}
            onChange={(color) => onChange({ ...action, color })}
          />
          <span
            className="size-3.5 rounded-[3px]"
            style={{ background: HIGHLIGHT[action.color] }}
          />
        </>
      );
    case "hide":
    case "block":
      return null;
    case "break":
      return message;
    case "respond":
      return (
        <>
          <Text
            label="Status"
            value={String(action.status)}
            onChange={(next) => onChange({ ...action, status: number(next) })}
          />
          <Text
            label="Content type"
            value={action.content_type}
            onChange={(next) => onChange({ ...action, content_type: next })}
          />
          <div className="h-48 w-full border border-border">
            <Suspense fallback={null}>
              <CodeView
                label="Body"
                value={action.body}
                language={languageFor(action.content_type)}
                onChange={(body) => onChange({ ...action, body })}
              />
            </Suspense>
          </div>
        </>
      );
    case "delay":
      return (
        <>
          <Text
            label="Milliseconds"
            value={String(action.milliseconds)}
            onChange={(next) => onChange({ ...action, milliseconds: number(next) })}
          />
          ms
        </>
      );
    case "set_header":
      return (
        <>
          {message}
          <Text
            label="Header name"
            value={action.name}
            onChange={(next) => onChange({ ...action, name: next })}
          />
          <Text
            label="Header value"
            wide
            value={action.value}
            onChange={(next) => onChange({ ...action, value: next })}
          />
        </>
      );
    case "remove_header":
      return (
        <>
          {message}
          <Text
            label="Header name"
            value={action.name}
            onChange={(next) => onChange({ ...action, name: next })}
          />
        </>
      );
    case "replace_url":
    case "replace_body":
      return (
        <>
          {message}
          <Text
            label="Find"
            wide
            value={action.find}
            onChange={(next) => onChange({ ...action, find: next })}
          />
          <Text
            label="Replace with"
            wide
            value={action.replace}
            onChange={(next) => onChange({ ...action, replace: next })}
          />
        </>
      );
    case "set_status":
      return (
        <Text
          label="Status"
          value={String(action.status)}
          onChange={(next) => onChange({ ...action, status: number(next) })}
        />
      );
  }
}
