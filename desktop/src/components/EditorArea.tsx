import { Columns2, PanelRight, Pin, PinOff, Rows2, X } from "lucide-react";
import { type DragEvent, Fragment, type ReactNode, Suspense, useRef, useState } from "react";

import { runCommand } from "../commands/commands";
import { useShortcut } from "../commands/shortcuts";
import { Editor, editorTitle } from "../editors/Editor";
import {
  activate,
  closeTabs,
  type EditorLayout,
  focusGroup,
  type LayoutNode,
  moveTab,
  resizeSplit,
  type Side,
  splitGroup,
  splitWithTab,
  type Tab,
  togglePin,
} from "../layout/editors";
import { useEditors } from "../stores/editors";
import { Fault } from "./Fault";
import { EDITOR_ICON } from "./icons";
import { Menu, type MenuEntry } from "./Menu";
import { ProcessIcon } from "./ProgramIcon";
import { Sash } from "./Sash";

/** Smallest share of a split that one side can be dragged to. */
const MIN_SHARE = 0.1;

/** The tab being dragged. Drag events only expose their data when dropped. */
let dragged: { group: string; tab: string } | undefined;

const update = (change: (layout: EditorLayout) => EditorLayout) =>
  useEditors.getState().update(change);

export function EditorArea() {
  const root = useEditors((state) => state.layout.root);
  return (
    <main data-region="editor" className="flex min-h-0 min-w-0 flex-1 bg-editor">
      <Node node={root} path={[]} />
    </main>
  );
}

function Node({ node, path }: { node: LayoutNode; path: number[] }) {
  const container = useRef<HTMLDivElement>(null);
  if ("group" in node) return <GroupView id={node.group} />;

  const { direction, sizes } = node;
  const move = (index: number, delta: number) => {
    const box = container.current;
    if (!box) return;
    const share = delta / (direction === "row" ? box.clientWidth : box.clientHeight);
    // Read again, because several moves can happen before the next render.
    update((layout) => {
      const split = path.reduce<LayoutNode>(
        (current, child) => ("group" in current ? current : (current.children[child] ?? current)),
        layout.root,
      );
      if ("group" in split) return layout;
      const before = (split.sizes[index - 1] ?? 0) + share;
      const after = (split.sizes[index] ?? 0) - share;
      if (before < MIN_SHARE || after < MIN_SHARE) return layout;
      return resizeSplit(layout, path, split.sizes.with(index - 1, before).with(index, after));
    });
  };

  return (
    <div
      ref={container}
      className={`flex min-h-0 min-w-0 flex-1 ${direction === "row" ? "flex-row" : "flex-col"}`}
    >
      {node.children.map((child, index) => (
        <Fragment key={"group" in child ? child.group : `split-${index}`}>
          <div
            className={`relative flex min-h-0 min-w-0 ${
              index === 0
                ? ""
                : direction === "row"
                  ? "border-l border-border"
                  : "border-t border-border"
            }`}
            style={{ flex: `${sizes[index]} 1 0` }}
          >
            {index > 0 && (
              <Sash
                label="Resize editors"
                direction={direction}
                className={direction === "row" ? "-left-0.5" : "-top-0.5"}
                onMove={(delta) => move(index, delta)}
              />
            )}
            <Node node={child} path={[...path, index]} />
          </div>
        </Fragment>
      ))}
    </div>
  );
}

function GroupView({ id }: { id: string }) {
  const group = useEditors((state) => state.layout.groups[id]);
  const focused = useEditors((state) => state.layout.activeGroup === id);
  const active = group?.tabs.find((tab) => tab.id === group.active);
  if (!group) return null;
  return (
    <section
      aria-label="Editor group"
      className="flex min-h-0 min-w-0 flex-1 flex-col"
      onPointerDownCapture={() => update((layout) => focusGroup(layout, id))}
      onFocusCapture={() => update((layout) => focusGroup(layout, id))}
    >
      {group.tabs.length > 0 && (
        <Tabs group={id} tabs={group.tabs} active={group.active} focused={focused} />
      )}
      <DropArea group={id}>
        {active ? (
          <Suspense fallback={null}>
            <Fault key={active.id}>
              <Editor input={active.input} />
            </Fault>
          </Suspense>
        ) : (
          <NoEditor />
        )}
      </DropArea>
    </section>
  );
}

