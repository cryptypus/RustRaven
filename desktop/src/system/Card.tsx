import { ChevronDown, type LucideIcon } from "lucide-react";
import { createContext, type ReactNode, useContext, useEffect, useRef, useState } from "react";

import { Menu, type MenuEntry } from "../components/Menu";

/** Long enough that moving the pointer across the page opens nothing. */
const HOVER_MS = 200;

interface Reveal {
  open: boolean;
  /** Kept open by a click, after the pointer has left. */
  pinned: boolean;
  togglePinned: () => void;
}

const RevealContext = createContext<Reveal>({
  open: false,
  pinned: false,
  togglePinned: () => undefined,
});

interface CardProps {
  icon: LucideIcon;
  /** What kind of component this is. */
  kind: string;
  /** Which one it is, such as a model. */
  name: string;
  /** The most important live value. */
  value?: string | undefined;
  menu: MenuEntry[];
  /** The card holds a `MoreLines` that is shortened until the card opens. */
  expandable?: boolean;
  children?: ReactNode;
}

export function Card({
  icon: Icon,
  kind,
  name,
  value,
  menu,
  expandable = false,
  children,
}: CardProps) {
  const place = useRef<HTMLDivElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const [hovered, setHovered] = useState(false);
  const [pinned, setPinned] = useState(false);
  /** The space the closed card took, kept so that nothing around it moves. */
  const [height, setHeight] = useState<number>();
  const open = expandable && (hovered || pinned);

  useEffect(() => () => clearTimeout(timer.current), []);

  const measure = () => {
    if (!open) setHeight(place.current?.offsetHeight);
  };
  const enter = () => {
    timer.current = setTimeout(() => {
      measure();
      setHovered(true);
    }, HOVER_MS);
  };
  const leave = () => {
    clearTimeout(timer.current);
    setHovered(false);
  };
  const togglePinned = () => {
    measure();
    setPinned(!pinned);
  };

  return (
    <Menu entries={() => menu}>
      <div
        ref={place}
        className="relative min-w-0"
        style={open ? { height } : undefined}
        onPointerEnter={expandable ? enter : undefined}
        onPointerLeave={expandable ? leave : undefined}
      >
        <section
          aria-label={`${kind}: ${name}`}
          className={`flex flex-col gap-3 rounded-[5px] border p-4 ${
            open
              ? "absolute inset-x-0 top-0 z-10 min-h-full border-control bg-editor shadow-(--shadow)"
              : "h-full border-border"
          }`}
        >
          <header>
            <div className="flex items-center gap-2 text-secondary">
              <Icon size={16} strokeWidth={1.7} className="flex-none" />
              <span>{kind}</span>
            </div>
            <div className="mt-1.5 flex items-baseline justify-between gap-3">
              <h2 className="min-w-0 text-[15px] leading-5 font-semibold wrap-anywhere select-text">
                {name}
              </h2>
              {value && <span className="flex-none text-[15px] tabular-nums">{value}</span>}
            </div>
          </header>
          <RevealContext value={{ open, pinned, togglePinned }}>{children}</RevealContext>
        </section>
      </div>
    </Menu>
  );
}

/** The first lines, and the rest once the card is open. */
export function MoreLines({ lines, shown }: { lines: ReactNode[]; shown: number }) {
  const { open, pinned, togglePinned } = useContext(RevealContext);
  const more = lines.length - shown;
  if (more <= 0) return lines;
  return (
    <>
      {open ? lines : lines.slice(0, shown)}
      <button
        type="button"
        aria-expanded={open}
        className="ml-auto flex items-center gap-1 text-secondary hover:text-primary"
        onClick={togglePinned}
      >
        {open ? (pinned ? "Show less" : "Keep open") : `${more} more`}
        <ChevronDown size={13} className={open ? "rotate-180" : ""} />
      </button>
    </>
  );
}

/** Rows of a card. A value that is not available says so. */
export function Rows({ children }: { children: ReactNode }) {
  return <dl className="space-y-0.5">{children}</dl>;
}

interface RowProps {
  name: string;
  /** `null` when the computer does not provide it. */
  children: ReactNode;
}

export function Row({ name, children }: RowProps) {
  return (
    <div className="flex items-baseline justify-between gap-4">
      <dt className="flex-none text-secondary">{name}</dt>
      <dd className="min-w-0 text-right wrap-anywhere tabular-nums select-text">
        {children ?? <span className="text-secondary">Not available</span>}
      </dd>
    </div>
  );
}

interface MeterProps {
  label: string;
  /** From 0 to 1. */
  share: number;
  /** Space that is filled, as opposed to work being done. Marked when it runs low. */
  space?: boolean;
}

export function Meter({ label, share, space = false }: MeterProps) {
  const percent = Math.round(Math.min(1, Math.max(0, share)) * 100);
  const color = !space ? "bg-accent" : share > 0.9 ? "bg-high" : "bg-secondary";
  return (
    // oxlint-disable-next-line jsx-a11y/control-has-associated-label -- labelled by aria-label
    <div
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={percent}
      className="h-1 overflow-hidden rounded-[2px] bg-active"
    >
      <div className={`h-full ${color}`} style={{ width: `${percent}%` }} />
    </div>
  );
}
