import {
  AppWindow,
  Database,
  FileText,
  Globe,
  type LucideIcon,
  Network,
  Server,
  TriangleAlert,
  User,
  Zap,
} from "lucide-react";
import { useMemo, useState } from "react";

import type { EntityKind } from "../ipc/bindings/EntityKind";
import type { EntityRef } from "../ipc/bindings/EntityRef";
import type { GraphEdge } from "../ipc/bindings/GraphEdge";
import type { RelationKind } from "../ipc/bindings/RelationKind";
import type { Subgraph } from "../ipc/bindings/Subgraph";
import { entityMenu, openEntity } from "../menus/entityMenu";
import { Menu } from "./Menu";

const ROW = 34;
const NODE_WIDTH = 190;
const COLUMN = 290;

export const ENTITY_ICON: Record<EntityKind, LucideIcon> = {
  process: AppWindow,
  file: FileText,
  service: Server,
  address: Network,
  domain: Globe,
  registry_key: Database,
  user: User,
  event: Zap,
  alert: TriangleAlert,
};

const RELATION: Record<RelationKind, string> = {
  started: "started",
  runs_from: "runs from",
  loaded: "loaded",
  changed: "changed",
  connected_to: "connected to",
  resolved: "looked up",
  service_of: "is the service of",
  runs_as: "runs as",
  about: "is about",
};

const key = ({ kind, id }: EntityRef) => `${kind}:${id}`;

/** Entities in columns by their distance, so the same data always looks the same. */
export function Graph({ graph }: { graph: Subgraph }) {
  const [focus, setFocus] = useState<string>();
  const { places, width, height } = useMemo(() => layout(graph), [graph]);
  if (graph.nodes.length === 0) {
    return <p className="text-secondary">No relationships are known yet</p>;
  }
  const touches = (edge: GraphEdge) => key(edge.from) === focus || key(edge.to) === focus;
  const explained = graph.edges.filter((edge) => focus !== undefined && touches(edge));

  return (
    <div className="space-y-2">
      <div className="max-h-[28rem] overflow-auto rounded-[5px] border border-border">
        <div className="relative" style={{ width, height }}>
          <svg className="absolute inset-0" width={width} height={height} aria-hidden>
            {graph.edges.map((edge) => {
              const from = places.get(key(edge.from));
              const to = places.get(key(edge.to));
              if (!from || !to) return null;
              const active = touches(edge);
              return (
                <path
                  key={`${key(edge.from)} ${edge.kind} ${key(edge.to)}`}
                  d={curve(from, to)}
                  fill="none"
                  stroke={active ? "var(--accent)" : "var(--control-border)"}
                  strokeOpacity={active ? 1 : 0.5}
                  // Dashed lines are conclusions, solid ones were reported by Windows.
                  strokeDasharray={edge.provenance.basis === "inferred" ? "4 4" : undefined}
                />
              );
            })}
          </svg>
          {graph.nodes.map(({ entity }) => {
            const place = places.get(key(entity));
            const Icon = ENTITY_ICON[entity.kind];
            return (
              <Menu key={key(entity)} entries={() => entityMenu(entity)}>
                <button
                  type="button"
                  title={entity.label}
                  className={`absolute flex h-7 items-center gap-2 rounded-[3px] border bg-editor px-2 ${
                    focus === key(entity) ? "border-accent" : "border-border"
                  }`}
                  style={{ left: place?.x, top: place?.y, width: NODE_WIDTH }}
                  onClick={() => setFocus(key(entity))}
                  onDoubleClick={() => openEntity(entity)}
                >
                  <Icon size={14} className="flex-none text-secondary" />
                  <span className="truncate">{entity.label}</span>
                </button>
              </Menu>
            );
          })}
        </div>
      </div>
      {explained.length > 0 && (
        <ul>
          {explained.map((edge) => (
            <li key={`${key(edge.from)} ${edge.kind} ${key(edge.to)}`} className="py-0.5">
              {edge.from.label} <span className="text-secondary">{RELATION[edge.kind]}</span>{" "}
              {edge.to.label}
              <span className="text-secondary">
                {edge.count > 1 && `, ${edge.count} times`}
                {edge.provenance.basis === "inferred"
                  ? `. Concluded: ${edge.provenance.reason}`
                  : ". Reported by Windows"}
              </span>
            </li>
          ))}
        </ul>
      )}
      <p className="text-secondary">
        Select an entity to see how it is connected. Dashed lines are conclusions.
        {graph.truncated && " Only part of the graph is shown."}
      </p>
    </div>
  );
}

interface Place {
  x: number;
  y: number;
}

function layout({ nodes }: Subgraph) {
  const places = new Map<string, Place>();
  const filled: number[] = [];
  for (const { entity, distance } of nodes) {
    const row = filled[distance] ?? 0;
    filled[distance] = row + 1;
    places.set(key(entity), { x: 12 + distance * COLUMN, y: 12 + row * ROW });
  }
  return {
    places,
    width: 12 + filled.length * COLUMN - (COLUMN - NODE_WIDTH) + 12,
    height: 20 + Math.max(...filled.map((count) => count ?? 0), 0) * ROW,
  };
}

function curve(from: Place, to: Place): string {
  const [a, b] = from.x <= to.x ? [from, to] : [to, from];
  const [y1, y2] = [a.y + 14, b.y + 14];
  // Within a column the line bends out to the right and back.
  if (a.x === b.x) {
    const x = a.x + NODE_WIDTH;
    return `M${x} ${y1}C${x + 40} ${y1} ${x + 40} ${y2} ${x} ${y2}`;
  }
  const [x1, x2] = [a.x + NODE_WIDTH, b.x];
  const middle = (x1 + x2) / 2;
  return `M${x1} ${y1}C${middle} ${y1} ${middle} ${y2} ${x2} ${y2}`;
}