interface TabsProps {
  group: string;
  tabs: Tab[];
  active: string | null;
  focused: boolean;
}

function Tabs({ group, tabs, active, focused }: TabsProps) {
  /** Where a dragged tab would land, for the marker. */
  const [dropIndex, setDropIndex] = useState<number>();

  /** The position under the pointer: before the first tab whose middle is to its right. */
  const indexAt = (event: DragEvent) => {
    const boxes = Array.from(event.currentTarget.children, (tab) => tab.getBoundingClientRect());
    const index = boxes.findIndex((box) => event.clientX < box.left + box.width / 2);
    return index === -1 ? boxes.length : index;
  };
  const onDragOver = (event: DragEvent) => {
    if (!dragged) return;
    event.preventDefault();
    setDropIndex(indexAt(event));
  };
  const onDrop = (event: DragEvent) => {
    event.preventDefault();
    if (dragged) {
      const { group: from, tab } = dragged;
      const index = indexAt(event);
      update((layout) => moveTab(layout, from, tab, group, index));
    }
    setDropIndex(undefined);
  };

  return (
    <div
      role="tablist"
      aria-label="Editors"
      className="flex h-9 flex-none overflow-x-auto bg-sidebar [scrollbar-width:none]"
      onDragOver={onDragOver}
      onDragLeave={() => setDropIndex(undefined)}
      onDrop={onDrop}
      onWheel={(event) => event.currentTarget.scrollBy({ left: event.deltaY })}
    >
      {tabs.map((tab, index) => (
        <TabView
          key={tab.id}
          group={group}
          tab={tab}
          active={tab.id === active}
          focused={focused}
          marker={
            dropIndex === index
              ? "before"
              : dropIndex === tabs.length && index === tabs.length - 1
                ? "after"
                : undefined
          }
        />
      ))}
    </div>
  );
}

interface TabViewProps {
  group: string;
  tab: Tab;
  active: boolean;
  focused: boolean;
  /** Where a dragged tab would land. */
  marker: "before" | "after" | undefined;
}

function TabView({ group, tab, active, focused, marker }: TabViewProps) {
  const close = () => update((layout) => closeTabs(layout, group, ({ id }) => id === tab.id));
  const show = () => update((layout) => activate(layout, group, tab.id));
  const pin = () => update((layout) => togglePin(layout, group, tab.id));

  const entries = (): MenuEntry[] => [
    { label: "Close", icon: X, run: close, command: "editor.close" },
    {
      label: "Close others",
      icon: X,
      run: () =>
        update((layout) =>
          closeTabs(layout, group, (other) => other.id !== tab.id && !other.pinned),
        ),
    },
    {
      label: "Close to the right",
      icon: PanelRight,
      run: () =>
        update((layout) =>
          closeTabs(
            layout,
            group,
            (other, index) =>
              !other.pinned &&
              index > (layout.groups[group]?.tabs.findIndex(({ id }) => id === tab.id) ?? 0),
          ),
        ),
    },
    "separator",
    { label: tab.pinned ? "Unpin" : "Pin", icon: tab.pinned ? PinOff : Pin, run: pin },
    "separator",
    {
      label: "Split right",
      icon: Columns2,
      run: () => update((layout) => splitGroup(layout, group, "right", tab.input)),
    },
    {
      label: "Split down",
      icon: Rows2,
      run: () => update((layout) => splitGroup(layout, group, "bottom", tab.input)),
    },
  ];

  const title = editorTitle(tab.input);
  const Icon = EDITOR_ICON[tab.input.type];
  return (
    <Menu entries={entries}>
      <div
        role="tab"
        aria-selected={active}
        tabIndex={active ? 0 : -1}
        draggable
        className={`group relative flex max-w-52 flex-none items-center gap-1 pr-1.5 pl-3.5 ${
          active ? "bg-editor" : "text-secondary hover:text-primary"
        } ${active && !focused ? "text-secondary" : ""}`}
        onPointerDown={(event) => event.button === 0 && show()}
        onAuxClick={(event) => event.button === 1 && close()}
        onKeyDown={(event) => {
          if (event.key === "ArrowRight") runCommand("editor.next");
          else if (event.key === "ArrowLeft") runCommand("editor.previous");
          else if (event.key === "Enter" || event.key === " ") show();
        }}
        onDragStart={(event) => {
          dragged = { group, tab: tab.id };
          event.dataTransfer.effectAllowed = "move";
          event.dataTransfer.setData("text/plain", title);
        }}
        onDragEnd={() => (dragged = undefined)}
      >
        {marker && (
          <span
            className={`absolute inset-y-1.5 w-0.5 bg-accent ${marker === "before" ? "left-0" : "right-0"}`}
          />
        )}
        {tab.input.type === "process" ? (
          <ProcessIcon processKey={tab.input.key} />
        ) : (
          <Icon size={14} className="mr-0.5 flex-none opacity-75" />
        )}
        <span className="truncate">{title}</span>
        <button
          type="button"
          aria-label={tab.pinned ? `Unpin ${title}` : `Close ${title}`}
          tabIndex={-1}
          className={`icon-button size-5 ${
            active || tab.pinned ? "" : "opacity-0 group-hover:opacity-100"
          }`}
          onPointerDown={(event) => event.stopPropagation()}
          onClick={tab.pinned ? pin : close}
        >
          {tab.pinned ? <Pin size={12} /> : <X size={14} />}
        </button>
      </div>
    </Menu>
  );
}

