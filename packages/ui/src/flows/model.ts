// Flows: the implemented subset of the flow spec (docs/specs/flows.md §8, §9).
// Mirrors `covalence_core::flow` by hand; the shared fixtures in
// crates/covalence-core/fixtures/flows/ catch drift (overview spec: project entities).

import type { JsonSchema, Manifest } from "../api";
import { fieldsOf, parseValues, type Field } from "../forms/schema";
import { copyJson, formOf, literal, literalOf, type Json, type Ref, type Source } from "../sources/model";
import type { ControlEvent } from "../surfaces/model";

export type Concurrency = "parallel" | "queue" | "restart" | "ignore";
export const concurrencies: readonly Concurrency[] = ["parallel", "queue", "restart", "ignore"];

/** JavaScript expression source (flow spec §8.7). */
export type Expr = string;

export type Edge = "rising" | "falling" | "change";
export const edges: readonly Edge[] = ["rising", "falling", "change"];

/**
 * A selector (dataflow §2): an ID, a list of IDs, `{expr}`, `{any}`,
 * `{all}`, `{not}` or a domain form. Kept as stored; the editor builds the
 * common shapes and shows the rest as text.
 */
export type Selector<Id> = Id | Id[] | Record<string, Json>;

/** A path a selector names: text for a reserved root (`"sys"`), or a ref by ID. */
export type PathId = string | Ref;

/** A connection by ID, or `{conn}`. */
export type TargetId = string | { conn: string };

/** Where an event trigger's events come from (dataflow §3.1). */
export type EventSource =
  | { path: Selector<PathId> }
  | { target: Selector<TargetId> }
  | { component: string; controls?: Selector<string> }
  | { surface: string; controls?: Selector<string> }
  /** In an owned flow, its component's controls (composition §2). */
  | { controls: Selector<string> };

export type EventSourceKind = "path" | "target" | "component" | "surface" | "owner";

export function eventSourceKind(from: EventSource): EventSourceKind {
  if ("component" in from) return "component";
  if ("surface" in from) return "surface";
  if ("target" in from) return "target";
  if ("controls" in from) return "owner";
  return "path";
}

export type Trigger =
  | { kind: "api" }
  /** A `call` step in another flow can start it (flow spec §8.3). */
  | { kind: "call" }
  /** A custom connection's action runs it; only a flow a custom connection owns has one (composition spec §6.2). */
  | { kind: "action" }
  | { kind: "event"; from: EventSource; event: string | string[]; filter?: Expr }
  /** `when` is an expression's text, or any source; with `match`, it's optional. */
  | { kind: "state"; when?: Expr | Source; match?: string; edge: Edge };

/** An event trigger's names as a list. */
export const eventNames = (event: string | string[]): string[] => (Array.isArray(event) ? event : [event]);

/** A selector of IDs as a plain list, or null for anything else. */
export function idsOf<Id>(selector: Selector<Id> | undefined): Id[] | null {
  if (selector === undefined) return null;
  if (Array.isArray(selector)) return selector as Id[];
  if (typeof selector === "string") return [selector as Id];
  return null;
}

interface StepCommon {
  /** Unique within the flow: `[a-z][A-Za-z0-9_]*`. */
  id: string;
  name?: string;
  /** Absent means enabled. */
  enabled?: boolean;
  timeout?: string;
  onError?: "fail" | "continue";
}

/** The core connection's ID and alias (core actions §1). It has no actions of its own. */
export const CORE = "core";

/** The key a target of each kind is written under (plugin protocol §13.9). */
export type TargetKey = "conn" | "surface" | "component" | "flow";
export const TARGET_KEYS: readonly TargetKey[] = ["conn", "surface", "component", "flow"];

/**
 * The kinds that take their own built-in actions (core actions §3), each
 * served by `/plugins` as a manifest whose ID is the kind's name.
 */
export const BUILT_IN_KINDS = ["surface", "component", "flow"] as const;
export type BuiltInKind = (typeof BUILT_IN_KINDS)[number];

/** A fixed target: one thing of one kind, by ID (plugin protocol §13.9). */
export type Target = { conn: string } | { surface: string } | { component: string } | { flow: string };

