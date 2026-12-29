import { clearMocks } from "@tauri-apps/api/mocks";
import { cleanup, configure } from "@testing-library/react";
import { afterEach, beforeEach } from "vitest";

import { httpSessions, httpStatus, useHttp } from "../../src/http/store";
import { captures, packetStatus, usePacketView } from "../../src/packets/store";
import { useAlertStore } from "../../src/stores/alerts";
import { useEditors } from "../../src/stores/editors";
import { useHardwareStore } from "../../src/stores/hardware";
import { useInvestigations } from "../../src/stores/investigations";
import { useNavigation } from "../../src/stores/navigation";
import { useNotifications } from "../../src/stores/notifications";
import { useOverlay } from "../../src/stores/overlay";
import { useProcessStore } from "../../src/stores/processes";
import { useProcessView } from "../../src/stores/processView";
import { useShell } from "../../src/stores/shell";
import { useSystem } from "../../src/stores/system";
import { useWorkspaces } from "../../src/stores/workspaces";

// The first test of a file also loads the editors, which takes longer on a busy computer.
configure({ asyncUtilTimeout: 3_000 });

// jsdom does no layout, so virtualized lists would see a height of zero and show nothing.
Object.defineProperties(Element.prototype, {
  clientHeight: { value: 600 },
  clientWidth: { value: 800 },
});
Element.prototype.scrollIntoView = () => undefined;
Element.prototype.scrollTo = () => undefined;
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

beforeEach(() => {
  captures.store.setState(captures.store.getInitialState(), true);
  packetStatus.store.setState(packetStatus.store.getInitialState(), true);
  usePacketView.setState(usePacketView.getInitialState(), true);
  httpSessions.store.setState(httpSessions.store.getInitialState(), true);
  httpStatus.store.setState(httpStatus.store.getInitialState(), true);
  useHttp.setState(useHttp.getInitialState(), true);
  useAlertStore.setState(useAlertStore.getInitialState(), true);
  useInvestigations.setState(useInvestigations.getInitialState(), true);
  useEditors.setState(useEditors.getInitialState(), true);
  useHardwareStore.setState(useHardwareStore.getInitialState(), true);
  useNavigation.setState(useNavigation.getInitialState(), true);
  useProcessView.setState(useProcessView.getInitialState(), true);
  useNotifications.setState(useNotifications.getInitialState(), true);
  useOverlay.setState(useOverlay.getInitialState(), true);
  useProcessStore.setState(useProcessStore.getInitialState(), true);
  useShell.setState(useShell.getInitialState(), true);
  useSystem.setState(useSystem.getInitialState(), true);
  useWorkspaces.setState(useWorkspaces.getInitialState(), true);
});

afterEach(() => {
  cleanup();
  clearMocks();
  delete document.documentElement.dataset.theme;
});
