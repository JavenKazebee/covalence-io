import { readonly, ref } from "vue";

export const tabs = [
  "connections",
  "custom-connections",
  "state",
  "actions",
  "surfaces",
  "variables",
  "transforms",
  "flows",
  "journal",
] as const;
export type Tab = (typeof tabs)[number];

export interface Route {
  tab: Tab;
  /** `#/connections/<alias>`: the connection whose traffic is open. */
  conn?: string;
  /** `#/state/vh.outputs`: the state path to show. */
  path?: string;
  /** `#/journal/42`: the journal entry whose `why` chain is open. */
  seq?: number;
  /** `#/flows/<id>`: the flow being edited, or `new`. */
  flow?: string;
  /** `#/surfaces/<id>`: the surface whose deck is open. */
  surface?: string;
  /** `#/surfaces/components/<id>`: the component being edited. */
  component?: string;
  /** `#/surfaces/components/<id>/k3`: the control selected on it. */
  control?: string;
  /** `#/variables/<id>`: the variable being edited, or `new`. */
  variable?: string;
  /** `#/custom-connections/<id>`: the custom connection being edited, or `new`. */
  customConnection?: string;
  /** `#/transforms/<id>`: the transform being edited, or `new`. */
  transform?: string;
}

/**
 * Screens live in the hash (`#/state`), so UI routes never shadow the HTTP API
 * at `/state`, `/journal` and so on, and the server's SPA fallback stays simple.
 */
export function parseHash(hash: string): Route {
  const body = hash.replace(/^#\/?/, "");
  const slash = body.indexOf("/");
  const head = slash === -1 ? body : body.slice(0, slash);
  const rest = slash === -1 ? "" : safeDecode(body.slice(slash + 1));
  const tab = tabs.find((t) => t === head) ?? "connections";
  if (tab === "connections" && rest !== "") return { tab, conn: rest };
  if (tab === "state" && rest !== "") return { tab, path: rest };
  if (tab === "journal" && /^[1-9]\d*$/.test(rest)) return { tab, seq: Number(rest) };
  if (tab === "flows" && rest !== "") return { tab, flow: rest };
  if (tab === "variables" && rest !== "") return { tab, variable: rest };
  if (tab === "custom-connections" && rest !== "") return { tab, customConnection: rest };
  if (tab === "transforms" && rest !== "") return { tab, transform: rest };
  if (tab === "surfaces" && rest !== "") {
    // Surface IDs are ULIDs, so never `components`.
    const [first, component, control] = rest.split("/");
    if (first !== "components") return { tab, surface: rest };
    if (component) return control ? { tab, component, control } : { tab, component };
  }
  return { tab };
}

function safeDecode(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

export function hrefOf(route: Route): string {
  if (route.tab === "connections" && route.conn) return `#/connections/${encodeURIComponent(route.conn)}`;
  if (route.tab === "state" && route.path) return `#/state/${encodeURIComponent(route.path)}`;
  if (route.tab === "journal" && route.seq !== undefined) return `#/journal/${route.seq}`;
  if (route.tab === "flows" && route.flow) return `#/flows/${encodeURIComponent(route.flow)}`;
  if (route.tab === "variables" && route.variable) return `#/variables/${encodeURIComponent(route.variable)}`;
  if (route.tab === "custom-connections" && route.customConnection) return `#/custom-connections/${encodeURIComponent(route.customConnection)}`;
  if (route.tab === "transforms" && route.transform) return `#/transforms/${encodeURIComponent(route.transform)}`;
  if (route.tab === "surfaces" && route.component) {
    const component = `#/surfaces/components/${encodeURIComponent(route.component)}`;
    return route.control ? `${component}/${encodeURIComponent(route.control)}` : component;
  }
  if (route.tab === "surfaces" && route.surface) return `#/surfaces/${encodeURIComponent(route.surface)}`;
  return `#/${route.tab}`;
}

const current = ref<Route>(parseHash(location.hash));
addEventListener("hashchange", () => (current.value = parseHash(location.hash)));

export function useRoute() {
  return readonly(current);
}

export function navigate(route: Route) {
  location.hash = hrefOf(route);
}