/** What a target that follows state must be: a plugin's connection, a template's instance, or a thing of one kind. */
export type TargetConstraint =
  | { plugin: string }
  | { template: string }
  | { kind: "connection" | BuiltInKind };

/** A stored target's kind and ID, or its kind and the source giving its ID; null for a source giving a whole target. */
export function targetParts(t: unknown): { key: TargetKey; id: string } | { key: TargetKey; source: Source } | null {
  if (typeof t === "string") return { key: "conn", id: t };
  if (typeof t !== "object" || t === null || Array.isArray(t)) return null;
  const entries = Object.entries(t);
  if (entries.length !== 1) return null;
  const [k, v] = entries[0]!;
  if (!(TARGET_KEYS as readonly string[]).includes(k)) return null;
  if (typeof v === "string") return { key: k as TargetKey, id: v };
  if (typeof v === "object" && v !== null) return { key: k as TargetKey, source: v as Source };
  return null;
}

export interface ActionStep extends StepCommon {
  kind: "action";
  /**
   * A fixed target; a source giving one; or one kind's key over a source
   * giving its ID (`{surface: {ref: …}}`), with `constraint` beside it.
   */
  target: Target | Source | Record<string, Source>;
  constraint?: TargetConstraint;
  action: string;
  /** Each a source (dataflow §1). */
  params: Record<string, Source>;
}

export interface WaitStep extends StepCommon {
  kind: "wait";
  /** A duration, or a source giving one. */
  for: Source;
}

export interface WaitUntilStep extends StepCommon {
  kind: "waitUntil";
  until: Expr;
}

export interface SetStep extends StepCommon {
  kind: "set";
  /** `local.<name>`, `vars.<name>`, or in a flow a custom connection owns, `state.<path>`. */
  path: string;
  value: Expr;
}

export interface Arm {
  when: Expr;
  steps: Step[];
}

export interface BranchStep extends StepCommon {
  kind: "branch";
  arms: Arm[];
  else?: Step[];
}

/** A `call` step's flow: by ID, or the one a `flow` param holds (composition §1.2). */
export type FlowRef = string | { param: string };

/** Starts a flow through its `call` trigger and, unless `wait` is false, takes its outputs. */
export interface CallStep extends StepCommon {
  kind: "call";
  flow: FlowRef;
  /** Each a source, evaluated when the step starts. */
  inputs?: Record<string, Source>;
  wait?: boolean;
}

/** Ends the run, handing back outputs. */
export interface StopStep extends StepCommon {
  kind: "stop";
  status?: "ok" | "failed";
  outputs?: Record<string, Source>;
  /** A failed run's message. */
  error?: Expr;
}

export type Step = ActionStep | WaitStep | WaitUntilStep | SetStep | BranchStep | CallStep | StopStep;

/** A declared input (composition §1): a state schema node with a default, and whether it must be given. */
export type ParamDef = Omit<JsonSchema, "default" | "required"> & { default?: Source; required?: boolean };
export type StepKind = Step["kind"];

export interface Flow {
  /** Empty in a create request. */
  id: string;
  name: string;
  /** Derived from `name` by the server when empty. */
  slug: string;
  enabled: boolean;
  triggers: Trigger[];
  /** All must be truthy when a trigger matches. */
  conditions?: Expr[];
  concurrency: Concurrency;
  failover?: "abort";
  /** A template's params (composition §1): `params.<name>` in its steps. */
  params?: Record<string, ParamDef>;
  /** The component that owns it (composition §2), and whose controls `{controls}` names. */
  owner?: string;
  /** Bound each time it starts (flow spec §8.1): `input.<name>`. */
  inputs?: Record<string, ParamDef>;
  /** What a `stop` step hands back to a caller. */
  outputs?: Record<string, JsonSchema>;
  body: Step[];
  /** View-only metadata, stored as-is. */
  editor?: Record<string, unknown>;
}

/** Where a `forEach` instance's items come from (composition §4). */
export type ForEach = ({ items: Source } | { targets: Selector<TargetId> }) & { key?: Expr };

