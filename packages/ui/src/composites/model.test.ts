import { describe, expect, it } from "vitest";
import { compositeFromDraft, compositeToDraft, stateLeaves, stateTree, type Composite } from "./model";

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
      forward: { target: { ref: { scope: "params", path: ["ptz"] } } as never, action: "recallPreset", params: { preset: { expr: "input.preset" } } },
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

  it("refuses a bad schema or state path by its field", () => {
    const d = compositeToDraft(camera);
    d.actions[0]!.params = "{";
    d.state[0]!.path = "params.x";
    const result = compositeFromDraft(d, false);
    expect(result.ok).toBe(false);
    if (!result.ok) expect(Object.keys(result.errors).length).toBe(2);
  });
});
