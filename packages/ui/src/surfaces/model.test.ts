import { describe, expect, it } from "vitest";
import {
  candidatesText,
  deckControls,
  eventsFor,
  gridOf,
  missingControls,
  neighbour,
  presetOf,
  presetWhen,
  shiftKey,
  toControlSpec,
  virtualDeck,
  whenExpr,
  bindingProblems,
  bindingRuntime,
  newBindingId,
  asStored,
  componentManifest,
  declaringComponent,
  withTemplateBodies,
  type Component,
} from "./model";
import type { Manifest } from "../api";
import { declaredFromDraft, declaredToDraft } from "../custom-connections/model";
import { componentReservedState } from "./model";

const page = (controls: Component["controls"]): Component => ({ id: "l", name: "L", slug: "l", controls, show: {} });

describe("components", () => {
  it("show an instance with its template's body, and save it without", () => {
    const template: Component = {
      ...page([{ id: "k0" }]),
      id: "t",
      bindings: [{ id: "b", control: "k0", props: { label: "Hi" } }],
    };
    const sent = { id: "i", name: "Cam B", slug: "camB", template: "t", params: { camera: "Cam B" }, show: {} };
    const instance = withTemplateBodies([template, sent as unknown as Component])[1]!;
    expect(instance.controls).toEqual([{ id: "k0" }]);
    expect(instance.bindings).toEqual(template.bindings);
    expect(asStored(instance)).toEqual(sent);
    expect(asStored(template)).toBe(template);
  });
  it("copy a surface's controls with their capabilities", () => {
    const k7 = deckControls(virtualDeck)[7]!;
    expect(toControlSpec(k7)).toEqual({ id: "k7", at: { x: 2, y: 1 }, inputs: ["momentary"], outputs: ["image"] });
  });

  it("fit a surface that has each control with what it needs", () => {
    const deck = deckControls(virtualDeck);
    expect(missingControls(page(deck.map(toControlSpec)), deck)).toEqual([]);
    // Fewer controls is fine; a missing one or a missing capability isn't.
    expect(missingControls(page([{ id: "k0" }]), deck)).toEqual([]);
    expect(
      missingControls(page([{ id: "k15" }, { id: "k1", inputs: ["relative"] }, { id: "k2", outputs: ["led"] }]), deck),
    ).toEqual(["k15", "k1", "k2"]);
  });

  it("are drawn where their controls are, with unplaced ones in a row below", () => {
    const { cells, cols, rows } = gridOf([
      { id: "a", at: { x: 0, y: 0, w: 2 } },
      { id: "b", at: { x: 2, y: 1 } },
      { id: "c" },
      { id: "d" },
    ]);
    expect({ cols, rows }).toEqual({ cols: 3, rows: 3 });
    expect(cells.map((c) => [c.control.id, c.x, c.y, c.w])).toEqual([
      ["a", 0, 0, 2],
      ["b", 2, 1, 1],
      ["c", 0, 2, 1],
      ["d", 1, 2, 1],
    ]);
  });

  it("move between controls by position", () => {
    const { cells } = gridOf(deckControls(virtualDeck).map(toControlSpec));
    expect(neighbour(cells, "k0", 1, 0)).toBe("k1");
    expect(neighbour(cells, "k0", 0, 1)).toBe("k5");
    expect(neighbour(cells, "k0", -1, 0)).toBeUndefined();
    expect(neighbour(cells, "k14", 0, -1)).toBe("k9");
  });

  it("offer the events a control's inputs can give", () => {
    expect(eventsFor({ id: "k0", inputs: ["momentary"] })).toEqual(["press", "release", "double", "long", "hold"]);
    expect(eventsFor({ id: "dial", inputs: ["relative", "momentary"] })).toContain("turn");
    expect(eventsFor({ id: "fader", inputs: ["absolute", "touch"] })).toEqual(["change", "touch", "untouch"]);
    expect(eventsFor({ id: "led" })).toEqual([]);
  });
});