/**
 * An instance of a flow template (composition §9): its own identity and
 * `enabled`, its template's params bound, and optionally one flow per item.
 * Its triggers and steps are the template's.
 */
export interface FlowInstance {
  id: string;
  name: string;
  slug: string;
  enabled: boolean;
  template: string;
  params?: Record<string, Source>;
  forEach?: ForEach;
  editor?: Record<string, unknown>;
}

export type AnyFlow = Flow | FlowInstance;

export const isInstance = (flow: AnyFlow): flow is FlowInstance => "template" in flow && flow.template !== undefined;

export type PathSegment = string | number;

/** A position in an expression's source, 1-based. */
export interface At {
  line: number;
  column: number;
}

/** A validation error or warning (flow spec §8.4). `at` is within an expression. */
export interface Problem {
  path: PathSegment[];
  code: string;
  message: string;
  at?: At;
}

/** A problem as the editor shows it: errors block a save, warnings don't. */
export interface ShownProblem extends Problem {
  warning: boolean;
}

export interface Saved {
  flow: Flow;
  warnings: Problem[];
}

export type RunStatus = "queued" | "running" | "ok" | "failed" | "cancelled";

export interface RunError {
  code: string;
  message: string;
}

/** `GET /runs` (flow spec §9). Seqs are journal entries `why` can open. */
export interface RunInfo {
  run: string;
  flow: string;
  status: RunStatus;
  matched: number;
  started?: number;
  finished?: number;
  startedAt?: number;
  durationMs?: number;
  position?: string[];
  error?: RunError;
}

/** `POST /expressions/evaluate` (flow spec §9): `value` is absent for `undefined`. */
export interface Evaluated {
  value?: unknown;
  error?: { code: string; message: string; at?: At };
  reads: string[];
}

export type FireResult =
  | { matched: number; status: "started" | "queued"; run: string }
  | { matched: number; status: "blocked"; reason: string };

export const isActive = (status: RunStatus) => status === "queued" || status === "running";

/** Matches the server's duration check (flow spec §8.3): `500ms`, `2s`, `1m30s`. */
export function isDuration(text: string): boolean {
  const m = /^(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s)?(?:(\d+)ms)?$/.exec(text);
  return m !== null && text !== "" && m.slice(1).some((n) => n !== undefined && Number(n) > 0);
}

/** A step ID nothing else in `taken` has: `route1`, `route2`, … */
export function freshStepId(base: string, taken: Iterable<string>): string {
  const used = new Set(taken);
  const stem = /^[a-z][A-Za-z0-9_]*$/.test(base) ? base : "step";
  for (let n = 1; ; n++) {
    if (!used.has(`${stem}${n}`)) return `${stem}${n}`;
  }
}

// ---- Editing ----

/**
 * A step as the editor holds it, with every kind's fields so switching
 * between them is cheap. Action params stay as input text until save, like
 * every other schema form; `params` keeps the stored values for when the
 * plugin hasn't loaded and there's no schema to edit them with.
 */
export interface StepDraft {
  /** Stable `v-for` key; never sent. */
  key: number;
  kind: StepKind;
  id: string;
  name: string;
  enabled: boolean;
  timeout: string;
  onError: "fail" | "continue";
  /** The target's kind, as the key it's written under. */
  targetKey: TargetKey;
  /** A fixed target's ID: a connection's, a surface's, a component's or a flow's. */
  conn: string;
  /** A target that follows state, with its constraint; null for a fixed one. */
  targetSource: Source | null;
  constraint: TargetConstraint | null;
  action: string;
  values: Record<string, string | boolean>;
  params: Record<string, Json>;
  /** Params that follow state (a path, an expression or a transform), by param key. */
  sources: Record<string, Source>;
  /** A literal `wait` duration. */
  for: string;
  /** A `wait` duration that follows state, or null for a literal one. */
  forSource: Source | null;
  until: Expr;
  path: string;
  value: Expr;
  arms: ArmDraft[];
  /** A branch's `else`, or null without one. */
  otherwise: StepDraft[] | null;
  /** A `call` step's flow, by ID or param. */
  flow: FlowRef;
  /** A `call` step's inputs, by name. */
  inputs: Record<string, Source>;
  /** A `call` step's `wait`, or null when left out (it waits). */
  wait: boolean | null;
  /** A `stop` step's status, or null when left out (`ok`). */
  status: "ok" | "failed" | null;
  /** A `stop` step's outputs, by name. */
  outputs: Record<string, Source>;
  /** A failed `stop` step's message; empty for none. */
  error: Expr;
  /** Optional fields the stored step spelled out at their defaults, kept so a save changes nothing it shouldn't. */
  explicit: { enabled?: true; onError?: "fail" };
}

