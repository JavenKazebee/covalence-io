// The HTTP API, as listed in crates/covalence-server/src/lib.rs.

import type { ControlBinding, Preview } from "./bindings/model";
import type { AnyFlow, Evaluated, FireResult, Flow, Problem, RunInfo, Saved } from "./flows/model";
import type { HostStatus, JournalEntry } from "./live/protocol";
import type { Component, ComponentProblem, ControlDef, SavedComponent, SavedSurface, Surface } from "./surfaces/model";
import type { CellProblem, SavedVariable, Variable } from "./variables/model";
import type { CustomConnection, SavedCustomConnection } from "./custom-connections/model";
import type { BenchResult, BenchStep, ProjectTransform } from "./transforms/model";
import type { Json } from "./sources/model";

/** A JSON Schema, as plugin manifests write them. Only what the forms read is typed. */
export interface JsonSchema {
  type?: "object" | "string" | "integer" | "number" | "boolean" | "array";
  title?: string;
  description?: string;
  default?: unknown;
  enum?: unknown[];
  minimum?: number;
  maximum?: number;
  minLength?: number;
  format?: string;
  properties?: Record<string, JsonSchema>;
  required?: string[];
  /** Choices taken from one of the connection's state collections, e.g. `{from: "inputs"}`. */
  "x-choices"?: { from: string };
}

export interface ManifestAction {
  id: string;
  name: string;
  description?: string;
  params: JsonSchema;
}

/** A state collection in the manifest: items keyed by `key`, labelled by `label`. */
export interface ManifestCollection {
  collection: { key: string; label?: string };
  item: Record<string, JsonSchema>;
}

export interface ManifestEvent {
  id: string;
  name: string;
  payload: JsonSchema;
}

export interface Manifest {
  id: string;
  name: string;
  version: string;
  config: { version: number; schema: JsonSchema };
  actions: ManifestAction[];
  events?: ManifestEvent[];
  state: Record<string, JsonSchema | ManifestCollection>;
}

export interface Plugin {
  id: string;
  version: string;
  bundle: string;
  /** Null until the plugin host has loaded the plugin. */
  manifest: Manifest | null;
  /** `core`, which the server serves itself. */
  builtIn?: boolean;
}

export type ConnMode = "live" | "simulate";

export interface Connection {
  id: string;
  plugin: string;
  version: string;
  alias: string;
  config: Record<string, unknown>;
  mode: ConnMode;
  /** Absent on `core`, which is built in. */
  permissions?: Record<string, unknown>;
  /** `core` (core actions §1): always there, can't be edited or deleted. */
  builtIn?: boolean;
  /** Its plugin opens its own sockets, so its traffic can't be inspected. */
  directNetwork?: boolean;
  /** A custom connection instance's template (composition spec §6). */
  template?: string;
  /** One item of a `forEach` custom connection (composition spec §6.4). */
  item?: { instance: string; key: unknown };
}

export interface NewConnection {
  plugin: string;
  alias: string;
  config: Record<string, unknown>;
  mode: ConnMode;
}

export interface ActionOutcome {
  call: string;
  /** Seq of the `action.requested` entry. */
  requested: number;
  verdict: "dispatched" | { suppressed: string };
  /** Seq of the `action.result` entry, once there is one. */
  resultSeq: number | null;
  ok?: boolean;
  result?: unknown;
  error?: { code: string; message: string };
}

/** A device the core found (plugin protocol §7.1), as `GET /devices` lists it. */
export interface DeviceEntry {
  id: string;
  kind: "hid" | "serial" | "midi";
  vendorId?: number;
  productId?: number;
  serial?: string;
  manufacturer?: string;
  product?: string;
  path: string;
  /** The connection that holds it. */
  heldBy?: string;
  handle?: {
    handle: string;
    state: "open" | "closed" | "reconnecting" | "error";
    error?: { code: string; message: string; hint?: string } | null;
    attached: boolean;
  };
  offer?: { kind: "offer"; plugins: string[] } | { kind: "autoCreate"; plugin: string };
}

export interface DeviceList {
  /** Whether this server looks for devices at all. */
  available: boolean;
  devices: DeviceEntry[];
  scanError?: { code: string; message: string; hint?: string };
}

/** One traffic entry (plugin protocol spec §13.6): the first 512 bytes in hex, or a note on the handle's state. */
export interface TrafficEntry {
  /** Milliseconds since the epoch. */
  ts: number;
  dir: "in" | "out" | "state";
  hex?: string;
  /** The whole message's length, which can be more than `hex` holds. */
  len?: number;
  note?: string;
}

