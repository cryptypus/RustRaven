import { lazy } from "react";

import type { EditorInput } from "../layout/editors";
import { fileName } from "../menus/fileMenu";

const OverviewEditor = lazy(() => import("../system/OverviewEditor"));
const ProcessesEditor = lazy(() => import("../processes/ProcessesEditor"));
const ProcessEditor = lazy(() => import("../processes/ProcessEditor"));
const FileEditor = lazy(() => import("./FileEditor"));
const NetworkEditor = lazy(() => import("../network/NetworkEditor"));
const ServicesEditor = lazy(() => import("../services/ServicesEditor"));
const EventsEditor = lazy(() => import("../events/EventsEditor"));
const EventEditor = lazy(() => import("../events/EventEditor"));
const AlertsEditor = lazy(() => import("../alerts/AlertsEditor"));
const AlertEditor = lazy(() => import("../alerts/AlertEditor"));
const RulesEditor = lazy(() => import("../rules/RulesEditor"));
const RuleEditor = lazy(() => import("../rules/RuleEditor"));
const InvestigationEditor = lazy(() => import("../investigations/InvestigationEditor"));
const HttpEditor = lazy(() => import("../http/HttpEditor"));
const HttpRulesEditor = lazy(() => import("../http/HttpRulesEditor"));
const PacketsEditor = lazy(() => import("../packets/PacketsEditor"));
const UsageEditor = lazy(() => import("../usage/UsageEditor"));
const SettingsEditor = lazy(() => import("../settings/SettingsEditor"));

export function editorTitle(input: EditorInput): string {
  switch (input.type) {
    case "usage":
      return "Usage";
    case "overview":
      return "Overview";
    case "processes":
      return "Processes";
    case "settings":
      return "Settings";
    case "network":
      return "Network";
    case "services":
      return "Services";
    case "events":
      return "Events";
    case "event":
      return `Event ${input.id}`;
    case "alerts":
      return "Alerts";
    case "rules":
      return "Rules";
    case "http":
      return "HTTP capture";
    case "http_rules":
      return "HTTP rules";
    case "packets":
      return "Packet capture";
    case "rule":
      return input.id ?? "New rule";
    case "process":
    case "alert":
    case "investigation":
      return input.name;
    case "file":
      return fileName(input.path);
  }
}

export function Editor({ input }: { input: EditorInput }) {
  switch (input.type) {
    case "usage":
      return <UsageEditor />;
    case "overview":
      return <OverviewEditor />;
    case "processes":
      return <ProcessesEditor />;
    case "settings":
      return <SettingsEditor />;
    case "process":
      return <ProcessEditor processKey={input.key} name={input.name} />;
    case "file":
      return <FileEditor path={input.path} />;
    case "network":
      return <NetworkEditor />;
    case "services":
      return <ServicesEditor />;
    case "events":
      return <EventsEditor />;
    case "event":
      return <EventEditor id={input.id} />;
    case "alerts":
      return <AlertsEditor />;
    case "alert":
      return <AlertEditor id={input.id} />;
    case "rules":
      return <RulesEditor />;
    case "http":
      return <HttpEditor />;
    case "http_rules":
      return <HttpRulesEditor />;
    case "packets":
      return <PacketsEditor />;
    case "rule":
      return <RuleEditor id={input.id} />;
    case "investigation":
      return <InvestigationEditor id={input.id} />;
  }
}