export interface ArmDraft {
  key: number;
  when: Expr;
  steps: StepDraft[];
}

export interface FlowDraft {
  id: string;
  name: string;
  slug: string;
  enabled: boolean;
  triggers: Trigger[];
  conditions: Expr[];
  concurrency: Concurrency;
  /** A template's params, kept as they are: the editor doesn't change them yet. */
  params: Record<string, ParamDef>;
  /** The component that owns it, kept as it is. */
  owner?: string;
  inputs: Record<string, ParamDef>;
  outputs: Record<string, JsonSchema>;
  body: StepDraft[];
  editor?: Record<string, unknown>;
}

let nextKey = 1;

/** Whether a trigger fires on this event of this control, as written (IDs and lists). */
export function firesOn(trigger: Trigger, component: string, control: string, event: ControlEvent): boolean {
  if (trigger.kind !== "event" || !("component" in trigger.from) || trigger.from.component !== component) return false;
  const names = eventNames(trigger.event);
  if (!names.includes(event) && !names.includes("*")) return false;
  const controls = idsOf(trigger.from.controls);
  return trigger.from.controls === undefined || (controls !== null && controls.includes(control));
}

/** The controls of `component` that an event trigger names by ID. */
export function controlsNamed(trigger: Trigger, component: string): string[] {
  if (trigger.kind !== "event" || !("component" in trigger.from) || trigger.from.component !== component) return [];
  return idsOf(trigger.from.controls) ?? [];
}

/** The controls of `component` that a flow's event triggers name: by `{component}`, or `{controls}` in a flow it owns. */
export function controlsTriggered(flow: Pick<Flow, "owner" | "triggers">, component: string): string[] {
  return flow.triggers.flatMap((t) => {
    if (t.kind === "event" && flow.owner === component && "controls" in t.from && !("component" in t.from) && !("surface" in t.from)) {
      return idsOf(t.from.controls) ?? [];
    }
    return controlsNamed(t, component);
  });
}

/** Whether a press of this control starts the flow: a trigger on the component, or on the control in a flow it owns. */
export function pressedBy(flow: Pick<Flow, "owner" | "triggers">, component: string, control: string): boolean {
  return flow.triggers.some((t) => {
    if (t.kind !== "event") return false;
    if (flow.owner === component && "controls" in t.from && !("component" in t.from) && !("surface" in t.from)) {
      const names = eventNames(t.event);
      return (names.includes("press") || names.includes("*")) && (idsOf(t.from.controls) ?? []).includes(control);
    }
    return firesOn(t, component, control, "press");
  });
}

/**
 * Whether the key editor can edit the flow in place (composition spec §7.2):
 * a press of this one control, no conditions, and one action step.
 */
export function isPressAction(flow: Flow, component: string, control: string): boolean {
  return (
    flow.triggers.length === 1 &&
    pressedBy(flow, component, control) &&
    (flow.conditions ?? []).length === 0 &&
    Object.keys(flow.params ?? {}).length === 0 &&
    Object.keys(flow.inputs ?? {}).length === 0 &&
    flow.body.length === 1 &&
    flow.body[0]!.kind === "action"
  );
}

/** A new flow the component owns, started by a press of the control (composition spec §2). */
export function newPressDraft(component: string, name: string, control: string): FlowDraft {
  const draft = newFlowDraft();
  draft.owner = component;
  draft.name = name;
  draft.triggers = [{ kind: "event", from: { controls: control }, event: "press" }];
  draft.body = [newStepDraft("action", "press")];
  return draft;
}

