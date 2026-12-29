import { Eraser, Play, RotateCw, Settings2, Square, StepForward, Trash2 } from "lucide-react";
import { type ReactNode, useState } from "react";

import { FilterField, Pick } from "../components/DataTable";
import { Hint } from "../components/Hint";
import type { Exchange } from "../ipc/bindings/Exchange";
import type { HttpSettings } from "../ipc/bindings/HttpSettings";
import type { HttpStatus } from "../ipc/bindings/HttpStatus";
import type { MessageKind } from "../ipc/bindings/MessageKind";
import { request } from "../ipc/client";
import { copy } from "../menus/copy";
import { confirmDone, notify, run } from "../stores/notifications";
import { chooseFolder } from "../utils/choosePath";
import { formatTimestamp } from "../utils/format";
import { Certificate, setUpDecryption } from "./Certificate";
import {
  deleteRequests,
  deleteSessions,
  filterText,
  follow,
  httpSessions,
  httpStatus,
  isHeld,
  NO_FILTERS,
  NO_MARKS,
  useHttp,
} from "./store";

const HOLD = [
  ["", "No breakpoints"],
  ["request", "Hold every request"],
  ["response", "Hold every response"],
] as const;

interface CaptureBarProps {
  status: HttpStatus;
  session: number | undefined;
  live: boolean;
  exchange: Exchange | undefined;
  visible: Exchange[];
  chosen: Exchange[];
}

export function CaptureBar({
  status,
  session,
  live,
  exchange,
  visible,
  chosen: marked,
}: CaptureBarProps) {
  const { running, settings, authority } = status;
  const { data: sessions } = httpSessions.use();
  const { session: chosen, text, filters } = useHttp();
  const [configuring, setConfiguring] = useState(false);
  const [busy, setBusy] = useState(false);
  const several = marked.length > 1 ? marked : undefined;
  const held = visible.filter(isHeld);
  const decrypts = (running?.decrypt_hosts ?? settings.decrypt_hosts).length > 0;

  const change = (action: () => Promise<unknown>) => {
    setBusy(true);
    run(async () => {
      try {
        await action();
      } finally {
        await Promise.all([httpStatus.refresh(), httpSessions.refresh()]);
        setBusy(false);
      }
    });
  };
  const start = (next: HttpSettings = settings) =>
    change(async () => {
      await request("http.start", next);
      useHttp.setState({ session: undefined, selected: undefined, marked: NO_MARKS });
    });
  // Without a trusted certificate HTTPS stays unread, so that is settled before the first request.
  const ask = () =>
    setUpDecryption(
      authority,
      () =>
        start(
          authority?.trusted || settings.decrypt_hosts.length > 0
            ? settings
            : { ...settings, decrypt_hosts: ["*"] },
        ),
      { label: "Start without it", run: () => start() },
    );
  const apply = (next: HttpSettings) => change(() => request("http.configure", next));
  const decrypt = () => {
    if (decrypts) apply({ ...settings, decrypt_hosts: [] });
    else setUpDecryption(authority, () => apply({ ...settings, decrypt_hosts: ["*"] }));
  };
  const save = () =>
    run(async () => {
      const folder = session !== undefined && (await chooseFolder("Export the requests to"));
      if (!folder) return;
      const filter = filterText(text, filters);
      const path = await request("http.export", {
        session,
        filter,
        ids: several?.map(({ id }) => id) ?? null,
        folder,
      });
      confirmDone(`Written to ${path}`);
    });
  const filtered = text !== "" || filters !== NO_FILTERS;

  return (
    <div className="flex-none">
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1.5 px-3 py-2">
        <button
          type="button"
          className={`button inline-flex items-center gap-1.5 ${running ? "" : "button-primary"}`}
          disabled={busy}
          onClick={() => (running ? change(() => request("http.stop")) : ask())}
        >
          {running ? <Square size={13} className="text-critical" /> : <Play size={13} />}
          {running ? "Stop capture" : "Start capture"}
        </button>
        <Tool
          label="Capture settings"
          onClick={() => setConfiguring(!configuring)}
          on={configuring}
        >
          <Settings2 size={16} />
        </Tool>
        <span className="mx-1 h-5 w-px bg-border" />
        <Tool
          label="Send again"
          disabled={!running || !exchange || exchange.tunnel}
          onClick={() =>
            run(async () => {
              if (session === undefined || !exchange) return;
              follow(await request("http.replay", { session, id: exchange.id }));
            })
          }
        >
          <RotateCw size={16} />
        </Tool>
        <Tool
          label={held.length > 0 ? `Let ${held.length} held go on` : "Let held requests go on"}
          disabled={held.length === 0}
          onClick={() =>
            run(() =>
              Promise.all(
                held.map(({ id }) =>
                  request("http.answer", { id, answer: { decision: "continue", edited: null } }),
                ),
              ),
            )
          }
        >
          <StepForward size={16} />
        </Tool>
        <Tool
          label="Clear the list. The requests stay recorded"
          disabled={visible.length === 0}
          onClick={() => {
            const last = visible.at(-1);
            if (session === undefined || !last) return;
            const id = Math.max(...visible.map((other) => other.id));
            useHttp.setState({ cleared: { session, id }, selected: undefined, marked: NO_MARKS });
          }}
        >
          <Eraser size={16} />
        </Tool>
        <Tool
          label={several ? `Delete ${several.length} selected` : "Delete selected"}
          disabled={marked.length === 0 || session === undefined}
          onClick={() =>
            session !== undefined &&
            deleteRequests(
              session,
              marked.map(({ id }) => id),
            )
          }
        >
          <Trash2 size={16} />
        </Tool>
        <Pick
          label="Breakpoints"
          value={running?.hold ?? ""}
          options={HOLD}
          onChange={(hold) =>
            running
              ? change(() =>
                  request("http.hold", { message: hold === "" ? null : (hold as MessageKind) }),
                )
              : notify("Start capturing first")
          }
        />
        <label className="flex items-center gap-1.5 whitespace-nowrap">
          <input
            type="checkbox"
            className="accent-accent"
            checked={decrypts}
            disabled={busy}
            onChange={decrypt}
          />
          Decrypt HTTPS
        </label>
        <span className="mx-1 h-5 w-px bg-border" />
        <FilterField
          label="Filter requests"
          placeholder="Words, host: status:4xx type:json"
          value={text}
          onChange={(next) => useHttp.setState({ text: next })}
        />
        {filtered && (
          <button
            type="button"
            className="text-secondary hover:text-primary"
            onClick={() => useHttp.setState({ text: "", filters: NO_FILTERS })}
          >
            Reset filters
          </button>
        )}
        <output className="whitespace-nowrap text-secondary tabular-nums">
          {several
            ? `${several.length} of ${visible.length} selected`
            : visible.length === 1
              ? "1 request"
              : `${visible.length} requests`}
        </output>
        <div className="ml-auto flex items-center gap-2">
          <Pick
            label="Session"
            value={chosen === undefined ? "" : String(chosen)}
            options={[
              ["", running ? "Now" : "Latest session"],
              ...(sessions ?? []).map(
                ({ id, started_at }) => [String(id), formatTimestamp(started_at)] as const,
              ),
            ]}
            onChange={(value) =>
              useHttp.setState({
                session: value === "" ? undefined : Number(value),
                selected: undefined,
                marked: NO_MARKS,
              })
            }
          />
          <button
            type="button"
            className="button"
            title={several ? "Exports what is selected" : "Exports the list"}
            disabled={visible.length === 0}
            onClick={save}
          >
            Export
          </button>
          {!live && session !== undefined && (
            <Tool
              label="Delete session"
              onClick={() => deleteSessions((sessions ?? []).filter(({ id }) => id === session))}
            >
              <Trash2 size={15} />
            </Tool>
          )}
        </div>
      </div>
      {running && (
        <p className="px-4 pb-2 text-secondary">
          {running.windows_proxy
            ? "Windows sends the traffic of most programs through "
            : "Enter this as HTTP and HTTPS proxy in a program: "}
          <button
            type="button"
            title="Copy"
            className="data text-primary hover:text-accent"
            onClick={() => copy(running.address, "proxy address")}
          >
            {running.address}
          </button>
          .{running.windows_proxy && " Stopping puts the old setting back."}
          {!decrypts && " HTTPS shows only host, time and size until you decrypt it."}
          {running.full && (
            <span className="text-medium">
              {" "}
              The session is full. New requests are not recorded.
            </span>
          )}
        </p>
      )}
      {configuring && (
        <Configuration
          key={JSON.stringify(settings)}
          status={status}
          busy={busy}
          onApply={(next) => {
            apply(next);
            setConfiguring(false);
          }}
        />
      )}
    </div>
  );
}

