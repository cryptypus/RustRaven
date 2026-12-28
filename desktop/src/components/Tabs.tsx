import type { ReactNode } from "react";

interface TabsProps<T extends string> {
  label: string;
  tabs: readonly (readonly [id: T, title: string])[];
  active: T;
  onChange: (tab: T) => void;
  /** Beside the tabs, at the right. */
  children?: ReactNode;
}

/** Switches between ways to look at the same thing. */
export function Tabs<T extends string>({ label, tabs, active, onChange, children }: TabsProps<T>) {
  return (
    <div className="flex h-8 flex-none items-center gap-1 px-2">
      <div role="tablist" aria-label={label} className="flex min-w-0 gap-0.5 overflow-x-auto">
        {tabs.map(([id, title]) => (
          <button
            key={id}
            type="button"
            role="tab"
            aria-selected={id === active}
            className={`h-6 rounded-[3px] px-2 whitespace-nowrap ${
              id === active ? "bg-active" : "text-secondary hover:text-primary"
            }`}
            onClick={() => onChange(id)}
          >
            {title}
          </button>
        ))}
      </div>
      {children && <div className="ml-auto flex flex-none items-center gap-1">{children}</div>}
    </div>
  );
}