/** A trigger on a press of a component's control. */
export const pressTrigger = (component: string, control: string): Trigger => ({
  kind: "event",
  from: { component: component, controls: control },
  event: "press",
});

export function newFlowDraft(): FlowDraft {
  return {
    id: "",
    name: "",
    slug: "",
    enabled: true,
    triggers: [{ kind: "api" }],
    conditions: [],
    concurrency: "ignore",
    params: {},
    inputs: {},
    outputs: {},
    body: [],
  };
}

export function newStepDraft(kind: StepKind, id: string): StepDraft {
  return {
    key: nextKey++,
    kind,
    id,
    name: "",
    enabled: true,
    timeout: "",
    onError: "fail",
    targetKey: "conn",
    conn: "",
    targetSource: null,
    constraint: null,
    action: "",
    values: {},
    params: {},
    sources: {},
    for: kind === "wait" ? "1s" : "",
    forSource: null,
    until: "",
    path: kind === "set" ? "local." : "",
    value: "",
    arms: kind === "branch" ? [newArmDraft()] : [],
    otherwise: null,
    flow: "",
    inputs: {},
    wait: null,
    status: null,
    outputs: {},
    error: "",
    explicit: {},
  };
}

export function newArmDraft(): ArmDraft {
  return { key: nextKey++, when: "", steps: [] };
}

/** What every step editor in a flow shares. */
export interface StepContext {
  /** The whole body, for which steps finish before which. */
  body: StepDraft[];
  /** Every step ID in the flow. */
  all: ReadonlySet<string>;
  /** The active run's position, if one is running. */
  position: readonly string[];
  /** The flow's declared outputs, which a `stop` step hands back. */
  outputs: Record<string, JsonSchema>;
  /**
   * For a flow a custom connection owns: its writable state paths, which a
   * `set` step writes as `state.<path>` (composition spec §6.1).
   */
  state?: string[];
}

/** Every step in a list and the branches inside it, in run order. */
export function allSteps<S extends { arms: { steps: S[] }[]; otherwise: S[] | null }>(steps: readonly S[]): S[] {
  return steps.flatMap((s) => [s, ...allSteps(s.arms.flatMap((a) => a.steps)), ...allSteps(s.otherwise ?? [])]);
}

/** The form fields for an action's params, or null when its manifest isn't known. */
/** An action's params schema, from a connection's manifest, or a plugin's for a target that follows state. */
export type ParamsSchema = (conn: string, action: string, plugin?: string) => JsonSchema | null;

export function paramsSchemaFrom(
  manifestOf: (conn: string) => Manifest | null,
  pluginManifest: (plugin: string) => Manifest | null = () => null,
): ParamsSchema {
  return (conn, action, plugin) =>
    (plugin === undefined ? manifestOf(conn) : pluginManifest(plugin))?.actions.find((a) => a.id === action)?.params ?? null;
}

/**
 * Where a step's actions come from: a surface's, component's or flow's
 * kind; a fixed connection's own manifest; or for a connection that follows
 * state, its constraint's plugin.
 */
export function pluginOf(d: Pick<StepDraft, "targetKey" | "targetSource" | "constraint">): string | undefined {
  if (d.targetKey !== "conn") return d.targetKey;
  if (d.targetSource !== null && d.constraint !== null && "plugin" in d.constraint) return d.constraint.plugin;
  return undefined;
}

/** A surface's `navigate` and `inject` have a form of their own, which edits their params as they are. */
export const ownForm = (d: Pick<StepDraft, "targetKey" | "action">): boolean =>
  d.targetKey === "surface" && (d.action === "navigate" || d.action === "inject");

/** Stored literal params as input text: what `initialValues` gives for a fresh form. */
export function valuesOf(fields: Field[], params: Record<string, Json>): Record<string, string | boolean> {
  const out: Record<string, string | boolean> = {};
  for (const field of fields) {
    const v = params[field.key];
    if (field.kind === "boolean") out[field.key] = v === true;
    else out[field.key] = v === undefined || v === null ? "" : String(v);
  }
  return out;
}

