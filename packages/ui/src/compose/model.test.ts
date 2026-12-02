import { describe, expect, it } from "vitest";
import { isAbstract, keyText, liveItems, paramKindOf, usesOf, withParamKind } from "./model";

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
      composites: [{ id: "T", name: "Self", template: undefined }],
    });
    expect(uses.map((u) => u.text)).toEqual([
      "Instance Route A",
      "Constraint or selector in flow Pick",
      "Child a of Page",
      "Default of Strip's rec param",
    ]);
  });
});