/** One handle's recent traffic, oldest entry first. */
export interface HandleTraffic {
  handle: string;
  conn: string;
  kind: "tcp" | "udp" | "ws" | "serial" | "hid" | "midi";
  /** The device ID or `host:port`. */
  target: string;
  open: boolean;
  entries: TrafficEntry[];
}

export interface Traffic {
  conn: string;
  /** False when its plugin opens its own sockets (`directNetwork`). */
  inspectable: boolean;
  /** Open handles first. */
  handles: HandleTraffic[];
}

export interface Health {
  host: HostStatus;
  journal: { lastSeq: number; term: number };
}

/**
 * A non-2xx answer. `message` is the server's `error` field when it sent one;
 * `body` is the whole JSON answer, e.g. a flow's `422 {errors, warnings}`.
 */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
    readonly body: unknown = null,
  ) {
    super(message);
  }

  /** The validation problems of a `422`, if this is one. */
  get problems(): { errors: Problem[]; warnings: Problem[] } | null {
    if (this.status !== 422) return null;
    const b = this.body as { errors?: Problem[]; warnings?: Problem[] } | null;
    return { errors: b?.errors ?? [], warnings: b?.warnings ?? [] };
  }
}

async function call<T>(method: "GET" | "POST" | "PUT" | "DELETE", path: string, body?: unknown): Promise<T> {
  const response = await fetch(path, {
    method,
    headers: body === undefined ? undefined : { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  const json: unknown = text === "" ? null : JSON.parse(text);
  if (!response.ok) {
    const error = (json as { error?: unknown } | null)?.error;
    throw new ApiError(response.status, typeof error === "string" ? error : `${method} ${path}: ${response.status}`, json);
  }
  return json as T;
}

export const api = {
  health: () => call<Health>("GET", "/health"),
  plugins: () => call<Plugin[]>("GET", "/plugins"),
  connections: () => call<Connection[]>("GET", "/connections"),
  /** Present devices; with `plugin`, only those its `devices` match. */
  devices: (plugin?: string) =>
    call<DeviceList>("GET", plugin === undefined ? "/devices" : `/devices?plugin=${encodeURIComponent(plugin)}`),
  /** A connection's traffic, by ID or alias. */
  traffic: (conn: string) => call<Traffic>("GET", `/connections/${encodeURIComponent(conn)}/traffic`),
  createConnection: (req: NewConnection) => call<Connection>("POST", "/connections", req),
  /** Deletes a connection, by ID or alias. */
  deleteConnection: (conn: string) => call<null>("DELETE", `/connections/${encodeURIComponent(conn)}`),
  requestAction: (action: string, params: Record<string, unknown>) =>
    call<ActionOutcome>("POST", "/actions", { action, params }),
  journal: (from: number, limit: number) =>
    call<JournalEntry[]>("GET", `/journal?from=${from}&limit=${limit}`),
  why: (seq: number) => call<JournalEntry[]>("GET", `/journal/${seq}/why`),
  flows: () => call<AnyFlow[]>("GET", "/flows"),
  createFlow: (flow: Flow) => call<Saved>("POST", "/flows", flow),
  updateFlow: (flow: Flow) => call<Saved>("PUT", `/flows/${encodeURIComponent(flow.id)}`, flow),
  deleteFlow: (id: string) => call<null>("DELETE", `/flows/${encodeURIComponent(id)}`),
  runFlow: (id: string) => call<FireResult>("POST", `/flows/${encodeURIComponent(id)}/run`, {}),
  runs: (flow: string) => call<RunInfo[]>("GET", `/runs?flow=${encodeURIComponent(flow)}`),
  cancelRun: (run: string) =>
    call<{ run: string; status: RunInfo["status"] }>("POST", `/runs/${encodeURIComponent(run)}/cancel`),
  evaluate: (source: string, trigger?: unknown) =>
    call<Evaluated>("POST", "/expressions/evaluate", trigger === undefined ? { source } : { source, trigger }),
  surfaces: () => call<Surface[]>("GET", "/surfaces"),
  createSurface: (surface: Surface) => call<SavedSurface>("POST", "/surfaces", surface),
  updateSurface: (surface: Surface) =>
    call<SavedSurface>("PUT", `/surfaces/${encodeURIComponent(surface.id)}`, surface),
  deleteSurface: (id: string) => call<null>("DELETE", `/surfaces/${encodeURIComponent(id)}`),
  /** Navigates one of the surface's groups, `main` by default. Answers once the surface has been sent its keys. */
  navigate: (surface: string, component: string | null, group?: string) =>
    call<{ surface: string; group: string; component: string | null }>(
      "POST",
      `/surfaces/${encodeURIComponent(surface)}/current`,
      group === undefined ? { component } : { group, component },
    ),
  /** The controls the surface last attached with; 404 if it hasn't attached since the server started. */
  surfaceControls: (surface: string) => call<ControlDef[]>("GET", `/surfaces/${encodeURIComponent(surface)}/controls`),
  components: () => call<Component[]>("GET", "/components"),
  component: (id: string) => call<Component>("GET", `/components/${encodeURIComponent(id)}`),
  saveComponent: (c: Component) =>
    c.id === ""
      ? call<SavedComponent>("POST", "/components", c)
      : call<SavedComponent>("PUT", `/components/${encodeURIComponent(c.id)}`, c),
  deleteComponent: (id: string) => call<null>("DELETE", `/components/${encodeURIComponent(id)}`),
  componentProblems: () => call<ComponentProblem[]>("GET", "/components/problems"),
  variables: () => call<Variable[]>("GET", "/variables"),
  createVariable: (v: Variable) => call<SavedVariable>("POST", "/variables", v),
  updateVariable: (v: Variable) => call<SavedVariable>("PUT", `/variables/${encodeURIComponent(v.id)}`, v),
  deleteVariable: (id: string) => call<null>("DELETE", `/variables/${encodeURIComponent(id)}`),
  /** Each failing cell's problem: variables' and helpers' (dataflow §5). */
  cellProblems: () => call<CellProblem[]>("GET", "/cells/problems"),
  /** Detach (composition spec §5): each answers what the instance became. */
  detachFlow: (id: string) => call<{ flows: Flow[] }>("POST", `/flows/${encodeURIComponent(id)}/detach`),
  detachComponent: (id: string) =>
    call<{ components: Component[]; flows: Flow[] }>("POST", `/components/${encodeURIComponent(id)}/detach`),
  detachChild: (id: string, slug: string) =>
    call<{ component: Component; flows: Flow[] }>(
      "POST",
      `/components/${encodeURIComponent(id)}/children/${encodeURIComponent(slug)}/detach`,
    ),
  detachCustomConnection: (id: string) =>
    call<{ customConnections: CustomConnection[]; flows: Flow[] }>("POST", `/custom-connections/${encodeURIComponent(id)}/detach`),
  customConnections: () => call<CustomConnection[]>("GET", "/custom-connections"),
  saveCustomConnection: (c: CustomConnection) =>
    c.id === ""
      ? call<SavedCustomConnection>("POST", "/custom-connections", c)
      : call<SavedCustomConnection>("PUT", `/custom-connections/${encodeURIComponent(c.id)}`, c),
  deleteCustomConnection: (id: string) => call<null>("DELETE", `/custom-connections/${encodeURIComponent(id)}`),
  transforms: () => call<ProjectTransform[]>("GET", "/transforms"),
  saveTransform: (t: ProjectTransform) =>
    t.id === ""
      ? call<{ transform: ProjectTransform; warnings: Problem[] }>("POST", "/transforms", t)
      : call<{ transform: ProjectTransform; warnings: Problem[] }>("PUT", `/transforms/${encodeURIComponent(t.id)}`, t),
  deleteTransform: (id: string) => call<null>("DELETE", `/transforms/${encodeURIComponent(id)}`),
  /** Runs a definition that isn't saved over steps (dataflow spec §4.4). */
  testTransform: (source: string, options: Record<string, Json>, steps: BenchStep[]) =>
    call<BenchResult>("POST", "/transforms/test", { source, options, steps }),
  previewBinding: (binding: ControlBinding, size?: number) =>
    call<Preview>("POST", "/components/preview", size === undefined ? { binding } : { binding, size }),
};

/** A 422 with its problems mapped; anything else as it is. */
export function relative(e: unknown, map: (problems: Problem[]) => Problem[]): unknown {
  if (!(e instanceof ApiError) || e.problems === null) return e;
  const { errors, warnings } = e.problems;
  return new ApiError(e.status, e.message, { errors: map(errors), warnings: map(warnings) });
}
