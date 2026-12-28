import type { LogLevel } from "../ipc/bindings/LogLevel";
import type { Theme } from "../ipc/bindings/Theme";
import { useSystem } from "../stores/system";
import { Choice, SaveError } from "./Choice";
import { useSave } from "./useSave";

const THEMES: Record<Theme, string> = {
  dark: "Dark",
  light: "Light",
  "high-contrast-dark": "High contrast dark",
  "high-contrast-light": "High contrast light",
};

const LOG_LEVELS: Record<LogLevel, string> = {
  error: "Errors",
  warn: "Warnings",
  info: "Information",
  debug: "Debug",
  trace: "Trace",
};

export function GeneralSettings() {
  const settings = useSystem((state) => state.settings);
  const { apply, error } = useSave();
  if (!settings) return null;
  const { config, problem } = settings;
  const locked = problem !== null;
  return (
    <>
      <div>
        <Choice
          label="Theme"
          value={config.appearance.theme}
          options={Object.entries(THEMES)}
          disabled={locked}
          onChange={(theme) =>
            void apply((current) => ({ ...current, appearance: { theme: theme as Theme } }))
          }
        />
        <Choice
          label="Log detail"
          value={config.logging.level}
          options={Object.entries(LOG_LEVELS)}
          disabled={locked}
          onChange={(level) =>
            void apply((current) => ({ ...current, logging: { level: level as LogLevel } }))
          }
        />
      </div>
      <SaveError error={error} />
    </>
  );
}