describe("show", () => {
  const none = { alias: () => undefined, conn: () => undefined };
  const keys = (ids: string[]) => ids.map((id) => ({ id }));

  it("read their when as a preset and back", () => {
    expect(presetOf(undefined)).toBe("nav");
    expect(presetOf({ nav: "popover" })).toBe("popover");
    expect(presetOf(presetWhen("shift", "k15"))).toBe("shift");
    expect(shiftKey(presetWhen("shift", "k15"))).toBe("k15");
    expect(presetOf({ while: { expr: "self.controls.k15.pressed && vars.armed" } })).toBe("while");
    expect(presetOf({ always: true })).toBe("always");
  });

  it("show the expression a preset compiles to", () => {
    expect(whenExpr(undefined, "cams", none)).toBe('self.current.main == "cams"');
    expect(whenExpr({ always: true }, "strip", none)).toBe("true");
    expect(whenExpr(presetWhen("shift", "k15"), "shift", none)).toBe("self.controls.k15.pressed");
  });

  it("list a control's candidates, highest first", () => {
    const cams: Component = { id: "c", name: "Cameras", slug: "cams", controls: keys(["k3", "k4"]), show: {} };
    const shift: Component = {
      id: "s",
      name: "Shift",
      slug: "shift",
      controls: keys(["k3"]),
      show: { level: "over", when: presetWhen("shift", "k15") },
    };
    const strip: Component = {
      id: "t",
      name: "Strip",
      slug: "strip",
      controls: keys(["k3"]),
      show: { level: "under", rank: 50, when: { always: true } },
    };
    const key: Component = { id: "k", name: "Key", slug: "key", controls: keys(["k3"]) };
    expect(candidatesText("k3", [strip, key, cams, shift])).toBe(
      "k3: Shift (over, while k15 is held), otherwise Cameras (main), otherwise Strip (under, always)",
    );
    expect(candidatesText("k9", [cams])).toBe("k9: nothing shown covers it");
  });
});

describe("bindings in a component", () => {
  const cams: Component = {
    id: "C",
    name: "Cameras",
    slug: "cams",
    controls: [{ id: "k0" }],
    bindings: [{ id: "b1", control: "k0", props: {} }],
  };

  it("gives a new binding the lowest free ID", () => {
    expect(newBindingId(cams)).toBe("b2");
    expect(newBindingId({ ...cams, bindings: [{ id: "b2", control: "k0", props: {} }] })).toBe("b1");
  });

  it("takes a binding's save problems relative to it", () => {
    const problems = [
      { path: ["show", "when", "nav"], code: "invalid", message: "" },
      { path: ["bindings", 1, "props", "label"], code: "noOutput", message: "" },
    ];
    expect(bindingProblems(problems, 1).map((p) => p.path)).toEqual([["props", "label"]]);
    expect(bindingProblems(problems, 0)).toEqual([]);
  });

  it("picks one component's binding properties from the runtime problems", () => {
    const runtime = [
      { component: "C", field: ["show", "rank"], message: "not a number" },
      { component: "C", field: ["bindings", "b1", "props", "label"], message: "boom" },
      { component: "D", field: ["bindings", "b1", "props", "label"], message: "elsewhere" },
    ];
    expect(bindingRuntime(runtime, "C")).toEqual([{ binding: "b1", prop: "label", message: "boom" }]);
  });
});

describe("show presets", () => {
  it("names a shown component by its preset", async () => {
    const { showPresetOf, showForPreset } = await import("./model");
    expect(showPresetOf(undefined)).toBe("none");
    expect(showPresetOf({})).toBe("page");
    expect(showPresetOf({ when: { nav: "popover" }, level: "over" })).toBe("popover");
    expect(showPresetOf({ when: { nav: "mixer" } })).toBe("section");
    expect(showPresetOf({ when: { always: true }, level: "over", cascade: "through" })).toBe("overlay");
    expect(showPresetOf({ when: { always: true }, level: "under" })).toBe("always");
    for (const p of ["page", "shift", "popover", "overlay", "section", "always", "while"] as const) {
      expect(showPresetOf(showForPreset(p, { rank: 3 }))).toBe(p);
    }
    expect(showForPreset("overlay", { rank: 3, on: "s1" })).toEqual({
      rank: 3,
      on: "s1",
      when: { always: true },
      level: "over",
      cascade: "through",
    });
  });
});

