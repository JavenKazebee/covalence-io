// Templates and instances (composition spec §1): what the instance panel,
// the params editor and "where it's used" share across flows, components
// and custom connections.

import type { JsonSchema, Manifest } from "../api";
import type { ForEach, ParamDef } from "../flows/model";
import { formOf, literalOf, type Json, type Source } from "../sources/model";

export type { ForEach, ParamDef };

/** The three kinds of template (composition spec §1). */
export type TemplateKind = "flow" | "component" | "customConnection";

/** What a param holds, as the params editor offers it (composition spec §1, §1.2). */
export type ParamKind = "string" | "number" | "integer" | "boolean" | "any" | "like" | "target" | "component" | "flow";

export const paramKindNames: Record<ParamKind, string> = {
  string: "Text",
  number: "Number",
  integer: "Whole number",
  boolean: "Yes or no",
  any: "Any",
  like: "Like an action's param",
  target: "Connection",
  component: "Component",
  flow: "Flow",
};

/** The kinds a template of each kind can declare: a component's params never hold a flow (composition spec §1.2). */
export function paramKindsFor(kind: TemplateKind): ParamKind[] {
  const values: ParamKind[] = ["string", "number", "integer", "boolean", "any", "like", "target"];
  if (kind === "component") return [...values, "component"];
  if (kind === "flow") return [...values, "flow"];
  return values;
}

type Def = ParamDef & { kind?: string; constraint?: Record<string, Json>; "x-like"?: Json };

export function paramKindOf(def: ParamDef): ParamKind {
  if (likeOf(def) !== null) return "like";
  const kind = (def as Def).kind;
  if (kind === "target" || kind === "component" || kind === "flow") return kind;
  return (def.type as ParamKind | undefined) ?? "any";
}

/** A def of another kind, keeping its name-independent fields: `required` and `description`. */
export function withParamKind(def: ParamDef, kind: ParamKind): ParamDef {
  const out: Def = {};
  if (def.required !== undefined) out.required = def.required;
  if (def.description !== undefined) out.description = def.description;
  if (kind === "target" || kind === "component" || kind === "flow") out.kind = kind;
  else if (kind === "like") out["x-like"] = { conn: "", action: "", param: "" };
  else if (kind !== "any") out.type = kind;
  return out;
}

// ---- Like an action's param (composition spec §1) ----

/** The action param a param copies: a connection, one of its actions, and that action's param. */
export interface Like {
  conn: string;
  action: string;
  param: string;
}

export function likeOf(def: ParamDef): Like | null {
  const l = (def as Def)["x-like"];
  if (typeof l !== "object" || l === null || Array.isArray(l)) return null;
  const { conn, action, param } = l as Record<string, Json>;
  return { conn: typeof conn === "string" ? conn : "", action: typeof action === "string" ? action : "", param: typeof param === "string" ? param : "" };
}

/** The schema of the action param `like` names, from its plugin's manifest. */
export function likedSchema(like: Like, manifest: Manifest | null): JsonSchema | undefined {
  return manifest?.actions.find((a) => a.id === like.action)?.params.properties?.[like.param];
}

/**
 * A def that copies an action param's schema (its type, range, enum and
 * `x-choices`), so the param checks, and offers its choices, as the action does.
 * It keeps `required` and `description`; the old default may no longer fit, so it goes.
 */
export function withLike(def: ParamDef, like: Like, schema: JsonSchema | undefined): ParamDef {
  const out: Def = {};
  if (def.required !== undefined) out.required = def.required;
  if (def.description !== undefined) out.description = def.description;
  for (const key of ["type", "enum", "minimum", "maximum", "minLength", "format", "x-choices"] as const) {
    if (schema?.[key] !== undefined) (out as Record<string, unknown>)[key] = copy(schema[key]);
  }
  out["x-like"] = { ...like };
  return out;
}

/** The live collection a param offers its choices from, `<alias>.<from>`, or null. */
export function choicesPathOf(def: ParamDef, alias: (conn: string) => string): string | null {
  const like = likeOf(def);
  const from = (def as JsonSchema)["x-choices"]?.from;
  if (like === null || like.conn === "" || from === undefined) return null;
  return `${alias(like.conn)}.${from}`;
}

