import {
  Activity,
  ArrowLeftRight,
  Eye,
  EyeOff,
  Files,
  FolderSearch,
  Layers,
  type LucideIcon,
  Search,
  Settings,
} from "lucide-react";
import { useState } from "react";

import { runCommand } from "../commands/commands";
import { VIEWS, type ViewId } from "../layout/shell";
import { httpStatus } from "../http/store";
import { useAlerts } from "../stores/alerts";
import { useShell } from "../stores/shell";
import { Hint } from "./Hint";
import { Menu, type MenuEntry } from "./Menu";

export const VIEW_INFO: Record<ViewId, { title: string; icon: LucideIcon }> = {
  explorer: { title: "Explorer", icon: Files },
  monitoring: { title: "Monitoring", icon: Activity },
  http: { title: "HTTP inspector", icon: ArrowLeftRight },
  investigations: { title: "Investigations", icon: FolderSearch },
  workspaces: { title: "Workspaces", icon: Layers },
  search: { title: "Search", icon: Search },
};

export function ActivityBar() {
  const { layout, showView, closeView, moveView, toggleViewHidden } = useShell();
  const { sidebar, activity } = layout;
  const { data: alerts } = useAlerts();
  const newAlerts = (alerts ?? []).filter(({ status }) => status === "new").length;
  const capturing = httpStatus.use().data?.running != null;
  const [dragged, setDragged] = useState<ViewId>();

  const entries = (): MenuEntry[] =>
    VIEWS.map((view) => {
      const hidden = activity.hidden.includes(view);
      return {
        label: `${hidden ? "Show" : "Hide"} ${VIEW_INFO[view].title}`,
        icon: hidden ? Eye : EyeOff,
        run: () => toggleViewHidden(view),
      };
    });

  return (
    <Menu entries={entries}>
      <nav
        aria-label="Views"
        data-region="activity"
        className="flex w-11 flex-col items-center gap-1 py-1"
      >
        {activity.order
          .filter((view) => !activity.hidden.includes(view))
          .map((view) => {
            const active =
              sidebar.visible && sidebar.sections.some((section) => section.view === view);
            const { title, icon: Icon } = VIEW_INFO[view];
            return (
              <Hint key={view} text={title} command={`view.${view}`} side="right">
                <button
                  type="button"
                  aria-label={title}
                  aria-pressed={active}
                  draggable
                  className={`relative grid size-9 place-items-center rounded-[3px] ${
                    active ? "text-accent" : "text-secondary hover:text-primary"
                  } ${dragged === view ? "opacity-40" : ""}`}
                  onClick={() => (active ? closeView(view) : showView(view))}
                  onDragStart={() => setDragged(view)}
                  onDragEnd={() => setDragged(undefined)}
                  onDragOver={(event) => dragged && event.preventDefault()}
                  onDrop={() => dragged && moveView(dragged, view)}
                >
                  <Icon size={20} strokeWidth={1.6} />
                  {view === "http" && capturing && (
                    <span
                      aria-hidden
                      className="absolute right-1 bottom-1 size-2 rounded-full bg-accent"
                    />
                  )}
                  {view === "monitoring" && newAlerts > 0 && (
                    <span
                      aria-hidden
                      className="absolute right-0 bottom-0 rounded-[3px] bg-high px-1 text-[10px] leading-3.5 font-semibold text-black"
                    >
                      {newAlerts > 99 ? "99+" : newAlerts}
                    </span>
                  )}
                </button>
              </Hint>
            );
          })}
        <Hint text="Settings" command="open.settings" side="right">
          <button
            type="button"
            aria-label="Settings"
            className="mt-auto grid size-9 place-items-center rounded-[3px] text-secondary hover:text-primary"
            onClick={() => runCommand("open.settings")}
          >
            <Settings size={20} strokeWidth={1.6} />
          </button>
        </Hint>
      </nav>
    </Menu>
  );
}
