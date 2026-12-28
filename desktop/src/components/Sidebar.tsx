import { ChevronRight, X } from "lucide-react";
import { type DragEvent, type KeyboardEvent, useRef, useState } from "react";

import { type Section, SECTION_HEADER, type ViewId } from "../layout/shell";
import { useShell } from "../stores/shell";
import { ExplorerView } from "../views/ExplorerView";
import { HttpView } from "../views/HttpView";
import { SearchView } from "../views/SearchView";
import { VIEW_INFO } from "./ActivityBar";
import { Sash } from "./Sash";

/** The view being dragged. Drag events only expose their data when dropped. */
let dragged: ViewId | undefined;

/** The open views, one below the other. */
export function Sidebar() {
  const { layout, resizeSidebar, resizeSections } = useShell();
  const { width, sections } = layout.sidebar;
  const container = useRef<HTMLDivElement>(null);

  const resize = (view: ViewId, delta: number) => {
    const height = container.current?.clientHeight ?? 0;
    // Only what the headers leave over is shared between the views.
    const shared = height - sections.length * SECTION_HEADER;
    if (shared > 0) resizeSections(view, delta / shared);
  };

  return (
    <aside
      aria-label="Sidebar"
      data-region="sidebar"
      className="relative flex flex-none flex-col bg-sidebar"
      style={{ width }}
    >
      <div ref={container} className="flex min-h-0 flex-1 flex-col">
        {sections.map((section, index) => (
          <SectionView
            key={section.view}
            section={section}
            resizable={!section.collapsed && sections.slice(0, index).some((s) => !s.collapsed)}
            index={index}
            onResize={(delta) => resize(section.view, delta)}
          />
        ))}
      </div>
      <Sash
        label="Resize sidebar"
        direction="row"
        className="-right-0.5"
        onMove={(delta) => resizeSidebar(useShell.getState().layout.sidebar.width + delta)}
      />
    </aside>
  );
}

interface SectionViewProps {
  section: Section;
  resizable: boolean;
  index: number;
  onResize: (delta: number) => void;
}

function SectionView({ section, resizable, index, onResize }: SectionViewProps) {
  const { view, size, collapsed } = section;
  const { toggleSection, closeView, moveSection } = useShell();
  const { title } = VIEW_INFO[view];
  /** Which edge a dragged view would land at. */
  const [edge, setEdge] = useState<"top" | "bottom">();

  const edgeAt = (event: DragEvent) => {
    const box = event.currentTarget.getBoundingClientRect();
    return event.clientY < box.top + box.height / 2 ? "top" : "bottom";
  };
  const onDragOver = (event: DragEvent) => {
    if (!dragged) return;
    event.preventDefault();
    setEdge(edgeAt(event));
  };
  const onDrop = (event: DragEvent) => {
    event.preventDefault();
    if (dragged) moveSection(dragged, edgeAt(event) === "top" ? index : index + 1);
    setEdge(undefined);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (!event.altKey || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
    event.preventDefault();
    moveSection(view, event.key === "ArrowUp" ? index - 1 : index + 2);
  };

  return (
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-element-interactions -- a drop target
    <section
      aria-label={title}
      data-view={view}
      className={`group/section relative flex min-h-0 flex-col ${index === 0 ? "" : "border-t border-border"}`}
      style={collapsed ? { flex: "none" } : { flex: `${size} 1 0` }}
      onDragOver={onDragOver}
      onDragLeave={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setEdge(undefined);
      }}
      onDrop={onDrop}
    >
      {edge && (
        <span
          className={`pointer-events-none absolute inset-x-0 z-10 h-0.5 bg-accent ${edge === "top" ? "top-0" : "bottom-0"}`}
        />
      )}
      {resizable && (
        <Sash label={`Resize ${title}`} direction="column" className="-top-0.5" onMove={onResize} />
      )}
      <header className="flex flex-none items-center pr-1.5" style={{ height: SECTION_HEADER }}>
        <button
          type="button"
          aria-expanded={!collapsed}
          draggable
          onDragStart={(event) => {
            dragged = view;
            event.dataTransfer.effectAllowed = "move";
            event.dataTransfer.setData("text/plain", title);
          }}
          onDragEnd={() => (dragged = undefined)}
          onKeyDown={onKeyDown}
          className="flex h-full min-w-0 flex-1 items-center gap-1.5 pl-2 text-secondary hover:text-primary"
          onClick={() => toggleSection(view)}
        >
          <ChevronRight size={14} className={`flex-none ${collapsed ? "" : "rotate-90"}`} />
          <span className="truncate">{title}</span>
        </button>
        <button
          type="button"
          aria-label={`Close ${title}`}
          className="icon-button size-5 opacity-0 group-hover/section:opacity-100 focus-visible:opacity-100"
          onClick={() => closeView(view)}
        >
          <X size={14} />
        </button>
      </header>
      {!collapsed && <Content view={view} />}
    </section>
  );
}

function Content({ view }: { view: ViewId }) {
  switch (view) {
    case "search":
      return <SearchView />;
    case "http":
      return <HttpView />;
    default:
      return <ExplorerView view={view} />;
  }
}
