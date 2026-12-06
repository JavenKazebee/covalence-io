# Spec: Bindings

- **Status:** Draft v0.3. [M5](../milestones/m5-surfaces-and-bindings.md) implements display bindings (§1–§4) for `label`, `textColor` and `background`, and [M8](../milestones/m8-dataflow.md) `value` ([surfaces §11.4](surfaces.md#114-level-outputs-echoes-gesture-timing-and-per-surface-helpers)). [surfaces §11.2](surfaces.md#112-surfaces-are-two-way-devices-and-control-input-is-state) replaces value mappings with helpers (§5). [dataflow §10.1](dataflow.md#101-one-way-to-give-a-value-one-way-to-pick-things) makes every binding a `Source` and the binding kinds stateless transforms (§2); [dataflow §10.3](dataflow.md#103-sources-transforms-and-sinks-helpers-are-transforms) makes helpers reducers (§5). Its markers follow the [surfaces spec](surfaces.md): **(Now)** is [M5 Phase 5](../milestones/m5-surfaces-and-bindings.md), and implemented; **(M6)**, **(M8)** and are those milestones; **(Later)** has no milestone yet.
- **Related:** [dataflow](dataflow.md), [composition](composition.md), [state and event log](state-and-event-log.md), [plugin protocol §8](plugin-protocol.md), [flows](flows.md)

Bindings are where Covalence's **dataflow** ([dataflow spec](dataflow.md)) meets a control. Flows do things in order; bindings keep something continuously in step with state. Every binding is a `Source` and evaluates as a JS expression ([flows §11.2](flows.md#112-expressions-and-scripts-one-language-sandboxed-by-where-code-runs)), but users only write code when they choose to.

A control binding covers both directions of one control, since a surface is a two-way device ([surfaces §11.2](surfaces.md#112-surfaces-are-two-way-devices-and-control-input-is-state)):
- **Display bindings** (§1–§4): sources → the control's outputs (image, LED, level, text). Each property is a sink (dataflow §7).
- **Helpers** (§5): reducers over the control's input → cells with derived state and events. A derived value can be shown, sent to a variable or drive an action parameter. Derived events trigger flows through event triggers.

A control's input is already state and events without any binding (surfaces §4). Flows react to it; bindings don't run steps. Surfaces, controls, input state, events and showing components are in the [surfaces spec](surfaces.md); components, which hold bindings, in the [composition spec](composition.md).

Shapes use TypeScript notation for readability. The real source of truth will be the schema in `protocol/`.

---

## 1. Display bindings

```ts
interface ControlBinding {        // in a component's `bindings` (composition §7.1)
  id: string;                     // unique in its component; a helper's cell keeps it (dataflow §5.4)
  control: string;                // one of the component's controls (M8: `layer` and its LayerControl ID)
  props: { [prop in ControlProp]?: Source<Value> };   // (M6) was `Binding`, §2
  helpers?: { [name: string]: Helper };   // (M8) §5; the key is the cell's name
  gestures?: GestureTiming;       // (M8) surfaces §4.2: doubleWindow, longAfter, holdEvery, as Sources
  input?: "claim" | "pass" | "block";   // (M8) surfaces §5.2.1; default "claim" in a replace component, "pass" in a through one
}

type ControlProp =
  | "label" | "textColor" | "background" | "icon" | "image"   // rendered key image
  | "led"                                                     // LED colour
  | "value"                                                   // motor fader, encoder ring
  | "text";                                                   // text-only displays
```

Each property has an expected type: `label` and `text` are strings, colours are `color` values, `icon` and `image` are asset IDs or URLs, and `value` is a number from 0 to 1. The editor checks the binding's result against it (§4). **(M8)** A `value` outside 0 to 1 is held to it, and an `undefined` one sends nothing. Each level sent is written to `requested.level` (surfaces §4.4).

Each property drives one output capability (surfaces §2), and **(Now)** a property can only be bound on a control whose component declares that output (`noOutput`). Whichever shown component controls a control sets its whole look; nothing falls through from components underneath (surfaces §5.2). **(M8)** One with `cascade: "through"` sets only the properties it binds, and the rest come from the components below (surfaces §5.2.1).

| Properties | Output |
|---|---|
| `label`, `textColor`, `background`, `icon`, `image` | `image` |
| `led` | `led` |
| `value` | `level`: moves a motor fader, sets an encoder ring or a meter |
| `text` | `text` |

---

## 2. Binding kinds

**(M6)** A binding is a `Source` (dataflow §1): a literal, `{ref}`, `{expr}` or a stateless transform (`{use}`, dataflow §4.1). The five kinds below are what M5 stored. M6 migrates them, and the editor keeps offering the same five choices:

| M5 kind | Becomes |
|---|---|
| `{kind: "value", path, fallback?}` | `{ref: path, fallback?}` |
| `{kind: "value", path, format, fallback?}` | `{use: "format", input: {ref: path}, format, fallback?}` |
| `{kind: "template", parts, fallback?}` | `{use: "template", parts, fallback?}`, each `{path, format?}` part a `{ref}` or a `format` |
| `{kind: "rules", rules, else}` | `{use: "rules", rules, else}`, each `when` a `{use: "compare", input: {ref: path}, op, value}` |
| `{kind: "map", path, …}` | `{use: "map", input: {ref: path}, …}` |
| `{kind: "expr", source, fallback?}` | `{expr: source, fallback?}` |

- Because options are sources, transforms chain, and `when` can combine conditions with `all`, `any` and `not` (open question 2).
- A literal is a binding too: `background: "#222"` needs no kind.

The M5 shapes, kept here as the reference for the migration and for §2.1:

```ts
type Binding =
  | { kind: "value";    path: Ref; format?: Format; fallback?: Value }
  | { kind: "template"; parts: (string | { path: Ref; format?: Format })[]; fallback?: string }
  | { kind: "rules";    rules: { when: Condition; value: Value }[]; else: Value }
  | { kind: "map";      path: Ref; from: [number, number]; to: [number, number] | Value[];
                        curve?: "linear" | "log" | "exp"; clamp?: boolean }
  | { kind: "expr";     source: Expr; fallback?: Value };

type Ref =
  | { conn: string; path: Path }                     // fixed connection, ID form (state spec §1.1)
  | { target: Ref; path: Path }                      // through a target held in state (plugin protocol spec §13.9)
  | { root: "vars" | "sys" | "surface" | "component" | "flow"; path: Path };   // `component` replaces `layer`, which replaced `page`

type Condition = { path: Ref; op: "==" | "!=" | ">" | ">=" | "<" | "<=" | "truthy" | "falsy"; value?: Value };
type Format = "auto" | "mmss" | "hhmmss" | "percent" | "fixed1" | "fixed2" | "upper";
```

| Kind | For | Example (text form) |
|---|---|---|
| `value` | Show one value | `pp.timers.countdown.remaining` → `04:59` (format `auto` uses the schema's `kind`: a `duration` shows as `mm:ss`) |
| `template` | Text with values in it | `Cam {params.camera.name}` |
| `rules` | Conditional styling; first match wins | when `atem.program == 3` → red; when `atem.preview == 3` → green; else grey |
| `map` | Scale a number, or pick from a list | fader 0–1 → −60…+10 dB; level 0–100 → `["green", "yellow", "red"]` |
| `expr` | Anything else | `target(vars.selectedCam).tally.program ? "red" : "#333"` |

### 2.1 What M5 implements

The shapes above, with these rules, which the native evaluator and the compiled expression both follow (`covalence_core::binding`). **(M6)** The same rules define the `format`, `template`, `rules`, `compare` and `map` transforms (dataflow §4.1); only the shapes change.

- **Properties:** `label`, `textColor` and `background`. The others are `unsupported`, as are refs through a `target`.
- **`Path`s are segment arrays** ([plugin protocol §13.3](plugin-protocol.md#133-paths-on-the-wire-are-segment-arrays)): `["outputs", 1, "source"]`.
- **`value`:** `undefined` stays `undefined`, so the fallback applies; anything else is formatted.
- **Formats:** `auto` is `String(v)` (formatting by the schema's `kind` comes later). `mmss` and `hhmmss` are the standard library's. `percent` is `Math.round(Number(v) * 100)` followed by `%`, for values from 0 to 1. `fixed1` and `fixed2` are `Number(v).toFixed(n)`. `upper` is `String(v).toUpperCase()`.
- **`template`:** if any value in it is `undefined`, the whole template is, and the fallback applies.
- **`rules`:** `==` and `!=` are strict (`===`, `!==`). `>`, `>=`, `<` and `<=` follow JavaScript: strings compare as strings, anything else as numbers. A condition with no `value` compares with `undefined`.
- **`map`:** only a number maps; anything else is `undefined`. `t = (v − from[0]) / (from[1] − from[0])`, clamped to 0–1 unless `clamp: false`. `log` is `log10(1 + 9t)`; `exp` is `(10^t − 1) / 9`. A range gives `to[0] + (to[1] − to[0]) · t`. A list gives `to[floor(t · length)]`, kept inside the list.
- **Results:** a label takes text, or a number or boolean written as `String()` writes it. A colour takes `#rrggbb` or `#rgb`. Anything else is a type error: the fallback applies and the error is reported.

### 2.2 The editor's preview (M5)

`POST /components/preview` (M5–M8: `/control-bindings/preview`) takes `{binding, size?}`, a control binding saved or not, and evaluates it once against live state exactly as the binding worker would (§3), with the same 10 ms limit for `expr`. It never writes or journals.

```ts
{
  look: { label: string; textColor: string; background: string; stale: boolean };
  props: { [prop]: { value?: string; error?: string; expr?: string; reads: string[] } };
  image: string;    // base64 PNG, size × size (default 144), drawn by the key renderer
}
```

- `value` is what the property shows: its result, or its fallback. `error` is why the result wasn't used. `expr` is the compiled expression (§2), with connections by alias. `reads` are text paths.
- The image is byte for byte what a surface showing the binding would be sent, so the editor shows the real key rather than an imitation.
- A binding that doesn't parse is `422 {errors}`, as on save. Validation (unknown controls, duplicate controls) is left to saving.
- **Validation** (errors block saving): the control is one of its component's (`unknownControl`), no other binding has the control (`duplicateControl`), connections exist (`unknownConnection`), `expr` compiles (`exprSyntax`), and every literal fits its property (`badValue`): `rules` values and `else`, `map` lists, fallbacks, a `template` only on a label, a `map` range only on a label, and two different `from` numbers. **(Now)** Each bound property's output must be declared for the control (`noOutput`, §1). A control covered by a child can't also have a binding (`duplicateControl`, composition §7.1).
- `showStale: false` isn't supported yet.

- **Converting to `expr` is one-way.** The editor shows the compiled expression as the starting point. Going back is only offered if the expression hasn't been edited.
- **`Ref` stores IDs,** so renaming an alias never breaks a binding. The editor shows the alias.

---

## 3. Evaluation

- **Bindings are evaluated in the core.** `expr` bindings use QuickJS, the same engine as flows, on a thread of their own. `value`, `template`, `rules` and `map` are evaluated natively, with the same results as their compiled expressions ([§9.2](#92-the-structured-kinds-are-evaluated-natively)). `expr` bindings have a 10 ms time limit (50 ms in debug builds, where building a QuickJS context alone can take longer).
- **Dependencies are tracked at run time** ([flows §11.2](flows.md#112-expressions-and-scripts-one-language-sandboxed-by-where-code-runs)). Each evaluation records the paths it reads, and the binding re-evaluates when any of them change. A binding that reads `vars.selectedCam` moves to the new camera's paths as soon as the variable changes.
- **Once per scheduler turn,** after patches are coalesced, so a binding never shows a half-applied turn.
- **Only bindings in visible components are evaluated:** a shown component that controls at least one control on an attached surface, and its children. **(M8)** Armed components, whose `when` reads input state, are evaluated too, so they can be drawn the moment they take over (surfaces §5.2). One that comes into view is evaluated in full before it's drawn.
- **Missing values read as `undefined`** ([flows §11.2](flows.md#112-expressions-and-scripts-one-language-sandboxed-by-where-code-runs)). If the result is `undefined` or the evaluation throws, the property uses `fallback`, then the control's default. Errors are reported in the editor and the log, rate-limited, and never stop other bindings.
- **Stale values are shown as stale.** If any value a binding read has `quality: stale` ([state spec §1.3](state-and-event-log.md)), the control is dimmed and marked automatically. A binding can opt out with `showStale: false`.
- **Budget:** a state change to a re-rendered key image in under 16 ms ([overview](overview.md#performance-budgets-targets-to-test-against)).
- **(M8) Bindings are consumers in the dataflow graph** (dataflow §5.3). They're evaluated after the turn's cells have settled, so a binding that reads a helper or a computed variable never shows a half-updated value.

---

## 4. Typing

- The editor knows the type of every `Ref` from the state schema, plugin manifests and custom connection templates, and checks each kind against the property's expected type.
  - `rules`: each `value` must match the property type, and each `Condition.value` must match the type at `path`.
  - `map`: `path` must be a number.
  - `expr`: checked with the generated TypeScript definitions ([flows spec §11.2](flows.md#112-expressions-and-scripts-one-language-sandboxed-by-where-code-runs)).
- **Type errors block saving. Warnings don't**, the same rule as [flows §4](flows.md).

---

## 5. Helpers (M8)

A helper turns a control's input into derived state, events, or both (surfaces §4.3). **A helper is a reducer** (dataflow §4.2) whose `on` and `input` default to its control, and whose value is a cell under its component or the surface ([dataflow §10.3](dataflow.md#103-sources-transforms-and-sinks-helpers-are-transforms)). Helpers replace value mappings ([surfaces §11.2](surfaces.md#112-surfaces-are-two-way-devices-and-control-input-is-state)). A fader or encoder driving a mixer volume or a camera's zoom speed is a helper with a `to` sink.

```ts
interface Helper extends Cell {                 // dataflow §5: value, to?, journal?
  scope?: "component" | "surface";              // where the cell lives; default "component" (M8: "layer")
}
// e.g. helpers: { on: { value: { use: "toggle" }, to: [{ set: vars.armed }] } }
```

- **A helper is a `Cell`** (dataflow §5), named by its key in `helpers`. Its source is its `value`, not spread beside `scope` and `to`, so a project or plugin transform's options can have any name. The `value` is usually a reducer, whose `on` and `input` default to the control; a stateless source gives the component a computed value at the same home. A helper with `as`, or with its reducer's options beside `to` and `scope`, is `invalid`. The editor edits it in the same cell panel as a variable.

- **Options are `Source`s,** so `min`, `max`, `count` or `items` can follow state. `follow`, `holdoff` and `pickup` are in dataflow §4.3.
- **`to` is a list of sinks** (dataflow §7): `{set}` to a writable variable, or `{action: {target, action, param, params?, rateLimit?}}`. Scaling on the way out is a `map` on the cell's value, not an option of the route: `to: {action: {…, param: "level"}}` reads the cell, and a `map` helper can sit in between if the units differ.
- **`gestures`** timing moved to the control binding (§1). It configures the control's events rather than computing a value.

| Need | How |
|---|---|
| A key that runs a flow | No helper: an event trigger on `press` |
| A key that only counts while another is held | No helper: a `state` trigger over both keys' `pressed` |
| A latching key | `toggle`, shown with a `rules` source on `background` |
| A GPIO contact or an OSC button that latches | Not a helper: a variable whose `value` is `{use: "toggle", on: {from: {path: …}, event: "press"}}` (dataflow §6) |
| An encoder as a volume | `position` with `follow` on the volume and `to: {action: setVolume}`; `value` bound to the same volume sets its ring |
| An encoder as a zoom speed | `velocity` with `decay`, `to: {action: zoom}` |
| An encoder picking a camera | `select` over a list, `to: {set: vars.selectedCam}` |
| A motor fader | `absolute` with `follow`, `to: {action}`; `value` bound to the followed state moves it |
| A spring-return lever as a pan speed | `rate` with a `deadband`, `to: {action: pan}` |
| A 3D mouse's axes as pan and tilt | `script` returning `{values: {pan, tilt}}` |

- **No helper is needed for input state and edge events.** They exist for every control (surfaces §4.1, §4.2).
- **Validation:** a helper must read an input the control has (`noInput`), a `set` sink must be a writable variable (`readOnly`), a `script` must compile (`exprSyntax`), and an action sink's action and parameters are checked as an `action` step's are (flows §4).
- **A value is state first.** It's written under its name (surfaces §3) whether or not it has a sink, so bindings and `state` triggers can use it. `scope: "surface"` gives each surface the component is on its own value.
- **`follow`** replaces value mappings' `feedback`; the output side is a display binding on `value`.
- **`script`** gets `{input, event?, previous}` and returns `{values?, events?}`, under the bindings' 10 ms limit. A failure keeps the previous values and is reported like a binding error.
- **Actions from a sink** go through the output gate and the journal like any other action, with `cause` → the cell's patch, rate-limited with the latest value winning (dataflow §7). High-rate cells are journaled sampled (dataflow §5.1).

---

## 6. Parameters and templates

- **A component can declare parameters:** `params: { camera: { kind: "target", constraint: { template: "<Camera's ID>" } } }`. Their values live at `<home>.params.<name>`, and the component's own bindings, helpers, children's params and owned flows read them as `params.<name>` (dataflow §8). Nothing reads them implicitly from a container or from a free-standing flow ([composition §11.1](composition.md#111-reuse-is-by-parameters-never-by-copying-or-overriding), [composition §11.2](composition.md#112-one-template-primitive-for-three-kinds)).
- **One page, a selector row.** A page's `camera` parameter defaults to `{ref: vars.selectedCam}`, and buttons at the top set that variable. Every binding, child and action on the page that uses `params.camera` follows the selection. This is the main "control any camera" layout. Cameras from one plugin can be constrained by plugin instead; cameras from several meet in a custom connection template ([plugin protocol §13.9](plugin-protocol.md#139-dynamic-targets)).
- **Or instances.** "Create from template" makes an **instance** ([composition §1](composition.md)), and one shown instance with `forEach: {targets: {template: "<Camera's ID>"}}` makes a page per camera, including cameras added during the show ([composition §4](composition.md)). Instances follow their template: there are no copies to drift. To spread a list over the controls of one page, a child with `forEach` does it instead ([composition §8.2](composition.md#82-one-child-per-item)).

---

## 7. Plugin presets became components

Manifest `presets` ([plugin protocol §4](plugin-protocol.md#4-manifest)) become **components** ([composition §7](composition.md#7-components)): a reusable key or strip with its look, helpers, flows and parameters, such as "tally key" or "record toggle". A component whose `camera` param is constrained to a custom connection template works for every camera of that template, so placing "tally of the selected camera" needs no typing.

---

## 8. Open questions

1. ~~Should bindings on hidden pages keep evaluating when the page is shown on another surface or a web panel?~~ Decided for M5: "visible" means shown on any attached surface, and a component's bindings are evaluated once for all of them.
2. ~~Should the `rules` kind allow combining conditions with AND/OR, or should more complex logic go to `expr`?~~ Decided by [dataflow §10.1](dataflow.md#101-one-way-to-give-a-value-one-way-to-pick-things): a rule's `when` is a `Source<boolean>`, so `all`, `any` and `not` combine conditions.
3. Is a visual editor for helpers (curves, ranges, acceleration) needed for v1, or are the form fields enough?
4. ~~Should value mappings support two-way, such as an encoder that changes a value and also shows it, as one entity?~~ Decided by [surfaces §11.2](surfaces.md#112-surfaces-are-two-way-devices-and-control-input-is-state): one control binding holds the control's helpers and its display bindings, and `follow` keeps the input side in step with state.

---

## 9. Decisions

Why bindings are evaluated and drawn this way, and what was rejected. Keep these notes when the sections above change.

### 9.1 Structured kinds that compile to expressions
- **Decided:** a binding is stored in a structured form (`value`, `template`, `rules`, `map`) or as `expr`. Every structured form compiles to an expression, which the editor shows, and converting to `expr` is one-way (§2).
- **Why:** forms keep the common cases editable without code, while one semantics covers all of them.
- **Rejected:** storing bindings only as expressions and having the UI recognise patterns; recognition over arbitrary JS breaks after one hand edit.

### 9.2 The structured kinds are evaluated natively
- **Decided:** `value`, `template`, `rules` and `map` (stateless transforms since M6, dataflow §4.1) are evaluated in Rust, reading the state tree directly, with read sets known when they're saved. `expr` bindings use QuickJS on the turn thread with a 10 ms limit; over it, the binding keeps its fallback and reports `exprTimeout`. Tests evaluate every binding fixture both ways and require the same result, `format`s included, so a new `format` or condition `op` must land in both evaluators.
- **Why:** the budget from a state change to a redrawn key is 16 ms. M4 measured an expression at ~265 µs in a fresh context, ~190 µs of it parsing the prelude, so a 32-key page whose bindings all changed would spend ~8.5 ms before drawing anything. Native kinds cost microseconds, leaving the budget for `expr` bindings and drawing.
- **Rejected:**
  - *Every kind through QuickJS:* simpler, but spends the budget on the bindings that need it least.
  - *A bytecode prelude:* halves every evaluation, but needs an `unsafe` exception in the core. Still an option for `expr` if it misses the budget.
  - *A frozen, reused context:* the fastest, but only safe with every built-in locked down; one missed lets one binding change what another sees. (Reuse may come later on the turn thread, state spec §7.3.)

### 9.3 Keys are rendered in the core
- **Decided:** the core draws with `tiny-skia` and lays out text with `cosmic-text`, both pure Rust, with one embedded font, Inter (OFL). It encodes each output's native format (PNG, JPEG, raw RGB) and rotation, on the drawing thread, and sends only the controls whose resolved look changed. The default key is a black background with a white label that wraps to three lines and shrinks before it's truncated; an unbound key is blank; a stale one is drawn at half brightness with a marker in its top corner (§3).
- **Why:** hardware needs images from the core anyway, so the web surface uses the same renderer and shows exactly what a deck would. `cosmic-text` gives shaping, wrapping and fallback for non-Latin labels; it's the core's largest dependency, which matters on a Raspberry Pi 5.
- **Known gap:** no emoji or icon fonts. An emoji draws Inter's missing-glyph box until icons arrive with assets.
- **Rejected:**
  - *Rendering in the browser* (send the look, not the image): two renderers would draw keys differently.
  - *`fontdue` or `ab_glyph`:* smaller, but no shaping or fallback, so Arabic, Hindi or combining marks draw wrongly.
  - *Skia or a system graphics library:* better text, but a C++ build in a pure-Rust core and a harder cross-compile to ARM.
