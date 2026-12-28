import { Tooltip } from "radix-ui";
import { type MouseEvent, type ReactNode, useEffect } from "react";

import { useGlobalShortcuts } from "../commands/shortcuts";
import { Menu } from "../components/Menu";
import { TitleBar } from "../components/TitleBar";
import { useSystem } from "../stores/system";
import { startActivity } from "../stores/activity";
import { startWorkspaces } from "../stores/workspaces";
import { Workbench } from "./Workbench";

export function App() {
  const { status, settings, error, refresh } = useSystem();
  useGlobalShortcuts();

  useEffect(() => {
    void refresh();
    const onFocus = () => void refresh();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [refresh]);

  // Nothing else can be loaded before the backend has answered once.
  const ready = status !== undefined;
  useEffect(() => (ready ? startWorkspaces() : undefined), [ready]);
  useEffect(() => (ready ? startActivity() : undefined), [ready]);

  const theme = settings?.config.appearance.theme;
  useEffect(() => {
    if (theme) document.documentElement.dataset.theme = theme;
  }, [theme]);

  return (
    <Tooltip.Provider delayDuration={500}>
      <PageMenu>
        <div className="grid h-full grid-cols-[minmax(0,1fr)] grid-rows-[auto_minmax(0,1fr)]">
          <TitleBar />
          {ready ? (
            <Workbench />
          ) : (
            <main className="bg-editor">
              {error && <StartFailure code={error.code} message={error.message} />}
            </main>
          )}
        </div>
      </PageMenu>
    </Tooltip.Provider>
  );
}

function StartFailure({ code, message }: { code: string; message: string }) {
  const refresh = useSystem((state) => state.refresh);
  const startup = code === "startup";
  return (
    <section role="alert" className="max-w-2xl px-7 py-6">
      <h1 className="text-lg font-semibold">
        {startup ? "RustRaven could not start" : "The system status could not be read"}
      </h1>
      <p className="data mt-2 wrap-anywhere text-critical select-text">{message}</p>
      {startup ? (
        <p className="mt-4">Fix the cause above, then close and reopen RustRaven.</p>
      ) : (
        <button type="button" className="button mt-4" onClick={() => void refresh()}>
          Try again
        </button>
      )}
    </section>
  );
}

/**
 * Takes the place of the web view's own menu, whose actions such as Reload make no sense
 * here. Text fields keep it, because it can paste and correct spelling.
 */
function PageMenu({ children }: { children: ReactNode }) {
  const keepForFields = (event: MouseEvent) => {
    if ((event.target as Element).closest("input, textarea")) event.stopPropagation();
  };
  return (
    <Menu entries={() => []}>
      <div className="h-full">
        {/* oxlint-disable-next-line jsx-a11y/no-static-element-interactions -- only filters */}
        <div className="h-full" onContextMenu={keepForFields}>
          {children}
        </div>
      </div>
    </Menu>
  );
}