function stepToDraft(step: Step, schemaOf: ParamsSchema): StepDraft {
  const draft = newStepDraft(step.kind, step.id);
  draft.name = step.name ?? "";
  draft.enabled = step.enabled !== false;
  draft.timeout = step.timeout ?? "";
  draft.onError = step.onError ?? "fail";
  if (step.enabled === true) draft.explicit.enabled = true;
  if (step.onError === "fail") draft.explicit.onError = "fail";
  switch (step.kind) {
    case "wait":
      if (formOf(step.for) === "literal") draft.for = String(literalOf(step.for));
      else {
        draft.forSource = copyJson(step.for);
        draft.for = "";
      }
      break;
    case "waitUntil":
      draft.until = step.until;
      break;
    case "set":
      draft.path = step.path;
      draft.value = step.value;
      break;
    case "branch":
      draft.arms = step.arms.map((arm) => ({
        key: nextKey++,
        when: arm.when,
        steps: arm.steps.map((s) => stepToDraft(s, schemaOf)),
      }));
      draft.otherwise = step.else === undefined ? null : step.else.map((s) => stepToDraft(s, schemaOf));
      break;
    case "call":
      draft.flow = copyJson(step.flow);
      draft.inputs = copyJson(step.inputs ?? {});
      draft.wait = step.wait ?? null;
      break;
    case "stop":
      draft.status = step.status ?? null;
      draft.outputs = copyJson(step.outputs ?? {});
      draft.error = step.error ?? "";
      break;
    case "action": {
      const parts = targetParts(step.target);
      if (parts !== null && "id" in parts) {
        draft.targetKey = parts.key;
        draft.conn = parts.id;
      } else if (parts !== null && "source" in parts && formOf(parts.source) !== "literal") {
        draft.targetKey = parts.key;
        draft.targetSource = copyJson(parts.source);
      } else {
        draft.targetSource = copyJson(step.target as Source);
      }
      if (draft.targetSource !== null) draft.constraint = step.constraint === undefined ? null : copyJson(step.constraint);
      draft.action = step.action;
      for (const [k, v] of Object.entries(step.params)) {
        if (formOf(v) === "literal") draft.params[k] = copyJson(literalOf(v));
        else draft.sources[k] = copyJson(v);
      }
      const schema = ownForm(draft) ? null : schemaOf(draft.conn, step.action, pluginOf(draft));
      if (schema !== null) draft.values = valuesOf(fieldsOf(schema), draft.params);
      break;
    }
  }
  return draft;
}

export function toDraft(flow: Flow, schemaOf: ParamsSchema): FlowDraft {
  return {
    id: flow.id,
    name: flow.name,
    slug: flow.slug,
    enabled: flow.enabled,
    triggers: copyJson(flow.triggers),
    conditions: [...(flow.conditions ?? [])],
    concurrency: flow.concurrency,
    params: copyJson(flow.params ?? {}),
    owner: flow.owner,
    inputs: copyJson(flow.inputs ?? {}),
    outputs: copyJson(flow.outputs ?? {}),
    editor: flow.editor,
    body: flow.body.map((step) => stepToDraft(step, schemaOf)),
  };
}

export type DraftResult =
  | { ok: true; flow: Flow }
  /** Param errors by step key, then field key. */
  | { ok: false; errors: Map<number, Record<string, string>> };

