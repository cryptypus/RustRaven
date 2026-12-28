import { editorTitle } from "../editors/Editor";
import { request } from "../ipc/client";
import { activeTab } from "../layout/editors";
import { useEditors } from "./editors";
import { useNotifications } from "./notifications";
import { useOverlay } from "./overlay";
import { useShell } from "./shell";
import { useWorkspaces } from "./workspaces";

/** Shows what the user did in the live log of debug builds. */
export function report(name: string) {
  // Until then the saved layout is being restored, which nobody did.
  if (useWorkspaces.getState().current === undefined) return;
  // The log is only an aid for developers, so a failure must not reach the user.
  request("app.action", { name }).catch(() => undefined);
}

/** Reports what changes in the window. Returns a function that stops it. */
export function startActivity(): () => void {
  const stops = [
    useEditors.subscribe(({ layout }, previous) => {
      const [now, before] = [activeTab(layout), activeTab(previous.layout)];
      if (now && now.id !== before?.id) report(`Showed ${editorTitle(now.input)}`);
      const groups = Object.keys(layout.groups).length;
      const groupsBefore = Object.keys(previous.layout.groups).length;
      if (groups !== groupsBefore)
        report(groups > groupsBefore ? "Split editors" : "Joined editors");
    }),
    useShell.subscribe(({ layout: { sidebar, panel } }, { layout: before }) => {
      const views = (layout: typeof before) =>
        layout.sidebar.visible ? layout.sidebar.sections.map(({ view }) => view) : [];
      const [now, then] = [views({ ...before, sidebar }), views(before)];
      now.filter((view) => !then.includes(view)).forEach((view) => report(`Opened view ${view}`));
      then.filter((view) => !now.includes(view)).forEach((view) => report(`Closed view ${view}`));
      if (panel.visible !== before.panel.visible) {
        report(panel.visible ? `Opened panel ${panel.view}` : "Closed panel");
      } else if (panel.visible && panel.view !== before.panel.view) {
        report(`Opened panel ${panel.view}`);
      }
    }),
    useOverlay.subscribe(({ overlay }, previous) => {
      if (!overlay || overlay === previous.overlay) return;
      if (overlay.kind === "palette") report(overlay.text ? "Opened commands" : "Opened Go to");
      else if (overlay.kind !== "pick") report(`Asked: ${overlay.title}`);
    }),
    useNotifications.subscribe(({ items }, previous) => {
      items
        .filter((item) => !previous.items.includes(item))
        .forEach(({ kind, message }) => report(kind === "error" ? `Problem: ${message}` : message));
    }),
  ];
  return () => stops.forEach((stop) => stop());
}