type DropTarget = Side | "center";

/** Dropping a tab near an edge splits the group there; the middle moves it here. */
function DropArea({ group, children }: { group: string; children: ReactNode }) {
  const [target, setTarget] = useState<DropTarget>();
  const onDragOver = (event: DragEvent) => {
    if (!dragged) return;
    event.preventDefault();
    setTarget(dropTarget(event));
  };
  const onDrop = (event: DragEvent) => {
    event.preventDefault();
    if (dragged) {
      const { group: from, tab } = dragged;
      const side = dropTarget(event);
      update((layout) =>
        side === "center"
          ? moveTab(layout, from, tab, group, Infinity)
          : splitWithTab(layout, from, tab, group, side),
      );
    }
    setTarget(undefined);
  };
  return (
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-element-interactions -- a drop target
    <div
      role="tabpanel"
      className="relative min-h-0 flex-1"
      onDragOver={onDragOver}
      onDragLeave={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as globalThis.Node | null)) {
          setTarget(undefined);
        }
      }}
      onDrop={onDrop}
    >
      {children}
      {target && (
        <div className={`pointer-events-none absolute bg-accent/15 ${DROP_AREA[target]}`} />
      )}
    </div>
  );
}

const DROP_AREA: Record<DropTarget, string> = {
  center: "inset-0",
  left: "inset-y-0 left-0 w-1/2",
  right: "inset-y-0 right-0 w-1/2",
  top: "inset-x-0 top-0 h-1/2",
  bottom: "inset-x-0 bottom-0 h-1/2",
};

function dropTarget(event: DragEvent): DropTarget {
  const box = event.currentTarget.getBoundingClientRect();
  const x = (event.clientX - box.left) / box.width;
  const y = (event.clientY - box.top) / box.height;
  const edges: [Side, number][] = [
    ["left", x],
    ["right", 1 - x],
    ["top", y],
    ["bottom", 1 - y],
  ];
  const [side, distance] = edges.reduce((a, b) => (b[1] < a[1] ? b : a));
  return distance < 0.25 ? side : "center";
}

function NoEditor() {
  return (
    <div className="grid h-full place-content-center">
      <dl className="grid grid-cols-[auto_auto] gap-x-6 gap-y-2 text-secondary">
        <Suggestion command="palette.open" text="Go to process or view" />
        <Suggestion command="palette.commands" text="All commands" />
        <Suggestion command="view.search" text="Search" />
      </dl>
    </div>
  );
}

function Suggestion({ command, text }: { command: string; text: string }) {
  const shortcut = useShortcut(command);
  return (
    <>
      <dt>
        <button type="button" className="hover:text-primary" onClick={() => runCommand(command)}>
          {text}
        </button>
      </dt>
      <dd>{shortcut}</dd>
    </>
  );
}
