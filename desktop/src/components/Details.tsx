import { Fragment, type ReactNode, useRef } from "react";

import { fileMenu } from "../menus/fileMenu";
import { useScrollMemory } from "../utils/scrollMemory";
import { Menu } from "./Menu";

/** The page frame of an editor that shows facts about one thing. */
export function Page({ id, children }: { id: string; children: ReactNode }) {
  const scroller = useRef<HTMLDivElement>(null);
  useScrollMemory(`page:${id}`, scroller);
  return (
    <div ref={scroller} className="h-full overflow-y-auto">
      <div className="max-w-3xl space-y-7 px-7 py-6">{children}</div>
    </div>
  );
}

export function Title({ children, detail }: { children: ReactNode; detail?: ReactNode }) {
  return (
    <header>
      <h1 className="text-lg leading-7 font-semibold select-text">{children}</h1>
      {detail && <p className="text-secondary select-text">{detail}</p>}
    </header>
  );
}

export function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section>
      <h2 className="mb-1 font-semibold">{title}</h2>
      {children}
    </section>
  );
}

export function Facts({ children }: { children: ReactNode }) {
  return <dl>{children}</dl>;
}

export function Fact({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div className="grid min-h-7 grid-cols-[var(--label-width,10rem)_1fr] items-baseline gap-4 py-1">
      <dt className="text-secondary">{name}</dt>
      <dd className="min-w-0 tabular-nums select-text">{children}</dd>
    </div>
  );
}

/**
 * A path with the actions for its file. Long ones wrap after a backslash, not in the
 * middle of a name.
 */
export function FilePath({ folder = false, children }: { folder?: boolean; children: string }) {
  const parts = children.split(/(?<=\\)/);
  return (
    <Menu entries={() => fileMenu(children, { folder })}>
      <span className="data wrap-anywhere">
        {parts.map((part, index) => (
          <Fragment key={parts.slice(0, index + 1).join("")}>
            {part}
            <wbr />
          </Fragment>
        ))}
      </span>
    </Menu>
  );
}