function stepFromDraft(d: StepDraft, schemaOf: ParamsSchema, errors: Map<number, Record<string, string>>): Step {
  const common: StepCommon = { id: d.id.trim() };
  if (d.name.trim() !== "") common.name = d.name.trim();
  if (!d.enabled) common.enabled = false;
  else if (d.explicit.enabled) common.enabled = true;
  if (d.timeout.trim() !== "") common.timeout = d.timeout.trim();
  if (d.onError === "continue" || d.explicit.onError === "fail") common.onError = d.onError;
  const steps = (list: StepDraft[]) => list.map((s) => stepFromDraft(s, schemaOf, errors));
  switch (d.kind) {
    case "wait":
      return { ...common, kind: "wait", for: d.forSource === null ? d.for.trim() : copyJson(d.forSource) };
    case "waitUntil":
      return { ...common, kind: "waitUntil", until: d.until };
    case "set":
      return { ...common, kind: "set", path: d.path.trim(), value: d.value };
    case "branch": {
      const step: BranchStep = {
        ...common,
        kind: "branch",
        arms: d.arms.map((arm) => ({ when: arm.when, steps: steps(arm.steps) })),
      };
      if (d.otherwise !== null) step.else = steps(d.otherwise);
      return step;
    }
    case "call": {
      const step: CallStep = { ...common, kind: "call", flow: d.flow };
      if (Object.keys(d.inputs).length > 0) step.inputs = copyJson(d.inputs);
      if (d.wait !== null) step.wait = d.wait;
      return step;
    }
    case "stop": {
      const step: StopStep = { ...common, kind: "stop" };
      if (d.status !== null) step.status = d.status;
      if (Object.keys(d.outputs).length > 0) step.outputs = copyJson(d.outputs);
      if (d.status === "failed" && d.error.trim() !== "") step.error = d.error;
      return step;
    }
    case "action": {
      let params: Record<string, Json> = d.params;
      const schema = ownForm(d) ? null : schemaOf(d.conn, d.action, pluginOf(d));
      if (schema !== null) {
        // Params that follow state are the server's to check, when the step runs.
        const literals = fieldsOf(schema).filter((f) => !(f.key in d.sources));
        const parsed = parseValues(literals, d.values);
        if (parsed.ok) params = parsed.value as Record<string, Json>;
        else errors.set(d.key, parsed.errors);
      } else {
        params = Object.fromEntries(Object.entries(params).filter(([k]) => !(k in d.sources)));
      }
      const out: Record<string, Source> = Object.fromEntries(Object.entries(params).map(([k, v]) => [k, literal(v)]));
      for (const [k, source] of Object.entries(d.sources)) out[k] = copyJson(source);
      const fixed = { [d.targetKey]: d.conn } as Target;
      const step: ActionStep = { ...common, kind: "action", target: fixed, action: d.action, params: out };
      if (d.targetSource !== null) {
        const source = copyJson(d.targetSource);
        step.target = d.targetKey === "conn" ? source : { [d.targetKey]: source };
        const constraint = d.constraint ?? (d.targetKey === "conn" ? null : { kind: d.targetKey });
        if (constraint !== null) step.constraint = copyJson(constraint);
      }
      return step;
    }
  }
}

/**
 * The flow to send. Literal params are parsed against their schema here, so
 * a typo shows next to its input; everything else is the server's to
 * validate. Optional fields left empty are left out, as the fixtures write them.
 */
export function fromDraft(draft: FlowDraft, schemaOf: ParamsSchema): DraftResult {
  const errors = new Map<number, Record<string, string>>();
  const body = draft.body.map((d) => stepFromDraft(d, schemaOf, errors));
  if (errors.size > 0) return { ok: false, errors };

  // An empty filter is no filter.
  const triggers = draft.triggers.map((t): Trigger => {
    if (t.kind !== "event" || t.filter === undefined || t.filter.trim() !== "") return t;
    return { kind: "event", from: t.from, event: t.event };
  });
  const flow: Flow = {
    id: draft.id,
    name: draft.name,
    slug: draft.slug.trim(),
    enabled: draft.enabled,
    ...(draft.owner === undefined ? {} : { owner: draft.owner }),
    triggers,
    concurrency: draft.concurrency,
    failover: "abort",
    body,
  };
  if (draft.conditions.length > 0) flow.conditions = draft.conditions;
  if (Object.keys(draft.params).length > 0) flow.params = copyJson(draft.params);
  if (Object.keys(draft.inputs).length > 0) flow.inputs = copyJson(draft.inputs);
  if (Object.keys(draft.outputs).length > 0) flow.outputs = copyJson(draft.outputs);
  if (draft.editor !== undefined) flow.editor = draft.editor;
  return { ok: true, flow };
}

// ---- Problems ----

