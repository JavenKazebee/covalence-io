// Custom connections (composition spec §6), and the state, actions and
// events a custom connection or a component declares (§6.1–§6.3, §7.5).
// Mirrors `covalence_core::custom_connection` by hand.

import type { JsonSchema } from "../api";
import {
  newFlowDraft,
  newStepDraft,
  type EventSource,
  type Flow,
  type FlowDraft,
  type ForEach,
  type ParamDef,
  type Problem,
} from "../flows/model";
import type { Source } from "../sources/model";
import type { CellFields } from "../variables/model";

/**
 * One leaf of its state, at `<home>.<path>` (composition spec §6.1, §7.5): a
 * cell (dataflow §5), or with no `value`, writable by the flows it owns.
 */
export type StateCell = CellFields & { journal?: "full" | { sampled: string } };

export interface DeclaredAction {
  name?: string;
  /** A JSON Schema for the action's params. */
  params: JsonSchema;
  result?: JsonSchema;
  idempotent?: boolean;
  /**
   * The owned flow it runs, with an `action` trigger (composition spec §6.2,
   * §7.5); one that passes it on has one `action` step.
   */
  flow: string;
}

export interface DeclaredEvent {
  name?: string;
  from: EventSource;
  event: string | string[];
  filter?: string;
  /** Default: the source event's payload. */
  payload?: Source;
}

export interface CustomConnection {
  /** Empty in a create request. */
  id: string;
  name: string;
  alias: string;
  enabled?: boolean;
  /** An instance's template; its body is the template's. */
  template?: string;
  /** A template's param definitions, or an instance's bindings of them. */
  params?: Record<string, ParamDef | Source>;
  /** By dotted path: `tally.program`. */
  state?: Record<string, StateCell>;
  connected?: Source;
  actions?: Record<string, DeclaredAction>;
  events?: Record<string, DeclaredEvent>;
  forEach?: ForEach;
  /** Custom connections inside its body, by slug (composition spec §6.8). */
  parts?: Record<string, PartDef>;
}

/**
 * A part: an instance of a custom connection template inside another's body,
 * one or one per item (composition spec §6.8). Its params are bound in its
 * container's scope; it's `<container's alias>.parts.<slug>`.
 */
export interface PartDef {
  template: string;
  params?: Record<string, Source>;
  forEach?: ForEach;
}

export interface SavedCustomConnection {
  customConnection: CustomConnection;
  warnings: Problem[];
}

/** The plugin custom connections are listed under with the connections. */
export const CUSTOM_CONNECTION_PLUGIN = "core.custom";

/** One leaf of its state as it's edited: its dotted path and its cell. */
export interface StateLeaf {
  path: string;
  cell: StateCell;
}

/** What else is at a custom connection's home, so no state path starts with it. */
export const reservedState = ["params", "flows", "items", "parts"] as const;

/**
 * Whether a state path is names joined by dots (each a lowercase letter, then
 * letters, digits and `_`), not starting with what else is at the home
 * (`reserved`), and not inside another leaf.
 */
export function badStatePath(path: string, others: readonly string[] = [], reserved: readonly string[] = reservedState): string | null {
  const segments = path.split(".");
  if (segments.some((s) => !/^[a-z][A-Za-z0-9_]*$/.test(s))) return "Use names (a lowercase letter, then letters, digits and _), joined by dots.";
  if (reserved.includes(segments[0]!)) return `${segments[0]} is where its ${segments[0]} are; pick another name.`;
  const outer = others.find((o) => o !== path && path.startsWith(`${o}.`));
  if (outer !== undefined) return `${outer} is a value, so nothing can be inside it.`;
  return null;
}

/** A new action or event ID nothing else has: `action1`, `action2`… */
export function freshId(stem: string, taken: Iterable<string>): string {
  const used = new Set(taken);
  for (let n = 1; ; n++) if (!used.has(`${stem}${n}`)) return `${stem}${n}`;
}

/** The names of an action's params, from its schema. */
export function actionParamNames(action: DeclaredAction): string[] {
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
  /** Its owned flow; empty until there is one. */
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

/** What a custom connection or a component declares, as it's edited. */
export interface DeclaredDraft {
  state: (StateLeaf & { key: number })[];
  actions: ActionDraft[];
  events: EventDraft[];
}

/** What a custom connection or a component declares, as it's sent. */
export interface Declared {
  state?: Record<string, StateCell>;
  actions?: Record<string, DeclaredAction>;
  events?: Record<string, DeclaredEvent>;
}

/** A part as it's edited. */
export interface PartDraft {
  key: number;
  slug: string;
  template: string;
  params: Record<string, Source>;
  forEach?: ForEach;
}

export interface CustomConnectionDraft extends DeclaredDraft {
  id: string;
  name: string;
  alias: string;
  enabled: boolean;
  /** Empty for a template or a plain custom connection. */
  template: string;
  /** An instance's bindings. */
  bindings: Record<string, Source>;
  forEach?: ForEach;
  /** A template's params. */
  params: Record<string, ParamDef>;
  connected: Source | null;
  parts: PartDraft[];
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
    flow: "",
  };
}