describe("children", () => {
  const strip = {
    controls: [
      { id: "tally", at: { x: 0, y: 0 } },
      { id: "rec", at: { x: 0, y: 1 } },
    ],
  };
  const page = {
    controls: Array.from({ length: 15 }, (_, i) => ({ id: `k${i}`, at: { x: i % 5, y: Math.floor(i / 5) } })),
  };

  it("places a template at the same offsets as its own controls", async () => {
    const { placeAt } = await import("./model");
    expect(placeAt(strip, page, "k1", new Set())).toEqual({ tally: "k1", rec: "k6" });
    // Off the bottom, the rest go on the next free controls.
    expect(placeAt(strip, page, "k11", new Set(["k0"]))).toEqual({ tally: "k11", rec: "k1" });
    expect(placeAt(strip, { controls: [page.controls[0]!] }, "k0", new Set())).toBeNull();
  });

  it("walks a key's chain of containers", async () => {
    const { chainAt } = await import("./model");
    const key = { id: "K", name: "Tally key", slug: "tallyKey", controls: [{ id: "key" }] };
    const s = { id: "S", name: "Camera strip", slug: "strip", controls: strip.controls, children: { tally: { template: "K", controls: { key: "tally" } } } };
    const p = { id: "P", name: "Cameras", slug: "cameras", controls: page.controls, children: { camB: { template: "S", controls: { tally: "k1", rec: "k6" } } } };
    const byId = (id: string) => ({ K: key, S: s, P: p })[id];
    const chain = chainAt(p, "k1", byId);
    expect(chain.map((l) => [l.container.name, l.slug, l.template?.name])).toEqual([
      ["Cameras", "camB", "Camera strip"],
      ["Camera strip", "tally", "Tally key"],
    ]);
    expect(chainAt(p, "k6", byId).length).toBe(1);
  });
});

describe("a component's own state, actions and events (composition spec §7.5)", () => {
  const strip: Component = {
    id: "strip",
    name: "Camera strip",
    slug: "strip",
    controls: [{ id: "tally" }],
    params: { camera: { kind: "target", required: true } },
    state: { mode: { schema: { enum: ["tally", "iris"] }, initial: "tally" }, live: { value: { expr: "target(params.camera).tally.program" } } },
    actions: { setMode: { params: { type: "object", properties: { mode: { enum: ["tally", "iris"] } } }, flow: "f1" } },
    events: { selected: { from: { controls: "tally" } as never, event: "press" } },
  };
  const page: Component = {
    id: "page",
    name: "Cameras",
    slug: "cameras",
    controls: [{ id: "k0" }],
    show: {},
    children: { s1: { template: "strip", controls: { tally: "k0" } } },
  };
  // As the server sends an instance: no body of its own.
  const shown = { id: "shown", name: "Shown", slug: "shown", template: "strip", show: {} } as unknown as Component;

  it("are an instance's template's, and saved with the template only", () => {
    const instance = withTemplateBodies([strip, shown])[1]!;
    expect(instance.actions).toEqual(strip.actions);
    expect(asStored(instance)).toEqual(shown);
  });

  it("type a step on a shown component, an item or a child by its template's actions", () => {
    const all = [strip, page, shown];
    expect(declaringComponent("page/s1", all)?.id).toBe("strip");
    expect(declaringComponent("shown", all)?.id).toBe("strip");
    expect(declaringComponent('shown["a"]', all)?.id).toBe("strip");
    expect(declaringComponent("page/nope", all)).toBeUndefined();
    const kind = { id: "component", name: "Component", actions: [{ id: "scroll", name: "Scroll", params: {} }] } as unknown as Manifest;
    expect(componentManifest(kind, strip).actions.map((a) => a.id)).toEqual(["scroll", "setMode"]);
    expect(componentManifest(kind, page)).toBe(kind);
  });

  it("round-trip through the editor, and refuse a state path where its controls are", () => {
    const errors: Record<string, string> = {};
    const d = declaredToDraft(strip);
    expect(declaredFromDraft(d, componentReservedState, errors)).toEqual({ state: strip.state, actions: strip.actions, events: strip.events });
    d.state[0]!.path = "controls.x";
    declaredFromDraft(d, componentReservedState, errors);
    expect(Object.values(errors)).toEqual(["controls is where its controls are; pick another name."]);
  });
});
