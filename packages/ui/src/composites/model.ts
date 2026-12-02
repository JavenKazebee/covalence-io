// Composite connections (composition spec §6). Mirrors
// `covalence_core::composite` by hand.

import type { JsonSchema } from "../api";
import type { EventSource, ForEach, ParamDef, Problem } from "../flows/model";
import { looksLikeSource, type Json, type Source } from "../sources/model";

/** A tree of sources: its state at `<alias>.<path>` (composition spec §6.1). */
export type StateSources = { [segment: string]: Source | StateSources };

/** A `forward` action: one action on another target (composition spec §6.2). */
export interface Forward {
  target: Source;
  constraint?: { plugin: string } | { template: string };
  action: string;
  params?: Record<string, Source>;
}

export interface CompositeAction {
  name?: string;
  /** A JSON Schema for the action's params. */
  params: JsonSchema;
  result?: JsonSchema;
  idempotent?: boolean;
  forward?: Forward;
  /** An owned flow with an `action` trigger. */
  flow?: string;
}

export interface CompositeEvent {
  name?: string;
  from: EventSource;
  event: string | string[];
  filter?: string;
  /** Default: the source event's payload. */
  payload?: Source;
}

export interface Composite {
  /** Empty in a create request. */
  id: string;
  name: string;
  alias: string;
  enabled?: boolean;
  /** An instance's template; its body is the template's. */
  template?: string;
  /** A template's param definitions, or an instance's bindings of them. */
  params?: Record<string, ParamDef | Source>;
  state?: StateSources;
  connected?: Source;
  actions?: Record<string, CompositeAction>;
  events?: Record<string, CompositeEvent>;
  forEach?: ForEach;
}

export interface SavedComposite {
  composite: Composite;
  warnings: Problem[];
}

/** The plugin composites are listed under with the connections. */
export const COMPOSITE_PLUGIN = "core.composite";

/** One leaf of a state tree: its path below the alias, and its source. */
export interface StateLeaf {
  path: string;
  source: Source;
}

const isBranch = (v: unknown): v is StateSources =>
  typeof v === "object" && v !== null && !Array.isArray(v) && !looksLikeSource(v);

/** The tree's leaves, `tally.program` and so on, in tree order. */
export function stateLeaves(tree: StateSources | undefined, prefix = ""): StateLeaf[] {
  return Object.entries(tree ?? {}).flatMap(([k, v]) => {
    const path = prefix === "" ? k : `${prefix}.${k}`;
    return isBranch(v) && Object.keys(v).length > 0 ? stateLeaves(v, path) : [{ path, source: v as Source }];
  });
}

/**
 * The tree the leaves make. A plain object as a leaf's literal would read as
 * a branch, so it's kept as `{value}`. Paths that collide (`a` and `a.b`)
 * keep the deeper one.
 */
export function stateTree(leaves: readonly StateLeaf[]): StateSources {
  const out: StateSources = {};
  for (const { path, source } of leaves) {
    const segments = path.split(".").filter((s) => s !== "");
    if (segments.length === 0) continue;
    let node = out;
    for (const s of segments.slice(0, -1)) {
      if (!isBranch(node[s])) node[s] = {};
      node = node[s] as StateSources;
    }
    const last = segments[segments.length - 1]!;
    const plain = typeof source === "object" && source !== null && !Array.isArray(source) && !looksLikeSource(source);
    node[last] = plain ? { value: source as Json } : source;
  }
  return out;
}

/** Whether a state path is segments of letters, digits and `_`, none of them `params` at the top. */
export function badStatePath(path: string): string | null {
  const segments = path.split(".");
  if (segments.some((s) => !/^[A-Za-z_][A-Za-z0-9_]*$/.test(s))) return "Use names of letters, digits and _, joined by dots.";
  if (segments[0] === "params") return "params is where the params are; pick another name.";
  return null;
}

/** A new action or event ID nothing else has: `action1`, `action2`… */
export function freshId(stem: string, taken: Iterable<string>): string {
  const used = new Set(taken);
  for (let n = 1; ; n++) if (!used.has(`${stem}${n}`)) return `${stem}${n}`;
}

/** The names of an action's params, from its schema. */
export function actionParamNames(action: CompositeAction): string[] {
  return Object.keys(action.params?.properties ?? {});
}

// ---- Editing ----

let nextKey = 1;

export interface ActionDraft {
  key: number;
  id: string;
  name: string;
  /** The params schema as JSON text. */
  params: string;
  /** The result schema as JSON text; empty for none. */
  result: string;
  how: "forward" | "flow";
  forward: Forward;
  flow: string;
}

/** An event with `kind: "event"`, so the trigger's event-source editor can edit it. */
export interface EventDraft {
  key: number;
  id: string;
  name: string;
  trigger: { kind: "event"; from: EventSource; event: string | string[]; filter?: string };
  payload: Source | null;
}

export interface CompositeDraft {
  id: string;
  name: string;
  alias: string;
  enabled: boolean;
  /** Empty for a template or a plain composite. */
  template: string;
  /** An instance's bindings. */
  bindings: Record<string, Source>;
  forEach?: ForEach;
  /** A template's params. */
  params: Record<string, ParamDef>;
  state: (StateLeaf & { key: number })[];
  connected: Source | null;
  actions: ActionDraft[];
  events: EventDraft[];
}

