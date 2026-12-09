# Spec: Dataflow

- **Status:** Draft v0.1
- **Related:** [bindings](bindings.md), [surfaces](surfaces.md), [flows](flows.md), [state and event log](state-and-event-log.md), [composition](composition.md)

This spec defines the small set of primitives that everything reactive in Covalence is built from. Bindings, helpers, `show` fields, state triggers, variables and custom connections are all combinations of them.

| Primitive | Is | Section |
|---|---|---|
| **Source** | Where a value comes from: a literal, a state path, an expression or a transform | §1 |
| **Selector** | Which things: controls, targets, paths or entities | §2 |
| **Event address** | Where an event happens: a node in the state tree, and a name | §3 |
| **Transform** | A function over sources: stateless (computed) or stateful (a reducer) | §4 |
| **Cell** | A source with a home in the state tree, so others can read it | §5 |
| **Sink** | Where a value goes: a control output, a variable or an action parameter | §7 |
| **Scope** | The names an expression can see where it's evaluated | §8 |

**Flows do things in order; dataflow keeps things in step.** Anything with order, waits, conditions or retries is a flow ([flows spec](flows.md)). Anything that should continuously follow state is dataflow. A sink never runs steps, and a flow never keeps something in step by polling.

Shapes use TypeScript notation. The source of truth is the Rust types in `covalence-core` ([overview: project entities](overview.md#project-entities-are-rust-types)).

**Markers.** **(M6)** and **(M8)** name the milestone that implements a rule: [M6](../milestones/m6-primitives.md), [M8](../milestones/m8-dataflow.md). [M9](../milestones/m9-composition.md)'s rules are unmarked, as built, and what it left is marked **Not built**. **(Later)** has no milestone yet. **(M11)** is [M11](../milestones/m11-one-interface.md), not built.

---

## 1. Sources (M6)

A **source** is where a value comes from. Every field that can be either a literal or follow state is a `Source<T>`, with one serde shape, one evaluator and one editor widget.

```ts
type Source<T> =
  | T                                         // a literal
  | { value: T }                              // a literal that would otherwise read as a source
  | { ref: Ref; fallback?: T }                // one state path
  | { expr: Expr; fallback?: T }              // a sandboxed expression (flows spec §11.2)
  | { use: string; fallback?: T; [option: string]: unknown };   // a transform (§4)

type Ref =
  | { conn: string; path: Path }              // a connection's state, ID form (state spec §1.1)
  | { target: Source<Target>; path: Path }    // through a target (plugin protocol spec §13.9)
  | { root: "vars" | "sys" | "surface" | "component" | "flow"; path: Path }   // `component` was `layer`
  | { scope: string; path: Path };            // a scope name (§8): params, item, self

type Expr = string;
type Path = PathSegment[];                    // plugin protocol spec §13.3
```

### 1.1 Recognising a source
- **A source is recognised by its shape,** only where the schema says a field is a `Source`: an object with a `ref`, `expr`, `use` or `value` key. Any other value is a literal.
- **A reserved key commits the object to being a source.** `use` decides by itself, since a transform's options can have any name (`compare` has a `value`); the transform's type then checks its options, and `fallback`. Otherwise the object has exactly one of `ref`, `expr` or `value`, with only `fallback` beside `ref` or `expr` and nothing beside `value`. Anything else is an `invalid` error, like any other shape problem, not a literal, so a typo such as `fallbak` can't quietly turn a binding into a constant object. A literal object that has one of these keys is written inside `{value}`.
- **Nested values are literals.** Inside a literal object or array, `{expr: …}` is just data, as action parameters already work ([flows §8.3](flows.md)).
- **`{value}` escapes a literal** that would look like a source, in a field whose `T` is an object or any value. The editor adds and removes it.
- **Fields that are always expressions** (`when`, `until`, `filter`) keep plain strings as expressions ([flows §7](flows.md)). An object there is a source, so a `rules` or `compare` transform can drive a state trigger.
- **In Rust,** `Source<T>` is an enum of `Literal(T)`, `Ref`, `Expr` and `Use(Transform)`, each source form carrying `fallback: Option<T>`. `{value}` folds into `Literal` and is added back on serialisation when the literal would read as a source, so stored JSON round-trips. `Deserialize` is written by hand: it buffers the value, dispatches on the reserved key, and deserializes `T` only for literals. `Transform` is a `#[serde(tag = "use", deny_unknown_fields)]` enum, given the object without `fallback`. Not `#[serde(untagged)]`: it tries each variant in turn, reports only "did not match any variant", and accepts a misspelled source as a literal whenever `T` is an object or any value.

### 1.2 Evaluation
- **One evaluator for every source.** Reactive positions (display bindings, `show` fields, state triggers, cells) re-evaluate when their reads change (§5.3). One-shot positions (an action step's parameters, `wait.for`) evaluate once, when the step starts. The result is the same either way.
- **Reads are tracked at run time** ([flows §11.2](flows.md#112-expressions-and-scripts-one-language-sandboxed-by-where-code-runs)), through `ref`, `expr`, `target()` and every transform's own sources.
- **`undefined` or a failure gives `fallback`,** then the position's default. Failures are reported with the position's path (`["props", "label"]`) and rate-limited, as for bindings now.
- **Literals cost nothing:** a literal is never evaluated, read-tracked or journaled.
- **Typing.** The editor checks each source against `T`: a literal directly, a `ref` by the state schema, a transform by its declared result type, an `expr` with the generated TypeScript definitions ([flows §4](flows.md)).

### 1.3 Where sources replace older shapes

| Was | Now |
|---|---|
| A binding's `kind: "value" \| "template" \| "rules" \| "map" \| "expr"` ([bindings §2](bindings.md)) | `{ref}`, `{expr}`, or `{use: "format" \| "template" \| "rules" \| "map"}` |
| A binding condition `{path, op, value}` | `{use: "compare", input, op, value}`, combined with `all`, `any`, `not` |
| `Opt<T>` in helper options | `Source<T>` |
| `{expr}` action parameters | `Source<T>` per parameter |
| `wait.for: Duration \| {expr}` | `Source<Duration>` |
| `TargetSpec` `{conn} \| {expr, constraint}` | `target: Source<Target>`, and `constraint` beside it when the target isn't a literal |
| A layer's (now a shown component's) `rank: number \| {expr}`, `when: {while} \| {expr}` | `Source<number>`, `Source<boolean>` (surfaces §5) |

---

## 2. Selectors (M6)

A **selector** picks a set of things. Every field that names one or many controls, targets, paths or entities is a `Selector`, resolved by one module (`covalence_core::select`).

```ts
type Selector<Id> =
  | Id                                        // one
  | Id[]                                      // these
  | { expr: Expr }                            // computed: an ID, a list of IDs, or targets
  | { any: Selector<Id>[] }                   // union
  | { all: Selector<Id>[] }                   // intersection
  | { not: Selector<Id> }                     // everything in the domain except these
  | DomainForms<Id>;
```

| Domain | `Id` | Extra forms | Universe for `not` |
|---|---|---|---|
| **Controls** | a control ID | `{region: Rect}`, `{near: "left" \| "right" \| "above" \| "below", of: string}`, `{has: {inputs?, outputs?}}` | the controls of the component or surface it's on |
| **Targets** | `Target` (`{conn}`, **(M11)** `{component}`, `{surface}`, `{flow}`; a string is a connection ID) | `{plugin: string}`, `{template: string}`, **(M11)** `{kind: string}` | every connection, **(M11)** every target of the kinds the selector can pick |
| **Paths** | `Ref` | `{match: PathPattern}` | none: `not` only inside `all` |
| **Entities** | an entity ID | `{tag: string}` (Later) | every entity of the type |

- **Controls are resolved per surface.** A shown component's `controls: {region}` covers whatever controls lie in the rectangle on each surface (surfaces §2). `has` filters by capability: `{has: {inputs: ["relative"]}}` is every encoder.
- **`{template}` resolves to every instance of a custom connection template,** or each item of a `forEach` instance (composition §6.5). In an event source it also picks a component template's instances, shown or children, by the template their event's chain ends in (composition §7.5).
- **`PathPattern`** is a text path where `*` matches one segment: `surface.*.controls.*.pressed`. The segments it matched are its **captures**, in order.
- **Reactive selectors re-resolve** when their reads change, or when the domain changes: a control attaches, a connection is created, a custom connection instance gains an item.
- **Order is stable:** a selector's result is in the domain's order (controls by `at`, row-major; targets and entities by ID), so a repeated child's items line up the same way every time.
- **Validation:** an ID that doesn't exist is an error (`unknownControl`, `unknownConnection`, `unknownComponent` …), except inside `expr`, where it resolves to nothing at run time.

---

## 3. Event addresses (M6)

Every event happens **at a node in the state tree** and has a **name**. The text form is `<path>:<name>`.

| Events | Address | Examples |
|---|---|---|
| A connection's | its root, or a node under it (`at`, plugin protocol §6) | `pp:timerEnded`, `vh.outputs["SDI 4"]:routeChanged` |
| A control's input | the control | `surface.deck.controls.k3:press`, `surface.mixer.controls.dial1:turn` |
| A transform's (M8) | its cell (§5) | `vars.armed:on`, `component.cams.controls.dial1.camera:select` |
| A flow's | the flow | `flow.preService:started`, `flow.preService:finished`, `flow.preService:failed` |
| A custom connection's | the custom connection's root | `camA:tallyChanged` |
| A component's | its home | `component.cams.parts.camB:selected` |
| The core's | `sys` | `sys:startup` with `{reason: boot \| failover}` |

- **Events are journaled as one kind,** `event` ([state spec §2.2](state-and-event-log.md)), with the node's path in ID form, the name, the payload and its context: `surface`, `component`, `control` and `item` for control input; `conn` for a connection's, and `target` for another kind's own, a component's (composition §7.5). `input.event` is folded into it.
- **The payload is the event's own data:** `{delta}` for `turn` and `hold`, `{value}` for `change`, the `EventDef` payload for a plugin's.

### 3.1 Event sources

An event trigger (flows §1.1), a reducer's `on` (§4.2) and a custom connection's event (composition §6) all name events the same way:

```ts
interface EventSpec {
  from: EventSource;
  event: string | string[];           // names; "*" for any
  filter?: Expr;                      // `trigger` in scope
}

type EventSource =
  | { path: Selector<Ref> }                                   // any node(s); {match} for patterns
  | { target: Selector<Target> }                              // connections, items, plugins, templates; (M11) targets of any kind
  | { component: string; controls?: Selector<ControlId> }     // a component's controls, wherever it's shown or used, per surface (M8: `layer`)
  | { surface: string; controls?: Selector<ControlId> }       // whatever component controls them
  | { controls: Selector<ControlId> };                        // in a flow a component owns: its controls
```

- **Every form reduces to a path pattern and a context filter.** `{component: C, controls: [k0]}` is `{path: {match: "surface.*.controls.*"}}` where `C` is the event's `component` or in its `instance` chain, on C's control `k0`. `{target: {template: T}}` is the roots of every instance of `T` and their items. The matcher indexes them, so a trigger costs nothing until its events happen.
- **The `trigger` payload is the same for every event:** `{path, event, payload, captures?, source?, surface?, component?, control?, item?, index?, instance?}`. `source` is the target, for target events. `captures` are the pattern's matches. `instance` is the chain of instances the event came from ([composition §5](composition.md)).
- **A `component` source matches per surface,** on whichever surfaces that component had the control when the input arrived, as `control` triggers did (surfaces §7).

---

## 4. Transforms

A **transform** is a function over sources, used as `{use: <id>, …options}` anywhere a source can be. Its options are themselves sources, so transforms chain.

```ts
{ use: "map", input: { use: "compare", input: { ref: … }, op: ">", value: 3 }, … }
```

### 4.1 Stateless transforms (M6)

A **stateless** transform computes a value from its sources and nothing else. These replace the binding kinds ([bindings §2](bindings.md)) and add boolean logic.

| `use` | Options | Gives |
|---|---|---|
| `format` | `input: Source`, `format: Format` | text: `auto`, `mmss`, `hhmmss`, `percent`, `fixed1`, `fixed2`, `upper` |
| `template` | `parts: (string \| Source)[]` | text; `undefined` if any part is |
| `rules` | `rules: {when: Source<boolean>, value: Source<T>}[]`, `else: Source<T>` | the first matching value |
| `compare` | `input: Source`, `op: "==" \| "!=" \| ">" \| ">=" \| "<" \| "<=" \| "truthy" \| "falsy"`, `value?: Source` | boolean |
| `all`, `any` | `of: Source<boolean>[]` | boolean (JavaScript truthiness) |
| `not` | `input: Source<boolean>` | boolean |
| `map` | `input: Source<number>`, `from`, `to`, `curve?`, `clamp?` | a number, or an item of a list |

- **Each has a definition** (§4.4), which is its specification, as for every transform, and they're evaluated natively in Rust ([bindings §9.2](bindings.md#92-the-structured-kinds-are-evaluated-natively)), with the conformance suite requiring the native result to equal the definition's.
- **Each also compiles to an expression** (`rules` to a chain of `?:`), which the editor shows and "Edit as expression" starts from. Tests require the expression to give the native result, but it's a translation, not the specification.
- **The rules of [bindings §2.1](bindings.md)** (strict `==`, JavaScript relational comparison, `map`'s formula) carry over unchanged.
- **"Edit as expression" is one-way,** as now.

### 4.2 Reducers (M8)

A **reducer** keeps a value of its own and updates it on events or on its input changing. Reducers replace helpers (surfaces §4.3); because they're sources, they can be used anywhere, not only on a control.

```ts
interface ReducerOptions {
  on?: EventSpec;                     // the events that step it
  input?: Source;                     // a value whose changes step it
  follow?: Source;                    // keep the value in step with this (§4.3)
  holdoff?: Source<Duration>;         // default 250ms
}
```

| `use` | Steps on | Options | Value | Events |
|---|---|---|---|---|
| `toggle` | `on` (default: `press`) | `initial` | boolean, flipped | `on`, `off` |
| `counter` | `on` | `initial`, `step`, `min`, `max`, `wrap` | number | `change` |
| `position` | `input` detents or value | `min`, `max`, `step`, `wrap`, `accel` | number in `[min, max]` | `change` |
| `velocity` | `input` detents or value | `window`, `decay`, `scale` | units per second, decaying to 0 | none |
| `select` | `input` detents | `count` or `items: Source<Value[]>`, `wrap` | an index, or the item | `select` |
| `absolute` | `input` value | `curve`, `pickup` | 0 to 1 through the curve | `change` |
| `rate` | `input` value | `centre`, `deadband` | −1 to 1 | none |
| `latch` | `on` | `set`, `reset` event names | boolean | `on`, `off` |
| `script` | `on`, `input` | `source: Expr` | whatever it returns | whatever it returns |

- **A reducer needs a home.** Its value has to live somewhere for others to read, so it may only appear as a cell's source (§5): a variable, a control binding's helper, a custom connection's state, a component's helper. Inside a display binding or a step parameter it's `unsupported`.
- **Defaults from the control.** As a control binding's helper, `on` defaults to that control's events and `input` to its input state, so `{value: {use: "toggle"}}` is enough for a latching key.
- **Options can follow state:** every option is a `Source`, re-read when its reads change.
- **Time** comes from the scheduler: a reducer gets `now` with each step and can ask to be woken at a time, which is how `velocity` decays. It never reads a clock itself.

### 4.3 `follow`, `holdoff` and `pickup`

- **`follow`** sets the value from a source whenever the source changes, so input continues from where the device is rather than jumping. It pauses while the control is `touched`, and for `holdoff` after the last input.
- **`pickup`** (`absolute` only) ignores input until it crosses the followed value.
- These are the rules [surfaces §11.2](surfaces.md#112-surfaces-are-two-way-devices-and-control-input-is-state) gave helpers, unchanged.

### 4.4 Transform definitions (M8)

Every transform has a **definition**: a pure JavaScript module run in the core's sandbox ([flows §11.2](flows.md#112-expressions-and-scripts-one-language-sandboxed-by-where-code-runs)). The built-in transforms are defined this way first ([§10.3](#103-sources-transforms-and-sinks-helpers-are-transforms)), and plugins and projects add their own with the same format.

```js
export default defineTransform({
  id: "toggle",
  version: 1,
  kind: "reducer",                              // or "stateless"
  options: { initial: { type: "boolean", default: false } },
  steps: { on: ["press"] },                     // default event names, or { input: "number" }
  result: { type: "boolean" },
  events: { on: {}, off: {} },
  init: ({ options }) => options.initial,
  step: (state, { event, input, options, now }) => {
    const next = !state;
    return { state: next, value: next, events: [next ? "on" : "off"] };
  },
});
```

- **`stateless`** definitions have `compute({options}) → value` instead of `init` and `step`, with every option already evaluated.
- **A step sees** `step(state, {event, input, previous, value, followed, options, now})`: `event` is `{name, payload}` or `undefined`, `previous` is the input at the last step, `value` the cell's current value and `followed` what `follow` gives. Options arrive with their `default`s filled in. It returns `{state, value, events?, wakeAt?}`, or `undefined` for no change. A definition may add `initValue({state, options})`, the value at `init` when it isn't the state (`select` over `items`), and `follow(state, ctx)`, what following a value does (`absolute` drops its pickup); without it, the followed value becomes both state and value.
- **Pure functions only.** No host API, no clock (`now` is passed in), no randomness, no state between calls except what `step` returns. The core keeps the state. A step can return `wakeAt` (ms, scheduler time) to be stepped again with `event: undefined`.
- **Limits:** the bindings' 10 ms per call (50 ms in debug builds, as on the turn thread) and the expression memory limit. A failing step keeps the previous state and value and is reported like a binding error.
- **Native implementations are allowed** for speed, if a conformance suite runs the definition and the native code over the same inputs and requires equal states, values and events. The definition is the specification.
- **Names.** Built-ins are bare (`toggle`). A plugin's are `<plugin id>/<id>` (`io.covalence.streamdeck/ringLevel`), and a project's are `project/<slug>`. A breaking change is a new `version`, and a saved `use` may name one (`toggle@1`).
- **Plugins' and the project's** definitions are checked as they load: the module describes itself, `result`, each option and each event is a schema, and it's a reducer. A stateless one isn't supported yet. They have no native implementation, so the core steps them in the sandbox. A project's is the `transform` entity, `{id, name, slug, source}`, at `/transforms`: saving one that doesn't load is `invalid` at `source`, and one that's used can't be deleted (`409`). The project's and plugins' definitions load at startup before anything that names them; a cell whose definition isn't loaded keeps its value.
- **The test bench.** `POST /transforms/test` runs a definition that isn't saved, `{source, options?, steps}`, each step `{event?, input?, follow?, now?}` as in the conformance suites, and answers `{definition, trace, error?}`: what the module says about itself, the state, value, events and `wakeAt` after `init` and after each step, and where it stopped, `"source"`, `"init"` or a step's index. The transform editor runs it as the module, options or steps change ([§10.5](#105-the-test-bench-runs-in-the-core)).

---

## 5. Cells (M8)

A **cell** is a source with a home in the state tree. It's how a computed or accumulated value becomes state that bindings, triggers, flows and other cells can read.

| Cell | Home | Defined by |
|---|---|---|
| A variable (§6) | `vars.<slug>` | the `variable` entity's `value` |
| A control's helper | `<component's home>.controls.<id>.<name>`, or with `scope: "surface"`, `surface.<slug>.controls.<id>.helpers.<name>` | a control binding's `helpers` (bindings §5) |
| A custom connection's state | `<alias>.<path>`, or per item `<alias>.items[<key>].<path>` | the custom connection's `state` (composition §6.1) |
| A component's state | `<component's home>.<path>` | the component's `state` (composition §7.5) |

```ts
interface Cell {                      // a declared cell's own fields
  value: Source<Value>;               // a stateless source or a reducer (§4)
  to?: Sink[];                        // §7
  journal?: "full" | { sampled: Duration };   // §5.1
}
```

- **One shape for every declared value.** A variable (§6), a helper (bindings §5), a custom connection's state, and a component's state (composition §6.1, §7.5) are each a `Cell` plus where it lives: a variable adds `slug`, `schema`, `initial` and `persist`, a helper `scope`, and state is keyed by its dotted path. One editor panel serves them all. The source is nested under `value`, so a transform's options never share an object with `to` or `scope`, and a project or plugin transform can have options by any name. A helper in the shape before this, with its reducer's options beside its own fields or a name in `as`, is `invalid`, and so is custom connection state as a tree of sources.
- **A declared value with no `value` is writable,** with `schema` and `initial`. A variable is written by flows; a custom connection's or a component's state only by the flows that custom connection or component owns (`set` on `state.<path>`, flows §2.1), and anything else that sets it is `readOnly`.

### 5.1 Writing
- **A cell's value is state.** A change is journaled as a `state.patch` with origin `{core: "dataflow"}`, `cause` → the latest entry among its reads that changed (or the event that stepped it), so `why` on anything that read a cell reaches the input that moved it.
- **Read-only.** Only the core writes a cell. A `set` step on one is a save error (`readOnly`).
- **Problems.** A cell's last failure (`cycle`, an expression's code, `unsupported`) is served at `GET /cells/problems` as `[{cell, code, message}]`, `cell` being its identity (§5.4).
- **Quality.** A cell is `stale` while any value it read is stale, and `unknown` until it first has a value.
- **High-rate cells** may set `journal: {sampled: "100ms"}`: every value is applied to state, but the journal keeps the latest per interval, with a final entry when it settles. This answers state spec open question 4 for cells and fader input.

### 5.2 Persistence
- **A reducer's state travels with its value.** `step` returns a `state` and a `value`, and they aren't always the same: `select` over `items` keeps an index and gives the item, `velocity` keeps recent samples and gives a rate, `absolute` with `pickup` keeps whether it has picked up. A cell's `state.patch` op carries both: `{path, value, reducer: {state, wakeAt?}}`. `reducer.state` is left out when it equals `value`, which covers `toggle`, `counter` and `latch`. `wakeAt` is the pending wake (§4.4), in scheduler time. The op's `reducer` also names the definition, `transform: "toggle@1"`, so a cell resuming from its leaf can apply the kept-state rule (§5.4). The tree keeps `reducer` as metadata on the cell's leaf (state spec §1.3). Expressions don't see it, and `GET /state` shows it only with `?reducers=true`.
- **Stateless cells** are recomputed from current state after a restart or a failover.
- **Reducers restart from `init`,** unless their home is a variable with `persist: true` (§6). A persisted variable keeps its value and its `reducer` metadata in `state_cache`, and both are restored before any trigger is armed. The kept-state rule (§5.4) decides whether they still fit the definition that loads.
- **On failover, the replicated patches are enough to resume; there is no separate checkpoint** ([state spec §7.3](state-and-event-log.md#73-execution-model-one-turn-thread-writes-state)). The standby applies cell patches as it applies any other, and never steps a reducer. On promotion (state spec §4):
  - each reducer resumes from its leaf's `reducer.state`, or its value when there's none, and its `wakeAt` is re-armed. Both nodes share the time source ([state spec §7.4](state-and-event-log.md#74-redundancy-and-failover-in-three-levels-designed-not-built)), so a wake that's already past fires in the first turn.
  - stateless cells are evaluated once against the replicated state. A difference is journaled like any change, with `cause` → the `node.role` entry.
  - `follow` and `holdoff` start clear. Control input starts released (state spec §4), so nothing is `touched`, and a hold-off that was running is treated as over.
  - **sinks don't fire on promotion,** as they don't at load (§7). The new leader's first action from a sink is for the first change after it took over.
- **A sampled cell** (§5.1) resumes from its last journaled sample, at most one interval old, with the state from the same entry. A cell that `follow`s its device is back in step at the device's next change.
- **A standby that falls further behind than the in-memory window** (state spec §2.4) can't catch up from disk, which has no derived entries. It takes a fresh state snapshot from the leader, cells and `reducer` metadata included, and then follows the live stream.

### 5.3 The graph and the scheduler turn
- **Every reactive source is a node** in one graph: cells, display bindings, `show` fields, state triggers, `waitUntil` steps and sinks. Edges are read sets, replaced after each evaluation.
- **One turn:**
  1. Apply the turn's patches and events (state spec §1.5).
  2. Evaluate dirty cells in dependency order; a cell's new value dirties its readers in the same turn.
  3. Then, against the settled state: resolution of shown components (surfaces §5.2), display bindings, state triggers and `waitUntil`, and sinks (§7).
- **Cycles.** A cell that would be evaluated a second time in one turn is on a cycle. Every cell on it keeps its previous value and reports `cycle`, until a later turn breaks the cycle. Saving a definition whose static reads already form a cycle is an error (`cycle`).
- **The budgets stand:** a state change to a redrawn key in under 16 ms, including any cells in between.
- **Where it runs.** The graph settles inside the state tree's turn: a writer's patch and the cells it moves are published as one dirty set, so bindings, triggers and `waitUntil` never see a cell lag its input. Events, wakes and edits start turns of their own.

### 5.4 Kept state through edits
How [state spec §7.6](state-and-event-log.md#76-editing-a-running-show)'s rule applies to cells. It's the same rule when a persisted variable is restored after a restart.

- **A cell is identified by its entity, never by its path:** a variable by its ID, and a helper by its component's ID, its binding's ID and its key in `helpers`. Renaming a variable's slug, or moving a binding to another control of its component, keeps the cell. Renaming a helper's key, or deleting and recreating its binding, makes a new one.
- **The cell keeps its value and state** when both of these hold after the edit:
  - it has the same transform: the same `use` at the same `version` (`toggle@1` is still `toggle@1`)
  - its value still validates against the transform's `result` and, for a variable, its `schema`
- **Changed options take effect from the next step,** not at the edit. A `position` whose `max` drops is clamped at its next input, and a `select` whose `items` shrink clamps its index at its next detent. So a definition must accept state made under any options it allows, and the conformance suite (§4.4) changes options between steps to check it.
- **Otherwise the cell resets** to `init`, in the turn that applies the edit. Its patch has origin `{core: "dataflow"}` and `cause` → the edit's `project.applied` entry (state spec §2.2), so `why` says "reset by Ana's edit". The same goes for a stateless cell whose new definition gives a different value.
- **An edit doesn't fire sinks.** A change whose `cause` is a `project.applied` entry is applied to state, read by bindings and triggers, and journaled, but no sink sends it. That includes a reset, so the device keeps what it had. Edits during a show never send actions on their own. When an edit will reset a cell that has sinks, the editor says so before saving: "k3's toggle will reset to off. Its sink won't send that."
- **Stateless cells and bindings** are re-evaluated in the same turn as the edit, so readers see the new definition at once.

---

## 6. Variables (M8)

Variables become a declared entity. The `vars` root stays.

```ts
interface Variable extends Partial<Cell> {   // project entity `variable`; its cell fields are a Cell's
  id: string;
  name: string;
  slug: string;                       // state: vars.<slug>
  schema?: StateSchemaNode;           // type, unit, kind (a `target` with a constraint…)
  initial?: Value;                    // a writable variable's value at load
  persist?: boolean;                  // keep the value across a restart; default false
  value?: Source<Value>;              // a computed or reducer variable: read-only
  to?: Sink[];                        // §7
  journal?: "full" | { sampled: Duration };
}
```

- **Writable** (no `value`): `set` steps and scripts write it, checked against `schema`.
- **Computed** (`value` is a stateless source) or **accumulated** (`value` is a reducer): a cell (§5), read-only.
- **Undeclared variables still work:** a `set` to a name with no entity creates the value, with a warning (`undeclaredVariable`). The editor offers to declare it.
- **`persist: true`** keeps the value, and a reducer's state (§5.2), in `state_cache` and restores it at startup, before any trigger is armed.

---

## 7. Sinks (M8)

A **sink** is where a value goes. Display binding properties are sinks into a control's outputs (bindings §1). `to` adds the other two to any cell:

```ts
type Sink =
  | { set: Ref }                                          // a writable variable
  | { action: {
      target: Source<Target>;
      constraint?: TargetConstraint;                       // when the target isn't a literal; {plugin} or {template} is checked as it fires
      action: string;
      param: string;                                       // the parameter that receives the value
      params?: { [k: string]: Source<Value> };             // the others
      rateLimit?: Duration;                                // default 20ms; the latest value wins
    } };
```

- **A sink fires when its cell's value changes,** not on every turn, not at load, not on promotion (§5.2) and not for a change made by an edit (§5.4). A `toggle` with `to: {action: {…, param: "on"}}` sends one action per flip.
- **A sink's sources see what its cell's value does:** a template's `params`, and a custom connection's `state` (§8), so a template's leaf sends to `params.ptz` of each instance.
- **`undefined` sends nothing,** so a `rules` source with no `else` value only sends while a rule matches.
- **Only the latest value is kept** while a rate limit waits, so a slow device never builds a backlog.
- **Actions from sinks** go through the output gate and the journal like any other, with origin `{core: "dataflow"}` and `cause` → the cell's patch.
- **No echo loops:** a sink doesn't fire for a change that descends, through `cause`, from its own previous action: an `action.requested` from the dataflow to the same connection and action, whose `cause` is a patch of the same cell (M8 looks back 32 links). A fader following a mixer's volume and sending it back stays quiet. The flows' loop guard (flows §8.6) is the backstop.
- **Sinks are for keeping things in step.** "When X, do A then B" is a flow.

---

## 8. Scope

What an expression or `{scope}` ref can name depends on where it's evaluated. **Nothing is inherited implicitly:** a container that needs a value from around it declares a parameter, and whoever places it binds that parameter, the way a function takes arguments.

| Name | In | Is |
|---|---|---|
| state roots | everywhere | `<alias>`, `vars`, `sys`, `surface`, `component`, `flow` |
| `trigger`, `input`, `local`, `steps`, `error`, loop `<as>` and `index` | flows | flows §3 |
| `params` | the body of a template: a custom connection, a component, a flow, and the flows they own; a shown component's `show` fields | the **own** instance's parameters ([composition §1](composition.md)). In a nested instance, the innermost one's. A free-standing flow sees only its own |
| `self` | a shown component's `controls` and `show` fields | the surface being resolved (surfaces §5.2) |
| `self` | a control binding, a helper, a child's params | `{surface, component, control}`: where it's being evaluated |
| `state` | the body of a custom connection or a component, and the flows they own | the **own** instance's declared state (composition §6.1, §7.5), read and tracked at its home |
| `parts` **(M11)** | the body of a custom connection, and the flows it owns | its parts, each a target, or a list of them with `forEach` (composition §6.8) |
| `item`, `index`, `key` | an instance's `params` and `show`, when it has `forEach` | the item this instance is for ([composition §4](composition.md)). Not inside the body |

- **`self` in `show` fields** is a name in expressions for `surface.<slug>` of the surface being resolved, and reads through it are tracked at their real paths. A connection alias can't be `self`.
- **`{ref: {scope, path}}`** names one of these where it's in scope: `params`, `self` or `item`. `params` and `self` are state, read and tracked at their real paths (`params` at the instance's home, composition §1.1); `item`, `index` and `key` are values, not state, so an expression reading them re-evaluates when the list does. A scope ref where its name isn't in scope is `notInScope` on save, and naming a param that isn't declared is `unknownParam`.
- **`params` replaces the `layer.params.<name>` shorthand** once planned in [bindings §6](bindings.md), which collided with a layer whose slug is `params`. The absolute path is `<home>.params.<name>`.
- **Placing binds parameters in the placer's scope.** A child on a page gets `params: {camera: {ref: {scope: "params", path: ["camera"]}}}`, which reads the page's `camera`; inside the component, `params.camera` is its own. The same holds at every level of nesting, and for every template kind ([composition §11.2](composition.md#112-one-template-primitive-for-three-kinds)).

---

## 9. Open questions

1. Should a transform be able to read the previous value of any source (`previous(x)`), or is that always a reducer?
2. Should `Selector<Entities>` get tags (`{tag: "foh"}`) for surfaces and components, and are tags their own entity?
3. Should sinks support `when` (only send while armed), or is a `rules` source that gives `undefined` (which sends nothing) enough?
4. Is 16 levels of cell depth a sensible limit, or should depth only be bounded by the turn budget?
5. ~~Should a component declare cells of its own, apart from any control, and under what name do its bindings read them?~~ Yes, as its `state`, read as `state` (composition §7.5).
6. **Could sinks be flows?** A sink is "when this value changes, send this action, latest wins, rate-limited": a flow with a `state` trigger, a concurrency mode that drops all but the latest, and one step. It's separate because of a run per change (§10.3). M10 measured a run per sink change on a custom connection's action (composition §11.17): runs keep up and a key still redraws in about 4 ms, but each run adds about 6 stored rows. If batching inputs (state spec §2.4) brings the store cost down, a sink could become that flow, and the primitive would go.

---

## 10. Decisions

Why dataflow has these primitives, and what was rejected. Keep these notes when the sections above change.

### 10.1 One way to give a value, one way to pick things
- **Decided:** `Source<T>` (§1) is the one shape for a value that may follow state, with one serde type, one evaluator with run-time read tracking, one typing rule and one editor widget. Sources are recognised by shape, only where the schema says so, and a reserved key commits an object to being one (§1.1). `Selector<Id>` (§2) is the one shape for picking things, resolved by one module. A dynamic target is `target: Source<Target>` plus a constraint. The old binding kinds became stateless transforms, so conditions combine with `all`, `any` and `not`.
- **Why:** "a literal, a state path or an expression" had been defined six times (binding kinds, helper options, `{expr}` parameters, `wait.for`, layer fields (now `show`), targets) and "which things" four times, each a little differently. Every new form would have had to be added to each copy, and users met a different widget for the same idea in each place. Now a new selector form or transform is available everywhere at once.
- **Rejected:**
  - *Keeping each shape local:* every form built and documented several times, and the copies drift.
  - *Expressions only:* code for everything, no forms or literal type checks in the editor, and no native fast path.
  - *A `kind` tag on every source* (`{kind: "literal", value: 3}`): every literal in every project wrapped, and noisy hand-written YAML.

### 10.2 Events are addressed by state path
- **Decided:** every event happens at a node in the state tree and has a name: `<path>:<name>` (§3), such as `surface.deck.controls.k3:press` or `flow.preService:finished`. There's one journal kind, `event`; one trigger kind, `event`, whose `EventSource` forms all reduce to a path pattern plus a context filter, served by one indexed matcher; and one payload shape. Plugins emit at a node (`at`), and flows emit `started`, `finished` and `failed`.
- **Why:** events had reached flows three ways (connection `event`, surface `control` and planned pattern triggers), each with its own matcher, journal kind and payload, and other occurrences (a flow finishing, startup, a helper's `select`) would each have needed another trigger kind. A GPIO contact and a deck key should drive the same flow. State is already addressed by path, and selectors, `why`, the timeline and subscriptions understand paths.
- **Rejected:**
  - *Separate trigger kinds plus pattern triggers:* three matchers, payloads and editors, and a fourth for each new source.
  - *Events as state* (a counter per event): payloads don't fit, and "the last press" isn't "a press".
  - *Addressing by entity ID:* IDs don't nest, so patterns over collections (`vh.outputs.*`) are impossible. The journal stores paths in ID form anyway.

### 10.3 Sources, transforms and sinks; helpers are transforms
- **Decided:** three primitives: sources, transforms (stateless, and reducers that keep a value and step on events or input changes) and sinks (a control output, a writable variable, or one action parameter, rate-limited with the latest value winning). A **cell** is a source with a home in the state tree; a reducer can only be a cell's source. Cells are evaluated in dependency order within one turn, before resolution of shown components, bindings, triggers and sinks see settled state; a cell evaluated twice in a turn is on a cycle and keeps its previous value with `cycle`. Variables are declared entities that can be computed. **A helper is a reducer on a control's binding**, and its `to` is any cell's sinks.
- **Sinks keep things in step; flows do things in order.** A sink never runs steps. "When X, do A then B" stays a flow.
- **Why:** bindings, helpers, layer `when` and `rank`, `state` triggers and `follow` were each planned with their own evaluator, options and validation, and they're the same idea: a value computed from state, sometimes with memory, sent somewhere. Helpers existed only on controls, so a GPIO contact, an OSC fader or a MIDI note couldn't use a `toggle` or a `position`, and variables could only be written by flows. Now any state can latch or drive a speed, computed variables replace "copy this into a variable" flows and show `why`, and one evaluator, graph and cycle rule replace four. The costs: the 16 ms budget covers cells between a change and a key, and every cell change is a journal patch (sampling bounds the high-rate ones).
- **Rejected:**
  - *Helpers only on controls:* a workaround for every other input, and value mappings back as a second entity.
  - *Flows for everything continuous* (`state` trigger → `set`): a run per fader movement, no rate limiting, and nothing in the state tree to say a value is computed.
  - *A node-graph dataflow with wires:* flows already chose expressions over wires for readability (flows §11.1), and sources name what they read.
- **A declared cell is one shape,** `Cell` (§5): `value`, `to` and `journal`. A variable adds where it lives and its type, a helper its `scope`, and a helper's source is nested under `value`.
- **Why:** variables and helpers were the same idea written two ways, and a helper spread its reducer's options beside `as`, `scope`, `to` and `journal`, so a project or plugin transform with an option of one of those names couldn't be a helper, and a helper had two names (`as` and its key).
- **Rejected:**
  - *Helpers as variables declared on a component, with the control named inside the reducer:* helpers would leave their binding, and with it the rules that tie them to whichever component has the control's input (surfaces §5.2.1) and their identity through a binding's move (§5.4).
  - *Custom connection state leaves as `Cell`s:* nothing needs a custom connection's state to drive a sink yet, and a leaf's `{value}` would collide with a source's `{value}` literal form (§1.1).
    - **Revised:** custom connection and component state are `Cell`s keyed by dotted path (composition §6.1, §7.5). Flat keys mean a leaf is never confused with a branch, and with one interface for every kind ([overview: Foundations](overview.md#one-interface-for-every-kind-m11-1)) every declared value takes the same shape, writable ones included.

### 10.4 Transforms are sandboxed definitions
- **Decided:** every transform has a definition (§4.4): a pure JavaScript module (`defineTransform`) with options, result type and events, and `compute` or `init` and `step`, run in the core's QuickJS under the bindings' limits, with time passed in and no host API. The built-ins are written this way first, so the definition is the specification; a native implementation is allowed when the conformance suite shows the same states, values and events. Plugins ship transforms in their manifest and projects define their own. They run in the core, so timing, replay and `why` are unaffected.
- **Why:** keeping helpers out of plugins protected timing, replay and `why`, but meant every new curve or accumulator needed a core release. Running plugin-shipped definitions in the core's sandbox keeps those guarantees.
- **The definition is the only specification,** stateless built-ins included. Their compiled expressions (§4.1) are what the editor shows and converts from, tested to agree, but they don't define the transform.
- **Rejected:** plugin-defined helpers in the plugin host; every input would cross IPC, and timing would depend on the host (plugin protocol §13.6).
- **Rejected:** *the compiled expression as the stateless transforms' specification,* as §4.1 once said: two specifications for one transform, which disagree the first time a definition's edge case isn't in the expression.

### 10.5 The test bench runs in the core
- **Decided:** the transform editor's test bench sends the module and its steps to the server, which steps it in the core's sandbox the way a cell is stepped, through the conformance suites' runner.
- **Why:** the definition is the specification (§10.4), and only the core's QuickJS, with its limits, says what it does. A bench that ran it elsewhere could pass a module the core then fails.
- **Rejected:** running it in the browser's JavaScript: no time or memory limits, and differences in number formatting and errors from QuickJS.
