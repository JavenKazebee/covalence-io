import { describe, expect, it } from "vitest";
import { type Flow } from "../flows/model";
import {
  compositeFromDraft,
  compositeToDraft,
  fitPassOn,
  isPassOn,
  newActionDraft,
  newPassOnDraft,
  stateLeaves,
  stateTree,
  type Composite,
} from "./model";

const camera: Composite = {
  id: "C",
  name: "Camera",
  alias: "camera",
  params: {
    switcher: { kind: "target", required: true } as never,
    input: { type: "integer", required: true },
  },
  state: {
    tally: { program: { expr: "target(params.switcher).program == params.input" }, preview: { expr: "false" } },
    label: "Cam",
  },
  actions: {
    recallPreset: {
      params: { type: "object", properties: { preset: { type: "integer" } } },
      flow: "R",
    },
    takeLive: { params: { type: "object" }, flow: "F" },
  },
  events: { cut: { from: { target: { expr: "params.switcher" } } as never, event: "cut" } },
};

describe("composite state", () => {
  it("flattens a tree to leaves and back", () => {
    const leaves = stateLeaves(camera.state);
    expect(leaves.map((l) => l.path)).toEqual(["tally.program", "tally.preview", "label"]);
    expect(stateTree(leaves)).toEqual(camera.state);
  });

  it("keeps a plain object literal as {value}", () => {
    expect(stateTree([{ path: "a", source: { x: 1 } as never }])).toEqual({ a: { value: { x: 1 } } });
  });
});

describe("composite drafts", () => {
  it("round-trips a template", () => {
    const result = compositeFromDraft(compositeToDraft(camera), false);
    expect(result).toEqual({ ok: true, composite: camera });
  });

  it("round-trips an instance as its identity and bindings", () => {
    const inst: Composite = { id: "A", name: "Cam A", alias: "camA", template: "C", params: { input: 1 } };
    expect(compositeFromDraft(compositeToDraft(inst), true)).toEqual({ ok: true, composite: inst });
  });

  it("leaves out an action until it has a flow", () => {
    const d = compositeToDraft(camera);
    d.actions.push(newActionDraft("zoom"));
    const result = compositeFromDraft(d, false);
    expect(result.ok && Object.keys(result.composite.actions ?? {})).toEqual(["recallPreset", "takeLive"]);
  });

  it("refuses a bad schema or state path by its field", () => {
    const d = compositeToDraft(camera);
    d.actions[0]!.params = "{";
    d.state[0]!.path = "params.x";
    const result = compositeFromDraft(d, false);
    expect(result.ok).toBe(false);
    if (!result.ok) expect(Object.keys(result.errors).length).toBe(2);
  });
});

describe("actions that pass on", () => {
  const flow = (fields: Partial<Flow>): Flow => ({
    id: "R",
    name: "Recall",
    slug: "recall",
    enabled: true,
    owner: "C",
    triggers: [{ kind: "action" }],
    concurrency: "queue",
    body: [{ id: "pass", kind: "action", target: { conn: "vh" }, action: "route", params: {} }],
    ...fields,
  });

  it("are one action step, with at most a stop, on an action trigger", () => {
    expect(isPassOn(flow({}), "C")).toBe(true);
    expect(isPassOn(flow({ body: [...flow({}).body, { id: "done", kind: "stop" }] }), "C")).toBe(true);
    expect(isPassOn(flow({}), "other")).toBe(false);
    expect(isPassOn(flow({ body: [...flow({}).body, { id: "w", kind: "wait", for: "1s" }] }), "C")).toBe(false);
    expect(isPassOn(flow({ triggers: [{ kind: "api" }] }), "C")).toBe(false);
  });

  it("take the action's params as inputs and hand back its result", () => {
    const params = { type: "object" as const, properties: { preset: { type: "integer" as const } }, required: ["preset"] };
    const plain = fitPassOn(newPassOnDraft("C", "Recall"), params, undefined);
    expect(plain.inputs).toEqual({ preset: { type: "integer", required: true } });
    expect(plain.body.map((s) => s.kind)).toEqual(["action"]);
    const result = { type: "object" as const, properties: { routed: { type: "integer" as const } } };
    const handed = fitPassOn(plain, params, result);
    expect(handed.outputs).toEqual({ routed: { type: "integer" } });
    expect(handed.body.map((s) => s.kind)).toEqual(["action", "stop"]);
    expect(handed.body[1]!.outputs).toEqual({ routed: { expr: "steps.pass.result.routed" } });
  });
});