function startsWith(path: readonly PathSegment[], prefix: readonly PathSegment[]): boolean {
  return prefix.every((segment, i) => path[i] === segment);
}

/** Problems at or below `prefix`, minus those below any of `except`. */
export function problemsAt<P extends Problem>(
  problems: readonly P[],
  prefix: readonly PathSegment[],
  except: readonly PathSegment[][] = [],
): P[] {
  return problems.filter((p) => startsWith(p.path, prefix) && !except.some((e) => startsWith(p.path, e)));
}

/** A step's param problems keyed by param, for `SchemaForm`'s `errors`. `step` is its path, or its index in the body. */
export function paramProblems(problems: readonly ShownProblem[], step: readonly PathSegment[] | number): Record<string, string> {
  const at = typeof step === "number" ? ["body", step] : step;
  const out: Record<string, string> = {};
  for (const p of problemsAt(problems, [...at, "params"])) {
    const key = p.path[at.length + 1];
    if (key !== undefined) out[String(key)] = out[String(key)] ?? p.message;
  }
  return out;
}

/** `body[1].params.input`, for a problem shown away from its field. */
export function pathText(path: readonly PathSegment[]): string {
  return path.map((s, i) => (typeof s === "number" ? `[${s}]` : i === 0 ? s : `.${s}`)).join("");
}

// ---- Status ----

/** `flow.<slug>.lastRun` (flow spec §5.4). */
export interface LastRun {
  status?: RunStatus;
  startedAt?: number;
  durationMs?: number;
  error?: RunError;
}

/** A selector as short text: IDs joined, anything else as JSON. */
export function selectorText<Id>(selector: Selector<Id> | undefined, name: (id: Id) => string): string {
  if (selector === undefined) return "any";
  const ids = idsOf(selector);
  if (ids !== null) return ids.map(name).join(", ");
  if (typeof selector === "object" && selector !== null && "match" in selector) return String((selector as { match: Json }).match);
  return JSON.stringify(selector);
}

/** Where an event source's events come from, in words. */
export function describeSource(
  from: EventSource,
  alias: (conn: string) => string,
  componentName: (component: string) => string = (component) => component,
  surfaceName: (surface: string) => string = (surface) => surface,
): string {
  if ("component" in from) return `${componentName(from.component)} ${selectorText(from.controls, (c) => c)}`;
  if ("surface" in from) return `${surfaceName(from.surface)} ${selectorText(from.controls, (c) => c)}`;
  if ("target" in from) {
    return selectorText(from.target, (t: TargetId) => alias(typeof t === "string" ? t : t.conn));
  }
  if ("controls" in from) return `Its ${selectorText(from.controls, (c) => c)}`;
  return selectorText(from.path, (p: PathId) => (typeof p === "string" ? p : JSON.stringify(p)));
}

export function describeTrigger(
  trigger: Trigger,
  alias: (conn: string) => string,
  componentName: (component: string) => string = (component) => component,
): string {
  switch (trigger.kind) {
    case "api":
      return "API / Run button";
    case "call":
      return "Called by another flow";
    case "action":
      return "Its custom connection's action";
    case "event":
      return `${describeSource(trigger.from, alias, componentName)} ${eventNames(trigger.event).join(" or ")}${trigger.filter ? " (filtered)" : ""}`;
    case "state": {
      const when = trigger.when === undefined ? "" : typeof trigger.when === "string" ? trigger.when : "a condition";
      const on = trigger.match === undefined ? when : `${trigger.match}${when ? ` where ${when}` : ""}`;
      return `${on} (${trigger.edge})`;
    }
  }
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms} ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(ms < 10_000 ? 2 : 1)} s`;
  const m = Math.floor(ms / 60_000);
  return `${m} m ${Math.round((ms % 60_000) / 1000)} s`;
}

export function runTone(status: RunStatus | undefined): "good" | "warn" | "bad" | "muted" {
  switch (status) {
    case "ok":
      return "good";
    case "failed":
      return "bad";
    case "cancelled":
    case "queued":
    case "running":
      return "warn";
    default:
      return "muted";
  }
}
