import {
  ChartPie,
  ArrowLeftRight,
  Cable,
  AppWindow,
  FileText,
  FolderSearch,
  Layers,
  ListTree,
  type LucideIcon,
  Monitor,
  Network,
  ScrollText,
  Server,
  Settings,
  TriangleAlert,
  Zap,
} from "lucide-react";

import type { EditorInput } from "../layout/editors";

export const WorkspaceIcon = Layers;

/** The same thing has the same icon in the explorer, tabs, menus and pickers. */
export const EDITOR_ICON: Record<EditorInput["type"], LucideIcon> = {
  overview: Monitor,
  usage: ChartPie,
  processes: ListTree,
  process: AppWindow,
  file: FileText,
  settings: Settings,
  network: Network,
  services: Server,
  events: Zap,
  event: Zap,
  alerts: TriangleAlert,
  alert: TriangleAlert,
  rules: ScrollText,
  http: ArrowLeftRight,
  http_rules: ScrollText,
  packets: Cable,
  rule: ScrollText,
  investigation: FolderSearch,
};
