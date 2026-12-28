import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Minus, Square, X } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";

import { runCommand } from "../commands/commands";
import { useShortcut } from "../commands/shortcuts";
import { run } from "../stores/notifications";
import { flushWorkspace } from "../stores/workspaces";

export function TitleBar() {
  const shortcut = useShortcut("palette.open");
  return (
    <header
      data-tauri-drag-region
      className="grid h-9 grid-cols-[1fr_minmax(0,22rem)_1fr] items-center"
    >
      <span className="pointer-events-none pl-3.5 text-secondary">RustRaven</span>
      <button
        type="button"
        className="flex h-6 items-center justify-center gap-3 rounded-[3px] bg-hover text-secondary hover:bg-active hover:text-primary"
        onClick={() => runCommand("palette.open")}
      >
        Go to process or view
        {shortcut && <span className="opacity-80">{shortcut}</span>}
      </button>
      <WindowControls />
    </header>
  );
}

function WindowControls() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const update = () => run(async () => setMaximized(await getCurrentWindow().isMaximized()));
    update();
    window.addEventListener("resize", update);
    return () => window.removeEventListener("resize", update);
  }, []);

  const close = async () => {
    // A layout that cannot be saved must not keep the window open.
    await flushWorkspace().catch(() => undefined);
    await getCurrentWindow().close();
  };

  return (
    <div className="flex h-full justify-self-end">
      <Control label="Minimize" onClick={() => run(() => getCurrentWindow().minimize())}>
        <Minus size={14} />
      </Control>
      <Control
        label={maximized ? "Restore" : "Maximize"}
        onClick={() => run(() => getCurrentWindow().toggleMaximize())}
      >
        {maximized ? <Copy size={12} className="-scale-x-100" /> : <Square size={12} />}
      </Control>
      <Control label="Close" danger onClick={() => run(close)}>
        <X size={15} />
      </Control>
    </div>
  );
}

interface ControlProps {
  label: string;
  danger?: boolean;
  onClick: () => void;
  children: ReactNode;
}

function Control({ label, danger = false, onClick, children }: ControlProps) {
  return (
    <button
      type="button"
      aria-label={label}
      tabIndex={-1}
      className={`grid h-full w-11 place-items-center text-secondary ${
        danger ? "hover:bg-[#c42b1c] hover:text-white" : "hover:bg-active hover:text-primary"
      }`}
      onClick={onClick}
    >
      {children}
    </button>
  );
}