const text = (v: unknown) => (v === undefined ? "" : JSON.stringify(v, null, 2));
const copy = <T>(v: T): T => (v === undefined ? v : (JSON.parse(JSON.stringify(v)) as T));

export function newActionDraft(id: string): ActionDraft {
  return {
    key: nextKey++,
    id,
    name: "",
    params: '{ "type": "object", "properties": {} }',
    result: "",
    how: "forward",
    forward: { target: { expr: "params." }, action: "", params: {} },
    flow: "",
  };
}

export function newEventDraft(id: string): EventDraft {
  return { key: nextKey++, id, name: "", trigger: { kind: "event", from: { target: { expr: "params." } as never }, event: "" }, payload: null };
}

export const newStateLeaf = (path: string): StateLeaf & { key: number } => ({ key: nextKey++, path, source: { expr: "" } });

export function newCompositeDraft(): CompositeDraft {
  return {
    id: "",
    name: "",
    alias: "",
    enabled: true,
    template: "",
    bindings: {},
    params: {},
    state: [],
    connected: null,
    actions: [],
    events: [],
  };
}

export const isCompositeInstance = (c: Composite) => c.template !== undefined;

export function compositeToDraft(c: Composite): CompositeDraft {
  const instance = isCompositeInstance(c);
  return {
    id: c.id,
    name: c.name,
    alias: c.alias,
    enabled: c.enabled ?? true,
    template: c.template ?? "",
    bindings: instance ? copy((c.params ?? {}) as Record<string, Source>) : {},
    forEach: c.forEach === undefined ? undefined : copy(c.forEach),
    params: instance ? {} : copy((c.params ?? {}) as Record<string, ParamDef>),
    state: stateLeaves(copy(c.state)).map((l) => ({ ...l, key: nextKey++ })),
    connected: c.connected === undefined ? null : copy(c.connected),
    actions: Object.entries(c.actions ?? {}).map(([id, a]) => ({
      key: nextKey++,
      id,
      name: a.name ?? "",
      params: text(a.params),
      result: text(a.result),
      how: a.flow !== undefined ? "flow" : "forward",
      forward: copy(a.forward ?? { target: { expr: "params." }, action: "", params: {} }),
      flow: a.flow ?? "",
    })),
    events: Object.entries(c.events ?? {}).map(([id, e]) => ({
      key: nextKey++,
      id,
      name: e.name ?? "",
      trigger: { kind: "event", from: copy(e.from), event: copy(e.event), ...(e.filter === undefined ? {} : { filter: e.filter }) },
      payload: e.payload === undefined ? null : copy(e.payload),
    })),
  };
}

export type CompositeResult = { ok: true; composite: Composite } | { ok: false; errors: Record<string, string> };

/** The composite to send. JSON schemas are parsed here, so a typo shows by its field. */
export function compositeFromDraft(d: CompositeDraft, instance: boolean): CompositeResult {
  const errors: Record<string, string> = {};
  const c: Composite = { id: d.id, name: d.name.trim(), alias: d.alias.trim() };
  if (!d.enabled) c.enabled = false;
  if (instance) {
    c.template = d.template;
    if (Object.keys(d.bindings).length > 0) c.params = copy(d.bindings);
    if (d.forEach !== undefined) c.forEach = copy(d.forEach);
    return { ok: true, composite: c };
  }
  if (Object.keys(d.params).length > 0) c.params = copy(d.params);
  for (const leaf of d.state) {
    const bad = badStatePath(leaf.path);
    if (bad !== null) errors[`state/${leaf.key}`] = bad;
  }
  const state = stateTree(d.state);
  if (Object.keys(state).length > 0) c.state = state;
  if (d.connected !== null) c.connected = copy(d.connected);
  const actions: Record<string, CompositeAction> = {};
  for (const a of d.actions) {
    const parse = (field: string, t: string): JsonSchema | undefined => {
      if (t.trim() === "") return undefined;
      try {
        return JSON.parse(t) as JsonSchema;
      } catch (e) {
        errors[`actions/${a.key}/${field}`] = `Not JSON: ${e instanceof Error ? e.message : String(e)}`;
        return undefined;
      }
    };
    const out: CompositeAction = { params: parse("params", a.params) ?? { type: "object" } };
    if (a.name.trim() !== "") out.name = a.name.trim();
    const result = parse("result", a.result);
    if (result !== undefined) out.result = result;
    if (a.how === "flow") out.flow = a.flow;
    else {
      const f: Forward = { target: copy(a.forward.target), action: a.forward.action.trim() };
      if (a.forward.constraint !== undefined) f.constraint = copy(a.forward.constraint);
      if (a.forward.params !== undefined && Object.keys(a.forward.params).length > 0) f.params = copy(a.forward.params);
      out.forward = f;
    }
    actions[a.id.trim()] = out;
  }
  if (d.actions.length > 0) c.actions = actions;
  const events: Record<string, CompositeEvent> = {};
  for (const e of d.events) {
    const out: CompositeEvent = { from: copy(e.trigger.from), event: copy(e.trigger.event) };
    if (e.name.trim() !== "") out.name = e.name.trim();
    if (e.trigger.filter !== undefined && e.trigger.filter.trim() !== "") out.filter = e.trigger.filter;
    if (e.payload !== null) out.payload = copy(e.payload);
    events[e.id.trim()] = out;
  }
  if (d.events.length > 0) c.events = events;
  return Object.keys(errors).length > 0 ? { ok: false, errors } : { ok: true, composite: c };
}
