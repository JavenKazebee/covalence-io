import { describe, expect, it } from "vitest";
import type { Manifest } from "../api";
import {
  choicesPathOf,
  isAbstract,
  keyText,
  likedSchema,
  likeOf,
  liveItems,
  offersChoices,
  paramKindOf,
  usesOf,
  withLike,
  withParamKind,
} from "./model";

describe("params", () => {
  it("reads and changes a param's kind", () => {
    expect(paramKindOf({ kind: "target", required: true } as never)).toBe("target");
    expect(paramKindOf({ type: "integer" })).toBe("integer");
    expect(paramKindOf({})).toBe("any");
    expect(withParamKind({ type: "string", required: true, default: "x" }, "component")).toEqual({
      kind: "component",
      required: true,
    });
  });

  it("is abstract with a required param and no default", () => {
    expect(isAbstract({ a: { required: true } })).toBe(true);
    expect(isAbstract({ a: { required: true, default: 1 } })).toBe(false);
    expect(isAbstract(undefined)).toBe(false);
  });
});

describe("a param like an action's param", () => {
  const manifest = {
    actions: [
      {
        id: "route",
        name: "Set route",
        params: {
          type: "object",
          properties: {
            output: { type: "integer", minimum: 0, title: "Output", "x-choices": { from: "outputs" } },
            input: { type: "integer", minimum: 0, title: "Input", "x-choices": { from: "inputs" } },
          },
        },
      },
    ],
  } as unknown as Manifest;
  const like = { conn: "c1", action: "route", param: "input" };

  it("copies the action param's schema and choices", () => {
    const def = withLike({ required: true, default: 3 }, like, likedSchema(like, manifest));
    expect(def).toEqual({ required: true, type: "integer", minimum: 0, "x-choices": { from: "inputs" }, "x-like": like });
    expect(paramKindOf(def)).toBe("like");
    expect(likeOf(def)).toEqual(like);
    expect(offersChoices(def)).toBe(true);
    expect(choicesPathOf(def, (c) => (c === "c1" ? "vhub" : c))).toBe("vhub.inputs");
  });

  it("starts empty, and offers no choices until it names a connection", () => {
    const def = withParamKind({ type: "string", required: true }, "like");
    expect(paramKindOf(def)).toBe("like");
    expect(likeOf(def)).toEqual({ conn: "", action: "", param: "" });
    expect(offersChoices(def)).toBe(false);
    expect(offersChoices({ type: "integer" })).toBe(false);
  });
});

describe("liveItems", () => {
  it("lists a forEach instance's keys from its leaves", () => {
    const paths = [
      'cams.items["Cam A"].tally.program',
      'cams.items["Cam A"].params.input',
      "cams.items[camB].params.input",
      "cams.params.x",
      "camsx.items[z].a",
    ];
    expect(liveItems(paths, "cams")).toEqual(['"Cam A"', "camB"]);
    expect(keyText('"Cam A"')).toBe("Cam A");
  });

  it("reads a key that's a name, written without brackets", () => {
    const paths = ["rig.parts.cams.items.A.live", "rig.parts.cams.items.A.params.input", "rig.parts.cams.items.B.live"];
    expect(liveItems(paths, "rig.parts.cams")).toEqual(["A", "B"]);
  });
});

describe("usesOf a custom connection's parts", () => {
  it("names a part as a part, not as a constraint", () => {
    const uses = usesOf("C", {
      flows: [],
      components: [],
      customConnections: [{ id: "R", name: "Camera rig", parts: { cams: { template: "C" } } } as never],
    });
    expect(uses).toEqual([{ kind: "customConnection", id: "R", text: "Part cams of Camera rig" }]);
  });

  it("still finds a template named inside a part", () => {
    const uses = usesOf("M", {
      flows: [],
      components: [],
      customConnections: [{ id: "R", name: "Rig", parts: { mons: { template: "C", forEach: { targets: { template: "M" } } } } } as never],
    });
    expect(uses.map((u) => u.text)).toEqual(["Constraint or selector in custom connection Rig"]);
  });
});

describe("usesOf", () => {
  it("finds instances, children, defaults and constraints", () => {
    const uses = usesOf("T", {
      flows: [
        { id: "f1", name: "Route A", template: "T" },
        { id: "f2", name: "Pick", body: [{ constraint: { template: "T" } }] } as never,
      ],
      components: [
        { id: "c1", name: "Page", children: { a: { template: "T", controls: { key: "k0" } } as never } },
        { id: "c2", name: "Strip", params: { rec: { kind: "component", default: "T" } } },
      ],
      customConnections: [{ id: "T", name: "Self", template: undefined }],
    });
    expect(uses.map((u) => u.text)).toEqual([
      "Instance Route A",
      "Constraint or selector in flow Pick",
      "Child a of Page",
      "Default of Strip's rec param",
    ]);
  });
});