export function newEventDraft(id: string): EventDraft {
  return { key: nextKey++, id, name: "", trigger: { kind: "event", from: { target: { expr: "params." } as never }, event: "" }, payload: null };
}

export const newPartDraft = (slug: string): PartDraft => ({ key: nextKey++, slug, template: "", params: {} });

export const newStateLeaf = (path: string): StateLeaf & { key: number } => ({ key: nextKey++, path, cell: { value: { expr: "" } } });

export function newCustomConnectionDraft(): CustomConnectionDraft {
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
    parts: [],
  };
}

export const isCustomConnectionInstance = (c: CustomConnection) => c.template !== undefined;

/** Its state, actions and events as they're edited. */
export function declaredToDraft(c: Declared): DeclaredDraft {
  return {
    state: Object.entries(copy(c.state) ?? {}).map(([path, cell]) => ({ key: nextKey++, path, cell })),
    actions: Object.entries(c.actions ?? {}).map(([id, a]) => ({
      key: nextKey++,
      id,
      name: a.name ?? "",
      params: text(a.params),
      result: text(a.result),
      flow: a.flow,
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

export function customConnectionToDraft(c: CustomConnection): CustomConnectionDraft {
  const instance = isCustomConnectionInstance(c);
  return {
    id: c.id,
    name: c.name,
    alias: c.alias,
    enabled: c.enabled ?? true,
    template: c.template ?? "",
    bindings: instance ? copy((c.params ?? {}) as Record<string, Source>) : {},
    forEach: c.forEach === undefined ? undefined : copy(c.forEach),
    params: instance ? {} : copy((c.params ?? {}) as Record<string, ParamDef>),
    connected: c.connected === undefined ? null : copy(c.connected),
    parts: Object.entries(c.parts ?? {}).map(([slug, p]) => ({
      key: nextKey++,
      slug,
      template: p.template,
      params: copy(p.params ?? {}),
      ...(p.forEach === undefined ? {} : { forEach: copy(p.forEach) }),
    })),
    ...declaredToDraft(c),
  };
}

export type CustomConnectionResult = { ok: true; customConnection: CustomConnection } | { ok: false; errors: Record<string, string> };

/** The custom connection to send. JSON schemas are parsed here, so a typo shows by its field. */
export function customConnectionFromDraft(d: CustomConnectionDraft, instance: boolean): CustomConnectionResult {
  const errors: Record<string, string> = {};
  const c: CustomConnection = { id: d.id, name: d.name.trim(), alias: d.alias.trim() };
  if (!d.enabled) c.enabled = false;
  if (instance) {
    c.template = d.template;
    if (Object.keys(d.bindings).length > 0) c.params = copy(d.bindings);
    if (d.forEach !== undefined) c.forEach = copy(d.forEach);
    return { ok: true, customConnection: c };
  }
  if (Object.keys(d.params).length > 0) c.params = copy(d.params);
  Object.assign(c, declaredFromDraft(d, reservedState, errors));
  if (d.connected !== null) c.connected = copy(d.connected);
  const parts = partsFromDraft(d.parts, errors);
  if (Object.keys(parts).length > 0) c.parts = parts;
  return Object.keys(errors).length > 0 ? { ok: false, errors } : { ok: true, customConnection: c };
}

/**
 * Its parts to send, with what's wrong by field in `errors`: `parts/<key>`
 * for a slug that isn't a name or is taken, `parts/<key>/template` for one
 * with no template.
 */
export function partsFromDraft(parts: readonly PartDraft[], errors: Record<string, string>): Record<string, PartDef> {
  const out: Record<string, PartDef> = {};
  for (const p of parts) {
    const slug = p.slug.trim();
    if (!/^[a-z][A-Za-z0-9_]*$/.test(slug)) errors[`parts/${p.key}`] = "Use a name: a lowercase letter, then letters, digits and _.";
    else if (parts.filter((o) => o.slug.trim() === slug).length > 1) errors[`parts/${p.key}`] = "Another part has this name.";
    if (p.template === "") errors[`parts/${p.key}/template`] = "Pick the custom connection it's made of.";
    const part: PartDef = { template: p.template };
    if (Object.keys(p.params).length > 0) part.params = copy(p.params);
    if (p.forEach !== undefined) part.forEach = copy(p.forEach);
    out[slug] = part;
  }
  return out;
}

/**
 * Its state, actions and events to send, with what's wrong by field in
 * `errors`: `state/<key>`, `actions/<key>/params`. JSON schemas are parsed
 * here, so a typo shows by its field. An action without a flow yet isn't sent.
 */
export function declaredFromDraft(d: DeclaredDraft, reserved: readonly string[], errors: Record<string, string>): Declared {
  const c: Declared = {};
  const paths = d.state.map((l) => l.path);
  const state: Record<string, StateCell> = {};
  for (const leaf of d.state) {
    const bad = paths.filter((p) => p === leaf.path).length > 1 ? "Another value has this path." : badStatePath(leaf.path, paths, reserved);
    if (bad !== null) errors[`state/${leaf.key}`] = bad;
    else state[leaf.path] = copy(leaf.cell);
  }
  if (Object.keys(state).length > 0) c.state = state;
  const actions: Record<string, DeclaredAction> = {};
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
    // Not sent until it has a flow: the editor keeps it while one is made.
    if (a.flow === "") continue;
    const out: DeclaredAction = { params: parse("params", a.params) ?? { type: "object" }, flow: a.flow };
    if (a.name.trim() !== "") out.name = a.name.trim();
    const result = parse("result", a.result);
    if (result !== undefined) out.result = result;
    actions[a.id.trim()] = out;
  }
  if (Object.keys(actions).length > 0) c.actions = actions;
  const events: Record<string, DeclaredEvent> = {};
  for (const e of d.events) {
    const out: DeclaredEvent = { from: copy(e.trigger.from), event: copy(e.trigger.event) };
    if (e.name.trim() !== "") out.name = e.name.trim();
    if (e.trigger.filter !== undefined && e.trigger.filter.trim() !== "") out.filter = e.trigger.filter;
    if (e.payload !== null) out.payload = copy(e.payload);
    events[e.id.trim()] = out;
  }
  if (d.events.length > 0) c.events = events;
  return c;
}

// ---- Actions that pass on ----

/**
 * Whether a flow only passes one of its custom connection's actions on (composition
 * spec §6.2, §11.17): an `action` trigger, no conditions or params, one
 * `action` step, and at most a `stop` that hands back its result. The
 * custom connection editor edits such a flow as one action.
 */
export function isPassOn(flow: Flow, customConnection: string): boolean {
  const [first, second, ...more] = flow.body;
  return (
    flow.owner === customConnection &&
    flow.triggers.length === 1 &&
    flow.triggers[0]!.kind === "action" &&
    (flow.conditions ?? []).length === 0 &&
    Object.keys(flow.params ?? {}).length === 0 &&
    first?.kind === "action" &&
    (second === undefined || second.kind === "stop") &&
    more.length === 0
  );
}

/** A new flow `customConnection` owns that passes one action on. */
export function newPassOnDraft(customConnection: string, name: string): FlowDraft {
  const draft = newFlowDraft();
  draft.owner = customConnection;
  draft.name = name;
  draft.triggers = [{ kind: "action" }];
  draft.concurrency = "queue";
  draft.body = [newStepDraft("action", "pass")];
  return draft;
}

/**
 * A pass-on flow fitted to its action (composition spec §6.2): `inputs`
 * that take the action's params, and when the action declares a result
 * with properties, `outputs` for them and a `stop` that hands back the
 * step's result.
 */
export function fitPassOn(draft: FlowDraft, params: JsonSchema | undefined, result: JsonSchema | undefined): FlowDraft {
  const step = draft.body[0]!;
  const required = new Set(params?.required ?? []);
  const inputs: Record<string, ParamDef> = {};
  for (const [name, schema] of Object.entries(params?.properties ?? {})) {
    const input: JsonSchema = { ...schema };
    delete input.default;
    delete input.required;
    inputs[name] = { ...(input as ParamDef), ...(required.has(name) ? { required: true } : {}) };
  }
  const outputs = { ...(result?.properties ?? {}) };
  const body = [step];
  if (Object.keys(outputs).length > 0) {
    const stop = draft.body[1]?.kind === "stop" ? draft.body[1] : newStepDraft("stop", "done");
    stop.outputs = Object.fromEntries(Object.keys(outputs).map((k) => [k, { expr: `steps.${step.id}.result.${k}` }]));
    body.push(stop);
  }
  return { ...draft, inputs, outputs, body };
}
