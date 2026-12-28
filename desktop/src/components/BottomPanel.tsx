import { ChevronDown, ChevronUp, X } from "lucide-react";
import { type KeyboardEvent, useState } from "react";

import { runCommand } from "../commands/commands";
import { PANELS, type PanelId } from "../layout/shell";
import { Output } from "../panels/Output";
import { Problems } from "../panels/Problems";
import { Terminal } from "../panels/Terminal";
import { useShell } from "../stores/shell";
import { useSystem } from "../stores/system";
import { Hint } from "./Hint";
import { Sash } from "./Sash";

const TITLES: Record<PanelId, string> = {
  terminal: "Terminal",
  output: "Output",
  problems: "Problems",
};

export function BottomPanel() {
  const { layout, showPanel, resizePanel, togglePanelMaximized } = useShell();
  const { view, height, maximized } = layout.panel;
  /** Where the visible panel puts its own controls. */
  const [tools, setTools] = useState<HTMLElement | null>(null);
  const problems = useSystem((state) => state.status?.problems.length ?? 0);

  const onKeyDown = (event: KeyboardEvent) => {
    const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    const next = PANELS[(PANELS.indexOf(view) + step + PANELS.length) % PANELS.length];
    if (step === 0 || !next) return;
    showPanel(next);
    document.getElementById(`panel-tab-${next}`)?.focus();
  };

  return (
    <section
      aria-label="Panel"
      data-region="panel"
      className={`relative flex min-h-0 flex-col border-t border-border bg-editor ${maximized ? "flex-1" : "flex-none"}`}
      style={maximized ? undefined : { height, maxHeight: "75%" }}
    >
      {!maximized && (
        <Sash
          label="Resize panel"
          direction="column"
          className="-top-0.5"
          onMove={(delta) => resizePanel(useShell.getState().layout.panel.height - delta)}
        />
      )}
      <div className="flex h-9 flex-none items-center gap-5 pr-2 pl-4">
        <div role="tablist" aria-label="Panels" className="flex h-full gap-5" onKeyDown={onKeyDown}>
          {PANELS.map((panel) => (
            <button
              key={panel}
              id={`panel-tab-${panel}`}
              type="button"
              role="tab"
              aria-selected={panel === view}
              tabIndex={panel === view ? 0 : -1}
              className={panel === view ? "" : "text-secondary hover:text-primary"}
              onClick={() => showPanel(panel)}
            >
              {TITLES[panel]}
              {panel === "problems" && problems > 0 && (
                <span className="ml-1.5 text-critical">{problems}</span>
              )}
            </button>
          ))}
        </div>
        <div ref={setTools} className="ml-auto flex items-center gap-2" />
        <div className="flex">
          <Hint text={maximized ? "Restore panel" : "Maximize panel"} side="top">
            <button
              type="button"
              aria-label={maximized ? "Restore panel" : "Maximize panel"}
              className="icon-button"
              onClick={togglePanelMaximized}
            >
              {maximized ? <ChevronDown size={16} /> : <ChevronUp size={16} />}
            </button>
          </Hint>
          <Hint text="Hide panel" command="view.panel" side="top">
            <button
              type="button"
              aria-label="Hide panel"
              className="icon-button"
              onClick={() => runCommand("view.panel")}
            >
              <X size={15} />
            </button>
          </Hint>
        </div>
      </div>
      <div role="tabpanel" aria-label={TITLES[view]} className="flex min-h-0 flex-1 flex-col">
        {view === "terminal" && <Terminal />}
        {view === "output" && <Output tools={tools} />}
        {view === "problems" && <Problems />}
      </div>
    </section>
  );
}