/** Whether a param like an action's param has a list to pick its value from: live choices or an `enum`. */
export function offersChoices(def: ParamDef): boolean {
  const like = likeOf(def);
  if (like === null) return false;
  return (like.conn !== "" && def["x-choices"] !== undefined) || (def.enum?.length ?? 0) > 0;
}

function copy<T>(v: T): T {
  return JSON.parse(JSON.stringify(v)) as T;
}

/** A target param's constraint: `{plugin}` or `{template}`, or none. */
export type Constraint = { plugin: string } | { template: string } | null;

export function constraintOf(def: ParamDef): Constraint {
  const c = (def as Def).constraint;
  if (c === undefined || c === null) return null;
  if (typeof c.plugin === "string") return { plugin: c.plugin };
  if (typeof c.template === "string") return { template: c.template };
  return null;
}

export function withConstraint(def: ParamDef, constraint: Constraint): ParamDef {
  const out: Def = { ...def };
  if (constraint === null) delete out.constraint;
  else out.constraint = constraint as Record<string, Json>;
  return out;
}

/** Whether a template has to be used through instances: a required param with no default (composition spec §1). */
export function isAbstract(params: Record<string, ParamDef> | undefined): boolean {
  return Object.values(params ?? {}).some((d) => d.required === true && d.default === undefined);
}

/** A literal binding's value, or undefined when the binding follows state. */
export function literalBinding(source: Source | undefined): Json | undefined {
  if (source === undefined || formOf(source) !== "literal") return undefined;
  return literalOf(source);
}

/** The connection ID a literal target binding names: `{conn}` or the ID itself. */
export function connOf(source: Source | undefined): string | undefined {
  const v = literalBinding(source);
  if (typeof v === "string") return v;
  if (typeof v === "object" && v !== null && !Array.isArray(v) && typeof v.conn === "string") return v.conn;
  return undefined;
}

/** What a param's input should start from in `SourceInput`. */
export function expectOf(def: ParamDef): "text" | "number" | "boolean" | "any" {
  const k = paramKindOf(def) === "like" ? def.type : paramKindOf(def);
  if (k === "string") return "text";
  if (k === "number" || k === "integer") return "number";
  if (k === "boolean") return "boolean";
  return "any";
}

// ---- forEach (composition spec §4) ----

export type ForEachMode = "none" | "items" | "targets";

export function forEachMode(f: ForEach | undefined): ForEachMode {
  if (f === undefined) return "none";
  return "items" in f ? "items" : "targets";
}

/** A `targets` selector the panel builds: every connection of a plugin, or every instance of a custom connection template. */
export type TargetsPick = { plugin: string } | { template: string } | null;

export function targetsPick(f: ForEach | undefined): TargetsPick {
  if (f === undefined || !("targets" in f)) return null;
  const t = f.targets as Record<string, Json>;
  if (typeof t === "object" && t !== null && !Array.isArray(t)) {
    if (typeof t.plugin === "string") return { plugin: t.plugin };
    if (typeof t.template === "string") return { template: t.template };
  }
  return null;
}

/**
 * The keys of a `forEach` instance's live items, from leaves under
 * `<home>.items[<key>]`, or `<home>.items.<key>` for a key that's a name
 * (composition spec §4), in the order first seen.
 */
export function liveItems(paths: Iterable<string>, home: string): string[] {
  const prefix = `${home}.items[`;
  const named = `${home}.items.`;
  const out: string[] = [];
  const seen = new Set<string>();
  for (const path of paths) {
    const key = path.startsWith(prefix)
      ? bracketed(path, prefix.length - 1)
      : path.startsWith(named)
        ? (/^[A-Za-z_$][A-Za-z0-9_$]*/.exec(path.slice(named.length))?.[0] ?? null)
        : null;
    if (key !== null && !seen.has(key)) {
      seen.add(key);
      out.push(key);
    }
  }
  return out;
}

