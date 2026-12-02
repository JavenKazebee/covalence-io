// The project's transforms (dataflow spec §4.4) and the editor's test bench.

import type { Json } from "../sources/model";

export interface ProjectTransform {
  /** Empty in a create request. */
  id: string;
  name: string;
  /** `project/<slug>` in `use`; derived from `name` when empty. */
  slug: string;
  /** A `defineTransform` module. */
  source: string;
}

/** What a definition says about itself. */
export interface Described {
  id: string;
  version: number;
  kind: "reducer" | "stateless";
  options: Record<string, Json>;
  steps: { on?: string[]; input?: string };
  result: Json;
  events: Record<string, Json>;
}

/** One step fed to the bench, as the conformance suites write them. */
export interface BenchStep {
  event?: string | { name: string; payload?: Json };
  input?: Json;
  follow?: Json;
  now?: number;
}

export interface Traced {
  state?: Json;
  value?: Json;
  events: { name: string; payload?: Json }[];
  wakeAt?: number;
}

/** `POST /transforms/test`. `trace[0]` is after `init`, then one per step. */
export interface BenchResult {
  definition: Described | null;
  trace: Traced[];
  error?: { at: "source" | "init" | number; message: string };
}

/** A bench row as the editor holds it: each field as typed. */
export interface BenchRow {
  key: number;
  event: string;
  payload: string;
  input: string;
  now: string;
}

let nextKey = 1;

export const newRow = (event = ""): BenchRow => ({ key: nextKey++, event, payload: "", input: "", now: "" });

/** A field's JSON, or text that isn't JSON as itself; empty is nothing. */
function json(text: string): Json | undefined {
  const t = text.trim();
  if (t === "") return undefined;
  try {
    return JSON.parse(t) as Json;
  } catch {
    return t;
  }
}

/** The steps to send, from the rows. A row with nothing in it is a step with no event: a wake-up. */
export function benchSteps(rows: readonly BenchRow[]): BenchStep[] {
  return rows.map((r) => {
    const step: BenchStep = {};
    const payload = json(r.payload);
    if (r.event.trim() !== "") step.event = payload === undefined ? r.event.trim() : { name: r.event.trim(), payload };
    const input = json(r.input);
    if (input !== undefined) step.input = input;
    const now = Number(r.now);
    if (r.now.trim() !== "" && Number.isFinite(now)) step.now = now;
    return step;
  });
}

export const NEW_TRANSFORM = `export default defineTransform({
  id: "counter",
  version: 1,
  kind: "reducer",
  options: { step: { type: "integer", default: 1 } },
  steps: { on: ["press"] },
  result: { type: "integer" },
  events: { changed: {} },
  init: () => 0,
  step: (state, { event, options }) => {
    if (event === undefined) return undefined;
    const next = state + options.step;
    return { state: next, value: next, events: ["changed"] };
  },
});
`;

/** A value as the bench shows it; `undefined` as a dash. */
export const shown = (v: Json | undefined): string => (v === undefined ? "—" : JSON.stringify(v));
