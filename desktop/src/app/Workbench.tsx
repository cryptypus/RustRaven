import { ActivityBar } from "../components/ActivityBar";
import { BottomPanel } from "../components/BottomPanel";
import { EditorArea } from "../components/EditorArea";
import { Notifications } from "../components/Notifications";
import { Overlays } from "../components/Overlays";
import { Sidebar } from "../components/Sidebar";
import { StatusBar } from "../components/StatusBar";
import { useShell } from "../stores/shell";
import { useWorkspaces } from "../stores/workspaces";

export function Workbench() {
  const { sidebar, panel } = useShell((state) => state.layout);
  // Drawing the default layout before the saved one has loaded would make it jump.
  const loaded = useWorkspaces((state) => state.current !== undefined);
  return (
    <div className="grid min-h-0 grid-cols-[minmax(0,1fr)] grid-rows-[minmax(0,1fr)_auto]">
      <div className="flex min-h-0">
        <ActivityBar />
        {loaded && (
          <>
            {sidebar.visible && <Sidebar />}
            <div className="flex min-w-0 flex-1 flex-col">
              {!(panel.visible && panel.maximized) && <EditorArea />}
              {panel.visible && <BottomPanel />}
            </div>
          </>
        )}
      </div>
      <StatusBar />
      <Overlays />
      <Notifications />
    </div>
  );
}