/** The text inside the brackets at `open`, quotes and all, or null. */
function bracketed(path: string, open: number): string | null {
  let i = open + 1;
  if (path[i] === '"') {
    i++;
    while (i < path.length && path[i] !== '"') i += path[i] === "\\" ? 2 : 1;
    return path[i + 1] === "]" ? path.slice(open + 1, i + 1) : null;
  }
  const close = path.indexOf("]", i);
  return close === -1 ? null : path.slice(i, close);
}

/** A key as it reads: `"Cam A"` → `Cam A`. */
export function keyText(key: string): string {
  if (!key.startsWith('"')) return key;
  try {
    return JSON.parse(key) as string;
  } catch {
    return key;
  }
}

/** Where an instance's params, cells and items are in the state tree (composition spec §1.1). */
export function homeOf(kind: TemplateKind, entity: { slug?: string; alias?: string }): string {
  if (kind === "customConnection") return entity.alias ?? "";
  return `${kind}.${entity.slug ?? ""}`;
}

// ---- Where a template is used ----

export interface Entity {
  id: string;
  name: string;
  template?: string | { param: string };
  params?: Record<string, unknown>;
  children?: Record<string, { template: string | { param: string } }>;
  parts?: Record<string, { template: string }>;
}

/** One use of a template, with the entity to open. */
export interface Use {
  kind: TemplateKind;
  /** The entity to link to. */
  id: string;
  text: string;
}

export interface Project {
  flows: readonly Entity[];
  components: readonly Entity[];
  customConnections: readonly Entity[];
}

const kindName: Record<TemplateKind, string> = { flow: "flow", component: "component", customConnection: "custom connection" };

/**
 * Everywhere a template is used (composition spec §1, §5): its instances,
 * children made of it, params whose default is it, and constraints and
 * selectors that name it with `{template}` (composition spec §6.5).
 */
export function usesOf(template: string, project: Project): Use[] {
  const out: Use[] = [];
  const all: [TemplateKind, readonly Entity[]][] = [
    ["flow", project.flows],
    ["component", project.components],
    ["customConnection", project.customConnections],
  ];
  for (const [kind, list] of all) {
    for (const e of list) {
      if (e.id === template) continue;
      if (e.template === template) out.push({ kind, id: e.id, text: `Instance ${e.name}` });
      for (const [slug, child] of Object.entries(e.children ?? {})) {
        if (child.template === template) out.push({ kind, id: e.id, text: `Child ${slug} of ${e.name}` });
      }
      for (const [slug, part] of Object.entries(e.parts ?? {})) {
        if (part.template === template) out.push({ kind, id: e.id, text: `Part ${slug} of ${e.name}` });
      }
      const defs = e.template === undefined ? (e.params as Record<string, Def> | undefined) : undefined;
      for (const [name, def] of Object.entries(defs ?? {})) {
        if (def?.kind === "component" && def.default === template) {
          out.push({ kind, id: e.id, text: `Default of ${e.name}'s ${name} param` });
        }
      }
      if (namesTemplate(e, template)) out.push({ kind, id: e.id, text: `Constraint or selector in ${kindName[kind]} ${e.name}` });
    }
  }
  return out;
}

/**
 * Whether an object `{template: <id>}` appears anywhere in the entity but its
 * own `template`, its children's and its parts'.
 */
function namesTemplate(e: Entity, template: string): boolean {
  const walk = (v: unknown, top: boolean): boolean => {
    if (Array.isArray(v)) return v.some((x) => walk(x, false));
    if (typeof v !== "object" || v === null) return false;
    const o = v as Record<string, unknown>;
    if (!top && o.template === template && !("controls" in o) && !("over" in o)) return true;
    return Object.entries(o).some(([k, x]) => {
      if (top && k === "template") return false;
      // A part is a use of its own (composition spec §6.8); what's inside it may name one.
      if (top && k === "parts" && typeof x === "object" && x !== null) return Object.values(x).some((part) => walk(part, true));
      return walk(x, false);
    });
  };
  return walk(e, true);
}
