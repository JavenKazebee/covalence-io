import { describe, expect, it } from "vitest";
import { type Flow } from "../flows/model";
import {
  customConnectionFromDraft,
  customConnectionToDraft,
  fitPassOn,
  isPassOn,
  newActionDraft,
  newPassOnDraft,
  badStatePath,
  newCustomConnectionDraft,
  newStateLeaf,
  type CustomConnection,
} from "./model";

const camera: CustomConnection = {
  id: "C",
  name: "Camera",
  alias: "camera",
  params: {
    switcher: { kind: "target", required: true } as never,
    input: { type: "integer", required: true },
  },
  state: {
    "tally.program": { value: { expr: "target(params.switcher).program == params.input" } },
    "tally.preview": { value: { expr: "false" }, to: [{ set: { root: "vars", path: ["preview"] } } as never] },
    mode: { schema: { type: "string" }, initial: "auto" },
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

describe("custom connection state", () => {
  it("is one cell per dotted path, computed or writable", () => {
    const d = customConnectionToDraft(camera);
    expect(d.state.map((l) => l.path)).toEqual(["tally.program", "tally.preview", "mode"]);
    expect(d.state[2]!.cell).toEqual({ schema: { type: "string" }, initial: "auto" });
  });

  it("refuses a path that isn't names, starts with what else is at the home, or is inside another leaf", () => {
    expect(badStatePath("tally.program")).toBeNull();
    expect(badStatePath("tally..program")).not.toBeNull();
    expect(badStatePath("Tally")).not.toBeNull();
    for (const p of ["params.x", "flows", "items.a", "parts"]) expect(badStatePath(p)).not.toBeNull();
    expect(badStatePath("tally.program", ["tally", "tally.program"])).toMatch(/inside/);
  });

  it("refuses two values at one path", () => {
    const d = newCustomConnectionDraft();
    d.name = "X";
    d.alias = "x";
    d.state.push(newStateLeaf("a"), newStateLeaf("a"));
    const result = customConnectionFromDraft(d, false);
    expect(result.ok).toBe(false);
  });
});

describe("custom connection drafts", () => {
  it("round-trips a template", () => {
    const result = customConnectionFromDraft(customConnectionToDraft(camera), false);
    expect(result).toEqual({ ok: true, customConnection: camera });
  });

  it("round-trips an instance as its identity and bindings", () => {
    const inst: CustomConnection = { id: "A", name: "Cam A", alias: "camA", template: "C", params: { input: 1 } };
    expect(customConnectionFromDraft(customConnectionToDraft(inst), true)).toEqual({ ok: true, customConnection: inst });
  });

  it("leaves out an action until it has a flow", () => {
    const d = customConnectionToDraft(camera);
    d.actions.push(newActionDraft("zoom"));
    const result = customConnectionFromDraft(d, false);
    expect(result.ok && Object.keys(result.customConnection.actions ?? {})).toEqual(["recallPreset", "takeLive"]);
  });

  it("refuses a bad schema or state path by its field", () => {
    const d = customConnectionToDraft(camera);
    d.actions[0]!.params = "{";
    d.state[0]!.path = "params.x";
    const result = customConnectionFromDraft(d, false);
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