interface ToolProps {
  label: string;
  disabled?: boolean;
  on?: boolean;
  onClick: () => void;
  children: ReactNode;
}

function Tool({ label, disabled = false, on, onClick, children }: ToolProps) {
  return (
    <Hint text={label}>
      <button
        type="button"
        aria-label={label}
        aria-pressed={on}
        disabled={disabled}
        className={`icon-button size-7 disabled:opacity-40 ${on ? "text-accent" : ""}`}
        onClick={onClick}
      >
        {children}
      </button>
    </Hint>
  );
}

interface ConfigurationProps {
  status: HttpStatus;
  busy: boolean;
  onApply: (settings: HttpSettings) => void;
}

function Configuration({ status, busy, onApply }: ConfigurationProps) {
  const { settings, authority } = status;
  const [port, setPort] = useState(String(settings.port));
  const [windows, setWindows] = useState(settings.windows_proxy);
  const [hosts, setHosts] = useState(settings.decrypt_hosts.join(", "));
  return (
    <form
      aria-label="Capture settings"
      className="space-y-3 border-y border-border bg-panel px-4 py-3"
      onSubmit={(event) => {
        event.preventDefault();
        onApply({
          port: Number(port),
          windows_proxy: windows,
          decrypt_hosts: hosts.split(/[\s,]+/).filter(Boolean),
        });
      }}
    >
      <div>
        <label className="flex items-center gap-2">
          <input
            type="checkbox"
            className="accent-accent"
            checked={windows}
            onChange={() => setWindows(!windows)}
          />
          Set as Windows proxy while capturing
        </label>
        <p className="pl-6 text-secondary">
          Most programs then go through RustRaven by themselves. Your own setting comes back when
          you stop, close RustRaven, or it crashes.
        </p>
      </div>
      <div className="flex flex-wrap items-center gap-x-6 gap-y-2">
        <label className="flex items-center gap-2">
          Port
          <input
            className="field w-20"
            inputMode="numeric"
            value={port}
            onChange={(event) => setPort(event.target.value.replaceAll(/\D/g, "").slice(0, 5))}
          />
        </label>
        {authority && (
          <label className="flex min-w-0 flex-1 items-center gap-2 whitespace-nowrap">
            Decrypt HTTPS of
            <input
              className="field min-w-0 flex-1"
              placeholder="* for all, or example.com, -bank.example"
              spellCheck={false}
              value={hosts}
              onChange={(event) => setHosts(event.target.value)}
            />
          </label>
        )}
      </div>
      <Certificate authority={authority} />
      <button
        type="submit"
        className="button button-primary"
        disabled={busy || port === "" || Number(port) > 65_535}
      >
        Apply
      </button>
    </form>
  );
}
