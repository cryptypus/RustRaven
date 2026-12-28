import { type Filters, NO_FILTERS, useHttp } from "./store";

type Switch = "tunnels" | "images" | "styles" | "errors" | "hidden";
type Text = "host" | "without" | "process" | "slower";

const SWITCHES: [Switch, string][] = [
  ["errors", "Show only errors"],
  ["tunnels", "Leave out encrypted connections"],
  ["images", "Leave out images and fonts"],
  ["styles", "Leave out scripts and style sheets"],
  ["hidden", "Show what rules hide"],
];
const TEXTS: [Text, string, string][] = [
  ["host", "Only this host", "example.com"],
  ["without", "Leave out these hosts", "cdn.example.com, *.ads.example"],
  ["process", "Only this program", "chrome.exe"],
  ["slower", "Slower than, in ms", "500"],
];

/** Filters without having to know the filter language. They only affect the list. */
export function FilterPage() {
  const filters = useHttp((state) => state.filters);
  const change = (next: Partial<Filters>) => useHttp.setState({ filters: { ...filters, ...next } });
  return (
    <div className="h-full space-y-4 overflow-y-auto p-4">
      <div className="space-y-1.5">
        {SWITCHES.map(([id, title]) => (
          <label key={id} className="flex items-center gap-2">
            <input
              type="checkbox"
              className="accent-accent"
              checked={filters[id]}
              onChange={() => change({ [id]: !filters[id] })}
            />
            {title}
          </label>
        ))}
      </div>
      <div className="grid max-w-xl grid-cols-[max-content_1fr] items-center gap-x-4 gap-y-2">
        {TEXTS.map(([id, title, example]) => (
          <label key={id} className="contents">
            <span>{title}</span>
            <input
              className="field w-full"
              placeholder={example}
              spellCheck={false}
              value={filters[id]}
              onChange={(event) =>
                change({
                  [id]:
                    id === "slower" ? event.target.value.replaceAll(/\D/g, "") : event.target.value,
                })
              }
            />
          </label>
        ))}
      </div>
      <button
        type="button"
        className="button"
        disabled={filters === NO_FILTERS}
        onClick={() => useHttp.setState({ filters: NO_FILTERS })}
      >
        Reset
      </button>
      <p className="text-secondary">
        Everything is still recorded. To block or change requests, use rules.
      </p>
    </div>
  );
}
