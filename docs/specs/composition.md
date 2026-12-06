# Spec: Composition

- **Status:** Draft v0.3
- **Related:** [dataflow](dataflow.md), [surfaces](surfaces.md), [bindings](bindings.md), [flows](flows.md)

Users build bigger things out of smaller ones, and reuse them by giving them parameters, never by copying and editing. There is **one way to do that**: a **template** declares `params`, and an **instance** binds them (§1). It works the same for two kinds of entity:

| Kind | A template is | An instance is | Its body (§2) | Section |
|---|---|---|---|---|
| **Composite connection** | a connection built from others: "Camera" | a connection: "Camera A" | state, actions, events, owned flows | §6 |
| **Component** | anything on controls, with `params`: a "Tally key", a "Camera strip", a "Camera page" | a component shown on surfaces, or a **child** inside another component | controls, bindings, children, owned flows | §7, §8 |

**A component is whatever is on a set of controls,** at any size: one key, a strip of three, a whole page. It contains other components as children, so a page is made of strips and a strip of keys, and every level works the same way. Pages, shift layers and popovers are components **shown** on surfaces, with a rule for when (§7.3). Where a component sits in the nesting never decides when it's shown ([§11.8](#118-one-component-for-keys-strips-and-pages)).

**Flows aren't templates (M10).** A flow that belongs to a composite or a component runs once per instance of it, with that instance's `params` (§2), and every flow takes values per run as `inputs` (§2.1). A flow per item is a composite with `forEach` that owns it (§9).

**Instances take parameters, not overrides.** An instance can't change, add to or remove anything inside its template. Where copies may differ, the template says so with a param, which can hold a whole component or flow (§1.2). If one copy has to differ anywhere else, "Detach" turns it into a plain entity with no link back. That keeps "what does this do?" answerable from one place.

**Markers.** Everything here is **(M9)** ([M9](../milestones/m9-composition.md)) and built, unless marked **(Later)**, except: lists inside a shown instance's items, owned flow instances, a plugin component's inline owned flows, and batches as one op with one undo, which wait for the project op log ([state spec §2.3](state-and-event-log.md)).

**(M10)** marks a change [M10](../milestones/m10-fewer-shapes.md) makes, which isn't built yet. Until it lands, the code still has flow templates (`params`, `template` and `forEach` on a flow, and `kind: "flow"` params), composite actions that `forward`, and the `{component, controls}` event source.

---

## 1. Templates and instances

```ts
interface ParamDef extends StateSchemaNode {   // type, kind (a target with a constraint, a component, a flow…), description
  default?: Source<Value>;            // used by the template itself, and by instances that don't bind it
  required?: boolean;                 // no default and required: the template is abstract
}

interface TemplateFields {            // on a composite or a component
  params?: { [name: string]: ParamDef };
}

interface InstanceFields {            // on a composite, a component or a child (§8)
  template: string;                   // the template's ID
  params?: { [name: string]: Source<Value> };  // bound in the placer's scope (dataflow §8)
  forEach?: ForEach;                  // §4
}
```

- **A template is a composite or a component that declares `params`.** An instance is an entity of the same kind with `template`, plus its own identity (`id`, `name`, `slug` or `alias`) and the fields that say where it appears:
  - a component instance: `show` (§7.3)
  - a child: the controls it takes in its container (§8)
  - a composite instance: `enabled`
- **An entity is a template or an instance, never both.** A template can't derive from another template (`templateIsInstance`). It can contain instances (§3).
- **A template is usable itself where its kind can be** (a component with `show` is shown, a composite connects), with its params' defaults. One with a `required` param and no default is **abstract**: it can only be used through instances, and using it directly is `unboundParam`.
- **A param can be like an action's param.** Its def copies that param's schema (`type`, range, `enum`, `x-choices`) and says where it came from in `x-like: {conn, action, param}`, so it's checked as the action checks it, and offered as the action's form offers it: Videohub's `route` input as a list of the router's inputs by name, not a number. The core checks the copied schema and ignores `x-like`; it's the editor's, to show the choices. One kind covers every plugin's lists ([§11.15](#1115-a-param-can-be-like-an-actions-param)).
- **Params are sources** ([dataflow §1](dataflow.md)), evaluated reactively in the placer's scope, so an instance can follow state: `camera: {ref: {root: "vars", path: ["selectedCam"]}}`. A param's value is state at `<home>.params.<name>`, where `<home>` is the instance's home (§1.1).
- **Edits that span a template and its instances are saved together** as one batch, and cells keep their values through an edit when they still fit ([state spec §7.6](state-and-event-log.md#76-editing-a-running-show)).
- **Editing a template changes every instance at once.** A change an instance can no longer satisfy (a new required param, a type an existing binding doesn't match, a control that no longer fits) is refused with `badInstance`, listing the instances.
- **One module, `covalence_core::compose`,** binds, validates and evaluates instances of every kind. The UI shows one "instance of X, with these params" panel for all of them.

### 1.1 Homes

Each instance has a home in the state tree. Its params, cells and owned flows' status are under it.

| Kind | Home | Per item (§4) |
|---|---|---|
| Composite | `<alias>` | `<alias>.items[<key>]` |
| Component | `component.<slug>` | `component.<slug>.items[<key>]` |
| A child (§8) | `<container's home>.parts.<slug>` | `<container's home>.parts.<slug>.items[<key>]` |

`component` replaces the `layer` root that M5 and M8 built (§7.4).

### 1.2 Params that hold a component
A component template can declare where its instances may differ by more than a value: a param of `kind: "component"` holds a component, and the body uses it wherever it would name one.

```yaml
name: Camera strip
params:
  camera:    { kind: target, constraint: { template: <Camera's ID> }, required: true }
  recordKey: { kind: component, default: <Record key's ID> }
children:
  rec:
    template: { param: recordKey }
    params: { camera: { ref: { scope: params, path: [camera] } } }
    controls: { key: rec }
```

Cam C's strip binds `recordKey` to another component. It keeps every later fix to "Camera strip", and only its record key differs.

- **Where a body names a component, it can name a param instead:** `{param: <name>}` as a child's `template`.
- **The binding is an ID, given as a literal.** It doesn't follow state: `{expr: …}` or `{ref: …}` is `templateNotLiteral`. Changing which component a key is made of rebuilds its cells and flows, so it's an edit, not a value that moves during the show.
- **What's chosen must fit where it's used,** checked on save for every instance at every depth (`badInstance`): it has the controls the child maps, with the capabilities they need (`doesNotFit`); every param the use binds is one it declares, of a matching type (`unknownParam`, `badParam`); and its required params are all bound (`unboundParam`).
- **The instance chain names the template that was chosen** (§5), so `why` shows "Special record key, in Camera strip, camera = Cam C".
- **`recursiveTemplate` and `tooDeep` follow the bindings,** so a component can't reach itself through a param either.
- **A param holds a value, a target or a component.** **(M10)** `kind: "flow"` is `unsupported` on every template: a flow that should differ per instance branches on a param (§11.5).
- **Where it's checked:** a template's default with the template, an instance's or a child's binding with whatever binds it, and every use again when the template or the chosen component is saved: a change that breaks one is `badInstance` at `params`, naming it. A component a param holds can't be deleted (`409`, naming where it's chosen), as a template with instances can't.

---

## 2. Bodies and owned flows

- **A template's body** is the entity plus everything that belongs to it. A component embeds its bindings and children (§7, §8), and a composite its state, actions and events. Both own flows (by `owner`).
- **The body is evaluated once per instance,** with that instance's `params`. A component template's bindings and helpers have their cells under each instance: `<instance's home>.controls.<id>.<name>`.
- **Owned flows** are flows that belong to a component or a composite:

  ```ts
  interface Flow {                    // flows §1, with:
    owner?: string;                   // a component or composite ID
  }
  ```

  - In a project, they're `flow` entities with `owner`. A plugin's manifest component carries its flows inline, so a plugin can ship a component whole, and the core loads them as flows it owns.
  - They run **per instance** of their owner, children included. Their status is at `<owner's home>.flows.<slug>`, and their events at `<owner's home>.flows.<slug>:finished`.
  - Inside them, `params` is the owner instance's (dataflow §8), so an owned flow declares no `params` of its own.
  - Their event triggers name the owner's controls: `from: {controls: "key"}`, the owning component implied. `{controls}` always names controls, and in a flow with no owner it's `notInScope`.
  - **They go with their owner.** Deleting a component deletes the flows it owns, as it does its bindings; renaming its slug moves their homes.
  - An event trigger on the owner matches events from every instance, and each run belongs to the instance the event came from.
  - **A template owns them, never an instance** (`invalid` on `owner`): an instance's flows are its template's. A template runs them itself only where it's usable itself (§1): an abstract one runs them through its instances alone.
  - In `GET /runs`, an instance's run has `flow: "<flow>@<instance>"`; what identifies it is its `instance` chain, and the filters by `instance` and `template` find it (§5).
- **The editor doesn't say "owned".** A component or composite lists its flows under "Flows", a flow with an owner says "Belongs to <owner>", and the flows list shows the owner beside the flow ([§11.16](#1116-the-ui-shows-one-kind-of-flow)).
- **Free-standing flows have no `params`** **(M10)**. A free-standing flow triggered by a control event gets `trigger.component` and `trigger.instance` (§5), not the component's params. A flow that should handle every instance of a component is owned by it.

### 2.1 Params and inputs
A flow reads two kinds of value, with the same `ParamDef` shape, binding shape and editor:

| | `params` | `inputs` |
|---|---|---|
| Declared by | the flow's owner (§2) | the flow |
| Bound | where the owner's instance is placed | each time it's invoked: `call`, a composite action, the API, OSC |
| Evaluated | reactively, for as long as the instance exists | once, when the run starts |
| In scope as | `params` | `input` |
| Gives | an identity and a home (§1.1) | a run, which already has a handle and a journal identity |

**(M10)** A flow declares only `inputs`. One that needs values per instance belongs to the composite or component that has them (§11.2).

---

## 3. Nesting

- **A template's body can contain instances of other templates:**

  | Container | Can contain |
  |---|---|
  | Component | children: component instances on its controls, one or one per item (§8) |
  | Composite | **(Later)** composite instances |

  A flow isn't a template (§9): it uses others with `call`.

- **A nested instance binds its params in its container's scope.** `params` is always the innermost instance's own, so a value passes down one visible binding at a time: a "Camera strip" component's tally child gets `camera: {ref: {scope: "params", path: ["camera"]}}`, the strip's own camera.
- **No recursion.** A template that contains itself, directly or through others, can't be saved (`recursiveTemplate`). Instances nest at most 16 deep (`tooDeep`).
- **Editing a nested template** changes it everywhere it's used, at any depth, and the `badInstance` check covers every level.

### 3.1 Passing one thing, not many
- **Explicit scope means every level declares what it passes on.** A camera page that contains a camera strip that contains a tally key, where the key needs a switcher, an input and a recorder channel, has the page and the strip each declare and bind all three, though only the key uses them.
- **Bind a composite, not its parts.** Make "Cam B" a composite (§6) that holds the switcher, the input and the recorder, and pass one `camera` param down. Each level binds one value, and the key reads `target(params.camera).tally.program`. Adding an iris later changes the composite, not every level.
- **(Later)** If real projects still pass many loose values through several levels, a spread (`params: {...outer}`) would bind every param of the same name in one visible line. It isn't planned until a project needs it.

---

## 4. One instance per item

```ts
type ForEach = (
  | { items: Source<Value[]> }               // a live list: {expr: "target(vars.selectedCam).isos"}
  | { targets: Selector<Target> }            // every target the selector picks: {plugin: "io.covalence.recsim"}
) & {
  key?: Expr;                                // each item's identity; default the item, or a target's ID form
};
```

- **`forEach` makes one instance per item.** `item`, `index` and `key` are in scope while that instance's `params` are bound, and only there. Inside the body, the item is whatever param it was bound to: `params: {recorder: {expr: "item"}}`.
- **Per-item instances live at `<home>.items[<key>]`** (§1.1), so a reorder doesn't reset them, and other state can read them by key.
- **They follow the list.** An added item creates an instance, with its cells starting from `init`. A removed item ends one: its cells are dropped, and its owned flows' runs are cancelled with `removed`. Both are journaled, `instance.added` and `instance.removed` with `{instance}`, and `cause` → the patch or the domain change that changed the list.
- **They're never saved.** The entity is the one instance with `forEach`. Its items come from state each time it's loaded.
- **Each key once.** An item whose key repeats an earlier one's isn't instanced.
- **At most 256 items.** Extra items aren't instanced, and the instance reports `tooMany`: how many there are is state at `<home>.tooMany`, gone again once the list fits. The cap guards the turn budget (dataflow §5) against a list bound to the wrong thing, such as a media server's 10,000 clips; no real rig is near it.
- **Per kind:**
  - **A composite with `forEach`** makes each item a target (§6.4).
  - **A shown component with `forEach`** is one shown component per item, each navigated by `{component, item: key}` ([core actions §3.1](core-actions.md)): a page per camera.
  - **A child with `forEach`** is one child per item, each on the next control of its `over` selector: a key per camera, a grid of ISO values (§8.2).
  - **(M10) A flow per item** is a flow owned by a composite with `forEach`: each item runs it with its own `params`, runs and concurrency, as a watchdog per recorder does (§9).
- **`forEach` instances nest.** Inside a per-item instance, a nested `forEach` sees its own `item`, not the outer one's. The outer item reaches it through a param.

---

## 5. Identity, validation and Detach

- **Every journal entry made inside an instance carries `instance`:**

  ```ts
  type InstanceChain = { template: string; instance: string; key?: PathSegment }[];   // outermost first
  ```

  Runs, steps, actions, cells' patches and events made inside an instance all carry it, and an event's `trigger.instance` is it. It replaces the separate `placement` field and the `<component>/<flow>` run identity planned before it.
- **The chain holds IDs, never names or values,** so a rename doesn't rewrite history and every entry stays small. The server resolves names when it answers: each link of an entry from `GET /journal` and `why` has `name` and `templateName` from the entities as they are now. **(M9)** One since deleted is named from the op log.
- **A run records the params it started with:** `run.started` has `params`, the owner instance's bound values at that moment (state spec §2.2). Everything a run does points back to its start, so `why` on an action shows "Tally key, camera = Cam B, in Cameras[camB]", even after the param has moved on and past the memory window. An entry outside a run (a cell's patch, a control event) shows its instances, and their param values only while the patches that set them are still in memory.
- **Filtering:** `GET /journal` and `GET /runs` take `instance=<id>`, which matches an entry with that instance anywhere in its chain, so "Cameras" gives every camera and "Cam B" gives everything inside it; `key=<key>` narrows to one item of a `forEach` instance; and `template=<id>` matches any instance of that template, at any depth. The timeline and the runs list offer both.
- **A composite's history is the journal filtered by its instance.** It has no run history or traffic view of its own; its actions' runs and the real devices' traffic are already there.
- **Validation** (errors block saving):
  - `badInstance`: a required param unbound, a binding whose type doesn't match the `ParamDef`, a child whose controls don't fit its template's. When a template is saved, every instance of it at every depth is checked, children included, and the error lists the ones that fail.
  - `doesNotFit` and `unmappedControl`: a child on a control without the capabilities its template's control needs, or one that leaves a control of its template unmapped (§8).
  - `unknownTemplate`, `templateIsInstance`, `recursiveTemplate`, `tooDeep`.
  - `unboundParam`: an abstract template used directly.
  - `tooMany` is reported at run time, not at save.
- **Detach** works the same for every kind. It turns an instance into a plain entity with its template's body copied in and its params left as they were bound, as sources: the template's params become the entity's own, each defaulting to the instance's binding, so the body reads `params` as before. A `forEach` instance detaches to one plain entity per current item, with each item's value written in as a literal (an expression that reads `item` is wrapped in a function that's given it). The editor warns that they won't follow the list anymore. Detach is one-way: for a component, `POST /components/{id}/detach` answers `{components, flows}`; for a composite, `POST /composites/{id}/detach` answers `{composites, flows}`.
  - A template's body includes the flows it owns (§2), so each plain entity gets copies of them, with IDs and slugs of their own and itself as `owner`.
  - A single instance keeps its ID, and a composite its alias. A `forEach` instance is deleted, and each item becomes a new entity named `<name> <key>`; a composite's item gets the alias `<alias>_<key>` (the key's letters, digits and `_`), numbered if that's taken.
- **Detaching a child** copies its template into a new plain component, with no link back, and points the child at the copy, which nothing else uses. The child keeps its params and its controls. It's `POST /components/{id}/children/{slug}/detach`, answering `{component, flows}`: the copy, named `<template> for <container> <slug>`, and its copies of the template's owned flows. A child made of what a param holds (§1.2) can't be detached (`409`): the param is what to change.
- **A template with instances can't be deleted** (`409`, naming them). Detach or delete them first.

---

## 6. Composite connections

A **composite** is a connection whose definition is a project entity, not a plugin. It has an alias, state, actions and events like any other connection, so nothing downstream knows it's composite. A **composite template** is also the project's own contract for a kind of thing: a component, binding or flow constrained to it works with every instance, whatever devices each one binds (§6.5).

```ts
interface Composite extends TemplateFields {   // project entity `composite`, at /composites
  id: string; name: string; alias: string;
  enabled?: boolean;                  // default true
  state?: StateSources;               // a tree of sources: its state at <alias>.<path>
  connected?: Source<boolean>;        // default: every target param that's bound is connected
  actions?: { [id: string]: CompositeAction };
  events?: { [id: string]: CompositeEvent };
  // as an instance (§1): template, params, and forEach (§6.4); its body is its template's
}
```

- **It's saved at `/composites`,** with every entity's five routes, and listed in `GET /connections` as a connection of plugin `core.composite`, with `template` for an instance ([§11.12](#1112-composites-are-their-own-entity)). Its alias is taken from every other connection's and composite's, and a new connection can't take it.
- **What `target(t)` reads of it** is at `sys.connections.<id>`, as for any connection: `plugin: "core.composite"`, its `actions`, `template` for an instance, and `connected`, which is its cell. An abstract template isn't a connection: it has no alias in expressions and no state until an instance gives it one.

```ts

type StateSources = { [segment: string]: Source<Value> | StateSources };

interface CompositeAction {
  name?: string;
  params: JSONSchema;
  result?: JSONSchema;
  idempotent?: boolean;
  flow: string;                       // run this owned flow; the action's params are its inputs
}

interface CompositeEvent {
  from: EventSource; event: string | string[]; filter?: Expr;   // dataflow §3.1
  payload?: Source<Value>;            // `trigger` in scope; default the source event's payload
}
```

### 6.1 State
- **Each leaf is a cell** (dataflow §5) at `<home>.<path>`: read-only, journaled with `cause` → what it read, and `stale` while anything it read is. A plain object is a branch; one with a source's reserved key is a leaf. `params` can't be a top-level segment: the params' cells are at `<alias>.params.<name>`.
- `params` is in scope: `tally.program: {expr: "target(params.switcher).program == params.input"}`.
- **`connected`** is a cell at `sys.connections.<id>.connected`, which is what `target(t).connected` and the UI show. By default it's whether every target param that's bound reads as connected.

### 6.2 Actions
- **`flow`:** invoking the action starts a run of that flow, which the composite owns (§2), with `input` = the action's params, `params` = the composite instance's, and `trigger` = `{kind: "action", conn, call}`. The flow's `outputs` are the action's result, and a failed run is the action's error. `run.started` has `cause` → the `action.requested`, so `why` walks through the composite into the real device's action.
- **The flow must declare `inputs`** that accept the action's params, and `outputs` that match its `result` (flows §1). Otherwise saving the composite fails (`badAction`). Its concurrency mode applies, per instance.
  - It's a flow with `owner` the composite template and an `action` trigger (flows §1.1), which only a composite's flow may have. Each property of the action's `params` is one of its inputs, each input it requires is a required param, and each property of `result` is one of its outputs; a flow with another owner or no `action` trigger is `badAction` too.
  - It runs once per instance that runs, and for the template if it runs by itself, as `<flow>@<instance>` (§2), with its status at `<alias>.flows.<slug>`. A composite has no controls, so `{controls}` in its flows is `notInScope`.
  - The run's outputs are the action's result; a run that fails is the action's error, with the run's code; one that's cancelled is `cancelled`.
- **(M10) Passing an action on is a one-action flow.** An action that only passes on to another target, as `recallPreset` does to the PTZ, is an owned flow with an `action` trigger, one `action` step and, when the action declares a `result`, a `stop` that hands back the step's result. The editor edits it as one action, as the key editor edits a press (§7.2), and links to the flow editor for anything more. Its step is checked like any `action` step, with `params` (the composite's) and `input` (the action's params) in scope. If the gate suppresses the step, the run finishes with no outputs and the composite action succeeds with no result. It replaces `forward`, which did the same without a run (§11.17).
- **Every action is typed like a connection's:** a step on a composite, or constrained to its template, is checked against the action's `params` as against a plugin's manifest.
- **Composite actions are `internal`** (core actions §4). The actions they cause go through the gate themselves, so simulate mode still stops the real device.

### 6.3 Events
- Each event is re-emitted at the instance's home, `<alias>:<id>` (or `<alias>.items[<key>]:<id>`), with `cause` → the event it came from. `trigger` is in scope in `filter` and `payload`.
  - `from` is any event source but `{controls}` (a composite has none), with `params` in scope, so `{target: {expr: "params.switcher"}}` hears the instance's own switcher. `trigger` is the source event's: `{path, event, payload, captures?, source?}`.
  - The re-emitted event has `conn` the composite, so `{target}` sources pick it like any connection's event, `{target: {template}}` every instance's, and the composite's manifest lists its events. It's made inside the composite's instance.
  - A composite never hears its own events; one that names itself in `from` is `invalid`.

### 6.4 Composites per item
- **Each item of a composite with `forEach` is a target,** with its state at `<alias>.items[<key>]`. A target is a connection with nothing within it (plugin protocol §13.9), so each item is a connection of its own:
  - **Its ID is derived:** `<instance ID>[<key>]`, the key in the state path's text form (state spec §1.1). It's the same for as long as the item's key is, and across restarts, so a variable or a journal entry that holds it keeps meaning the same camera.
  - **Its alias is its home,** `cams.items["Cam A"]`, which is what the editor shows and what `target(t).alias` reads.
  - **It's listed with the connections,** in `GET /connections`, with `item: {instance, key}`. It can't be edited, disabled or deleted itself: change the instance, or the list.
- **Each item is an instance of the template,** so `{template}` selects each item as it does a single instance (§6.5).
- **Actions and events are per item:** an action on an item's target runs with that item's `params`, and an item's events carry its key in `instance`.
- **Over `targets`, it picks plugins' connections only** ([§11.4](#114-composite-connections)): a selector that could pick a composite, `{template}` or `{plugin: "core.composite"}`, is `unsupported`. Each item is `{conn}`, keyed by the connection's ID, so `params: {hub: {ref: {scope: "item", path: []}}}` binds it.
- **What's built:** the instance with `forEach` lists its items whenever what the list reads changes, or over `targets`, whenever a connection comes or goes, and isn't a connection itself, though its alias is the root its items' state is under. Each item's params, state and `connected` are cells under `<alias>.items[<key>]` and at `sys.connections.<item ID>`, with `item` in scope while its params are bound; `sys.connections.<item ID>.at` says where its state is (`{conn, alias, path}`), so `target(t)` reads it there. Each item runs its template's owned flows as `<flow>@<instance>[<key>]`; when it leaves the list, its runs are cancelled with `removed`.

### 6.5 Templates as contracts
- **A constraint `{template: <id>}` accepts every instance of a composite template,** and each item of a `forEach` one, and nothing else ([plugin protocol §13.9](plugin-protocol.md#139-dynamic-targets-proposed)). The editor types parameters and `target(t)` from the template's actions and state, which every instance shares.
- **Different devices behind one template are bridged by the template, in the open.** Instances bind whatever devices they have; where plugins differ, the template's state expressions and owned flows handle it, for example by branching on `target(params.ptz).plugin`. `why` follows the branch to the real device.
- **Every action is declared.** A composite offers only the actions it lists, each an owned flow. Nothing is passed through wholesale, so the template's shape is the same whatever an instance binds.

### 6.6 Limits
- **Composites combine others by reference,** through target params. A state cycle is `cycle` (dataflow §5.3). An action that ends up invoking itself is stopped by the loop guard (flows §8.6), and calls nest at most 16 deep (`tooDeep`).
  - A composite action whose `action.requested` descends, through `cause`, from a request for the same action on the same composite fails with `loop`, and so does every action it was made inside. One made inside 16 composite actions already fails with `tooDeep`. A loop through an action's owned flow is blocked where the flow is triggered, as any flow's (flows §8.6).
- **(Later)** A composite contains composite instances as `parts`.

### 6.7 Example

A template, and one instance per camera in a list:

```yaml
name: Camera
alias: camera
plugin: core.composite
config:
  params:
    ptz:      { kind: target, constraint: { plugin: io.covalence.ptzsim }, required: true }
    switcher: { kind: target, constraint: { plugin: io.covalence.switchersim }, required: true }
    input:    { type: integer, required: true }
    recorder: { kind: target, constraint: { plugin: io.covalence.recsim } }
  state:
    tally:
      program: { expr: "target(params.switcher).program == params.input" }
      preview: { expr: "target(params.switcher).preview == params.input" }
    recording: { expr: "target(params.recorder).recording" }
  actions:
    recallPreset:
      params: { type: object, properties: { preset: { type: integer } }, required: [preset] }
      flow: 01JC0RECALL0PRESET000000000  # one action: recallPreset on params.ptz, preset = input.preset
    takeLive:
      params: { type: object }
      flow: 01JC0TAKE0LIVE0FLOW00000000   # a flow with owner: this composite
---
name: Cameras
alias: cams
plugin: core.composite
template: <Camera's ID>
forEach: { items: { ref: { root: vars, path: [cameraRig] } }, key: "item.name" }
params:
  ptz:      { expr: "item.ptz" }
  switcher: { ref: { root: vars, path: [switcher] } }
  input:    { expr: "item.input" }
```

`cams.items["Cam A"].tally.program` follows the switcher, and the "Cam A" item, as a target, is accepted by `{template: <Camera's ID>}`. A recorder that isn't set reads as disconnected. A rig with a second make of PTZ widens `ptz` to an unconstrained target and adds a branch on `target(params.ptz).plugin` to `recallPreset`'s flow.

---

## 7. Components

A **component** is whatever is on a set of controls: what they look like, how their input is shaped, and what they do, with parameters. One key, a strip of three keys and a whole page are all components, and bigger ones are made of smaller ones (§8). A component **shown** on surfaces is a page, a shift layer or a popover, by its `show` (§7.3). Plugins ship components as content with no code ([plugin protocol §13.6](plugin-protocol.md#136-device-drivers-are-plugins-the-core-performs-hardware-io)), replacing manifest `presets`.

```ts
interface Component extends TemplateFields {   // project entity `component`, or manifest `components`
  id: string;
  name: string;
  slug: string;                       // home: component.<slug> (§1.1)
  controls: ControlSpec[];            // the controls it covers: a page's keys, or a key's one control
  bindings?: ControlBinding[];        // bindings §1: a control's look, helpers, gestures and input
  children?: { [slug: string]: Child };   // §8: components on some of its controls
  show?: Show;                        // §7.3: shown on surfaces; absent, it's only used inside others
  // as an instance (§1): template, params, and with `show`, forEach
}

interface ControlSpec {               // was a layer's LayerControl and a component's slot
  id: string;                         // shown: matches a ControlDef.id on the surfaces it fits; used: a name, "key"
  at?: Placement;                     // where the editor draws it
  inputs?: InputKind[];               // capabilities it needs the control to have
  outputs?: OutputKind[];
}
```

### 7.1 Controls and bindings
- **A component lists the controls it covers,** at most 256, with unique IDs (`duplicateControl`). A shown component's control IDs are the surface's, and it fits a surface that has them all with the capabilities listed (surfaces §5.4). A component used as a child names its own ("key", "tally"), and its container maps them onto its controls (§8).
- **Each control is covered once:** by one binding, or by one child (`duplicateControl`). A control with neither is blank and ignores input.
- **Bindings are embedded** in their component, each with its own `id` and `control` (bindings §1), so a helper's cell keeps its identity when the binding moves to another control (dataflow §5.4). A binding's properties must be outputs its control declares (`noOutput`).
- **Helpers are cells under the component's home:** `<home>.controls.<control>.<name>`, so each instance has its own. With `scope: "surface"` they're at the surface instead (surfaces §4.3).
- **The key editor shows the chain** for a key inside a child: "Tally key, camera = Cam B, in Camera strip, in Cameras". That answers "what does this key do?" from one place. "New key" makes a one-control component (`key`: momentary, with an image) to bind and place on pages, and "Save as component" turns a key's binding on a page into one and puts a child in its place ([§11.14](#1114-a-key-is-made-directly-and-what-it-does-when-pressed-is-edited-on-it)).

### 7.2 Owned flows and events
- **Owned flows run per instance,** children included (§2). Their event triggers name the component's own controls: `from: {controls: "key"}`.
- **An event on a control carries `component`,** the shown component that controlled it when the input arrived (surfaces §5.2), and `instance`, the chain down to the child whose control it is (§5). A flow the component owns hears its controls with `{controls}` wherever the component is shown or used, so one flow on "Tally key" covers every tally key on every page, each run with its copy's `params`. **(M10)** There's no `{component, controls}` source: a flow the component doesn't own hears a control through its surface, `{surface, controls}`, and reads `trigger.component` (§11.18).
- **The key editor edits what a key does when pressed,** beside its look. It's a flow the component owns, made with a `press` trigger on the control and one `action` step, so every copy of the component runs it with its own `params`. Each of the action's params is fixed or follows a param of the component, and "New param like this" adds a param like that action param (§1) for the copies to set. A press flow with more than one trigger, a condition or more than one step is edited in the flow editor, and the key links to it ([§11.14](#1114-a-key-is-made-directly-and-what-it-does-when-pressed-is-edited-on-it)).
- **An instance can't add bindings** to controls its template leaves blank. A component shown over it does that (surfaces §5).

### 7.3 Showing a component

```ts
interface Show {                      // surfaces §5
  on?: Selector<SurfaceId>;           // surfaces or surface groups it may appear on
  when?: When;                        // default { nav: "main" }
  level?: "under" | "normal" | "over";   // default "normal"
  rank?: Source<number>;              // within the level; default 0
  cascade?: "replace" | "through";    // default "replace"
}
```

- **Only components with `show` are candidates** in resolution (surfaces §5.2): for each surface and control, the shown component that wins controls it, sets its look and gets its input. That's the rule M8 built for layers, unchanged.
- **A child is on wherever its container is.** Children have no `show`. Whether a key is visible is decided once, by the shown component it's in, never by where it sits in the nesting ([§11.8](#118-one-component-for-keys-strips-and-pages)).
- **`show` belongs to the entity, never to its template.** A template with `show` is shown itself, with its params' defaults, and each instance with `show` is shown as it says. A component used as a child is used, whatever `show` it has itself.
- **A component instance entity is shown.** Children are written inside their container (§8), so a component with `template` and no `show` would appear nowhere, and is `invalid`.
- **With `forEach`,** a shown instance is one shown component per item, its `show` evaluated per item with `item` in scope, and navigated by `{component, item: key}` (§4).
  - Each item is shown as its own component: ID `<instance>[<key>]`, slug `<instance's slug>[<key>]` (what `surface.<slug>.current.<group>` and `shown` hold, as in `camPages["Cam B"]`), and home `component.<slug>.items[<key>]`, where its params, helpers' cells and owned flows' status are. The instance itself isn't a candidate.
  - Its list is `items`, read where the instance is placed, so not `params`, or `targets`, which can pick composites too: a page per camera is `{targets: {template: <Camera>}}`. A template with a child with `forEach` is `unsupported` for now (lists inside items aren't built).
  - Navigating to it without `item`, with a key the list doesn't have, or with `item` to a component without `forEach`, is `unknownItem`. An item that leaves the list stops being shown, and a navigation group it was current in is left with none.
- **The editor names shown components by their preset** (surfaces §5.3): a page, a shift layer, a popover, an overlay, a section. "Layer" survives only in those names.

### 7.4 What components replace

Components replace the `layer` and `control_binding` entities that M5 and M8 built, and the `placement`, part, `control_group` and layer template that M9 planned. Stored projects aren't migrated ([§11.8](#118-one-component-for-keys-strips-and-pages)):

| Was | Now |
|---|---|
| A `layer` | A component with `show`: `on`, `when`, `level`, `rank` and `cascade` move into it unchanged, and its `controls` stay its controls |
| A `control_binding` (`layer`, `control`) | A binding in that component's `bindings`, with its `id` and `control`, so its helpers keep their cells |
| A layer template and its instances | A component template with `show`, and instances with `show` |
| A `placement` on a layer's controls, a component's `parts` | A child (§8) |
| A component's `slots` | Its `controls` |
| A helper's `scope: "layer"` | `scope: "component"` |
| A `control_group` | A child with `forEach` and `over` (§8.2) |
| The `layer` state root, `layer.<slug>…` | `component.<slug>…` |
| `surface.<slug>.layers`, `.controls.<id>.layer`, `.look` | `surface.<slug>.shown`, `.controls.<id>.component`, `.look` naming components |
| `startLayer` on a surface | `startComponent` |
| `{layer, controls}`, `{slot}`, `{group}` event sources; `trigger.layer` | `{component, controls}`, which **(M10)** owned flows' `{controls}` replaces; `trigger.component` |
| `navigate {layer}`, `POST /surfaces/{id}/current {layer}` | `{component}` |
| `/layers`, `/control-bindings` | `/components` (surfaces §9) |

---

## 8. Children

A **child** is a component instance inside another component, on some of its controls. A key on a page, a strip on a page and a key in a strip are all children.

```ts
type Child = InstanceFields & { slug: string } & (    // template: a component's ID, or {param} (§1.2)
  | { controls: { [its: string]: string } }          // its controls → this component's controls
  | { forEach: ForEach;                              // §8.2: one child per item
      over: Selector<ControlId>;                     // this component's controls, one per item in selector order
      overflow?: "clip" | "scroll" }
);
```

- **A child takes the controls it's given.** Each of its template's controls maps to one of the container's, with at least the capabilities the template lists (`badInstance`, with `doesNotFit`); every one is mapped (`unmappedControl`). Placing a strip places everything inside it.
- **Params are bound in the container's scope** (dataflow §8), so a child on a camera page passes the page's camera on: `camera: {ref: {scope: "params", path: ["camera"]}}`.
- **A child's home** is `<container's home>.parts.<slug>`: its params, its helpers' cells under `controls`, its children, and its owned flows' status.
- **A child's identity** is `<container's ID>/<slug>`, so Cam B's tally key on the "Cameras" page is `<Cameras' ID>/camB/tally`. It's the child's `instance` in the chain (§5), named by its slug, and its owned flows run as `<flow>@<that>`. A child isn't an entity, so nothing else names it.
- **Children run on the shown component they're in** ([§11.9](#119-children-run-on-their-shown-component)). Their bindings are that component's, on the controls they're mapped to, with IDs of `<child's identity>/<binding>`; input on those controls is made inside the deepest child there. A template's owned flows run for its children on shown components only, as its params' cells are only there.
- **Children nest** at most 16 deep (§3), and a component can't contain itself (`recursiveTemplate`).
- **A child has no `show`** (§7.3), and no `when` of its own. **(Later)** If real decks need part of a page to change without a separate shown component, a child `when` would be the place, as an open question (§10, question 8).

### 8.1 Example

```yaml
name: Tally key
slug: tallyKey
params:
  camera: { kind: target, constraint: { template: <Camera's ID> }, required: true }
  label:  { type: string }
controls:
  - { id: key, inputs: [momentary], outputs: [image] }
bindings:
  - id: look
    control: key
    props:
      label: { ref: { scope: params, path: [label] } }
      background:
        use: rules
        rules:
          - { when: { expr: "target(params.camera).tally.program" }, value: "#d00" }
          - { when: { expr: "target(params.camera).tally.preview" }, value: "#0a0" }
        else: "#222"
# owned flow, a flow entity with owner: Tally key
#   triggers: [{ kind: event, from: { controls: key }, event: press }]
#   body: [{ id: pick, kind: set, path: vars.selectedCam, value: params.camera }]
---
name: Camera strip
slug: cameraStrip
params:
  camera: { kind: target, constraint: { template: <Camera's ID> }, required: true }
controls:
  - { id: tally, inputs: [momentary], outputs: [image] }
  - { id: rec,   inputs: [momentary], outputs: [image] }
children:
  tally:
    template: <Tally key's ID>
    params:
      camera: { ref: { scope: params, path: [camera] } }
      label:  { expr: "target(params.camera).name" }
    controls: { key: tally }
bindings:
  - id: rec
    control: rec
    props:
      label: REC
      background: { use: rules, rules: [{ when: { expr: "target(params.camera).recording" }, value: "#d00" }], else: "#222" }
---
name: Cameras
slug: cameras
controls: [ k0, k1, … k14 ]                # the deck's keys, as ControlSpecs
show: { when: { nav: main } }              # a page
children:
  camA: { template: <Camera strip's ID>, params: { camera: <Cam A> }, controls: { tally: k0, rec: k5 } }
  camB: { template: <Camera strip's ID>, params: { camera: <Cam B> }, controls: { tally: k1, rec: k6 } }
bindings:
  - { id: back, control: k14, props: { label: Back } }
```

### 8.2 One child per item

A child with `forEach` spreads a live list over the container's controls: a key per camera, a grid of ISO values for the selected camera, a row of router inputs. It replaces control groups.

```yaml
children:
  isos:
    template: <ISO key's ID>                       # a component with one control
    forEach: { items: { expr: "target(vars.selectedCam).iso.options" } }
    over: { region: { x: 0, y: 1, w: 5, h: 2 } }
    params: { value: { expr: "item" } }
    overflow: scroll
```

- **Each item takes the next control of `over`,** in selector order (dataflow §2). The template has exactly one control (`badInstance`), and every control `over` picks must fit it (`doesNotFit`). `over` names the container's controls, by ID or form; an expression in it is `unsupported`, so what it covers is known on save. Items beyond the controls are clipped, or scrolled with `overflow: "scroll"`. Controls with no item are blank.
- **The list is `items` or `targets`.** `items`, `key` and a targets selector's `expr` read the container's `params`, and the list is evaluated again whenever what it reads changes, and over `targets`, whenever a connection comes or goes. A target item is `{conn}`, keyed by the connection's ID, and composites are targets too, so a key per camera is `{targets: {template: <Camera>}}`.
- **The child owns every control of `over`.** A binding or another child on one of them is `duplicateControl`.
- **Each item is an instance** at `<container's home>.parts.<slug>.items[<key>]`, created and ended with the list (§4), whether or not it's scrolled onto a control: its params, helpers' cells and owned flows go on while it's off. Its identity is `<child's identity>[<key>]`, and its owned flows run as `<flow>@<child's identity>[<key>]`. Nothing is saved per item.
- **Triggers see the item.** An event from one of its controls carries `item`, `index` and `key` in `trigger`, so one flow owned by the template, or one trigger on the container's controls, handles the whole grid.
- **`overflow: "scroll"`** keeps the offset at `<container's home>.parts.<slug>.offset`: the first item on a control. The `scroll` core action moves it, to an offset or by some from where it is ([core actions §3.1](core-actions.md)), kept between 0 and the number of items past the controls. A list that shrinks is shown from the furthest offset that still fills its controls.

---

## 9. Flows aren't templates (M10)

- **A flow takes values two ways:** its owner instance's `params` (§2) and its own `inputs`, per run (§2.1). It has no `params`, `template` or `forEach` of its own; a flow with any of them is `invalid`.
- **A flow per item belongs to a composite with `forEach`.** A "Recorder" composite template with a `recorder` param owns a watchdog flow; one instance with `forEach: {targets: {plugin: "io.covalence.recsim"}}` and `params: {recorder: {ref: {scope: "item", path: []}}}` watches every recorder, including ones added during the show. Each item runs it as `<flow>@<instance>[<key>]` with its own runs and concurrency (§6.4), its status at `<alias>.items[<key>].flows.<slug>`. `<alias>.items[<key>].flows.watchdog:failed` is one recorder's watchdog failing, and `<alias>.items.*.flows.watchdog:failed` (dataflow §2) is any of them.
- **A flow that should differ per instance** branches on one of its owner's params.
- **A `call` step names a flow by ID** and binds its `inputs`.
- **What this replaces:** flow templates and their instances, a flow's `forEach`, `kind: "flow"` params and `{param}` in a `call` step, `flow.<slug>.params` and `flow.<slug>.items`, `notCallable` for a `forEach` instance, and `POST /flows/{id}/detach` (§11.2).

---

## 10. Open questions

1. ~~Should components nest?~~ Decided: yes, as children, with params bound in the outer component's scope (§8, §11.8).
2. ~~Should an instance be allowed to add bindings to controls its template leaves unbound?~~ Decided: no. A component shown over it does that.
3. ~~Do composites need their own run history and traffic view in the UI, or is the journal, filtered by `instance`, enough?~~ Decided: the journal filtered by `instance` (§5).
4. Should surfaces, variables and sources become template kinds? A **source template** (a `Source` with `params`) would let a configured chain, such as "audio taper with a dead zone" or "seconds remaining → `MM:SS`, amber under 60 s", be named and reused without writing a project transform in JS. Or are composites and components enough until real projects ask?
5. ~~Is 256 the right `forEach` limit, or should it follow the turn budget, as dataflow open question 4 asks for cell depth?~~ Decided: a fixed 256 (§11.3).
6. ~~**Params that hold a template.** Should a `ParamDef` be able to hold a component, a flow or a source, so a template declares where it can vary?~~ Decided: a component (§1.2); **(M10)** flows went with flow templates (§11.2). A source waits on source templates (question 4).
7. ~~**How a `forEach` composite's items are targets** (§6.4).~~ Decided: each is a connection with an ID derived from the instance and the key, its home as its alias, listed with the connections (§6.4, §11.4).
8. **Children that come and go.** Part of a page that changes while the rest stays (a folder in one region, Bitfocus Buttons' sections) is a separate shown component today: a section preset (surfaces §5.3). Should a child have a `when` instead? It would make visibility depend on nesting again, which §11.8 rejects, so it waits for a real deck that a shown component handles badly.

---

## 11. Decisions

Why composition works this way, and what was rejected. Keep these notes when the sections above change.

### 11.1 Reuse is by parameters, never by copying or overriding
- **Decided:** templates declare `params`, instances bind them (§1), and instances can't change, add to or remove anything in their template. Detach is the way out. `params` is always the own container's: nothing is inherited, and a value passes down one visible binding at a time, like arguments into a function call (§3).
- **Why:** "Create from template" stamped out copies that drifted: a fix to one camera's layer didn't reach the others, and nothing recorded that they were ever the same. What a key did was spread across a binding, flows and the layer's parameters. The goal is composition over inheritance, so "what does this do?" and "where does this value come from?" are answered in one hop per level. It costs more typing than inheritance; the editor fills the common case.
- **Rejected:**
  - *Copies:* drift is guaranteed, and "these are all the same" isn't recorded anywhere.
  - *Instances with overrides:* what most tools do, but every instance becomes a partial copy, and finding a value means walking a chain.
  - *Lexical inheritance of `params`* (down the layer tree, or into nested templates): values arrive from places the user can't see, and moving a layer changes its meaning.
  - *Templates derived from templates:* each level becomes a partial override, and the chain comes back.
  - *Components as plain flows and bindings with a naming convention:* nothing ties them together, so neither the editor nor a plugin can treat them as one thing.

### 11.2 One template primitive for two kinds
- **Decided:** composites and components are templates the same way, and one module binds, validates and evaluates instances of both, with one identity in the journal (`instance` chains), one `badInstance`, one Detach and one UI panel. Owned flows run per instance with its params. **(M10)** Flows aren't templates: a flow reads its owner's `params`, bound where the owner's instance is placed, and its own `inputs`, bound per invocation. A free-standing flow has no `params`. There were four kinds until layers became components (§11.8), and three until M10 dropped flow templates.
- **Why:** M9 had planned four mechanisms (layer templates, component placements, composite templates, flows with inputs) that would each build their own binding, scope, evaluation, identity, validation and Detach. That's the problem sources and selectors fixed for values (dataflow §10.1): the copies drift, and users learn four editors for one idea. Built once, nesting and per-item instances work for every kind, and a new kind only needs its body defined. **(M10)** Flow templates then duplicated what a composite that owns a flow already does, and gave flows two ways to take values and two meanings of `params`. A watchdog per recorder belongs to a "Recorder" composite, which is also where that recorder's state and actions go.
- **Rejected:**
  - *Four mechanisms:* each simpler alone, every later improvement built four times.
  - *A single `template` entity with kind-specific payloads:* each kind has its own store, API and editor, and an instance must be its kind's entity anyway to appear where that kind does.
  - *Flow templates* (built in M9, dropped in M10): `params`, `template` and `forEach` on a free-standing flow, and `kind: "flow"` params. Every rule had a flow case (homes, Detach, `notCallable`, `unboundParam` on a call), for what a composite with an owned flow already does. The cost of dropping them: a flow per item shows up as a composite in the connections list.
  - *`forEach` on a plain flow, without templates:* `item` in scope across a whole flow body, and a second way to make per-item instances beside composites.
  - *Merging flow `inputs` into `params`:* every call would create an instance with a state home and a lifetime, for something that already has a run.
- **Decided:** an owned flow is part of its owner's body (§2), so deleting the owner deletes it, as a component's bindings go with it.
- **Why:** an owned flow has no meaning without its owner: its `params`, its `{controls}` sources and its home are the owner's.
- **Rejected:**
  - *Refusing to delete an owner that has owned flows, as a template with instances is refused (§11.6):* instances are separate entities that something else uses, but an owned flow is inside the thing being deleted, the way a binding is.
  - *Keeping them as free-standing flows:* their `{controls}` sources and `params` would name nothing.

### 11.3 One instance per item of a live list
- **Decided:** `forEach` makes one instance per item of a list or target selector (§4), keyed so a reorder doesn't reset them, created and removed with the list and journaled with `cause`, at most 256. Each item of a composite with `forEach` is a target. A child with `forEach` spreads its items over its container's controls (§8.2), which replaces control groups.
- **Why:** lists that change while the show runs were handled in one place only (control groups). A composite per camera, a page per camera or a watchdog flow per recorder would otherwise need a copy per item. Per-item instances are never saved: the entity is the one `forEach` instance and its items come from state, so the core still never edits the project.
- **Rejected:** per-item copies made by the editor; copies don't follow the list while the show runs.
- **The cap is a fixed 256.** It's there so a list bound to the wrong thing (10,000 clips rather than 6 cameras) reports `tooMany` and the show keeps running, rather than every turn stalling while thousands of instances are built.
  - *A cap set per instance:* a setting nobody needs until a real rig is over 256, and it can be added then.
  - *A cap from the turn budget:* stopping where the budget runs out would make the same project build a different number of items on a Pi and on a Mac.

### 11.4 Composite connections
- **Decided:** a composite is a connection (plugin `core.composite`) defined in the project, with params, state as cells, actions that each run a flow it owns (**(M10)**; `forward` before, §11.17), and re-emitted events (§6). A composite template is the contract that a constraint names (§6.5). Nothing downstream knows it's composite. Causation runs through it, so `why` reaches the real device, and its actions are `internal` while the actions they cause are gated themselves.
- **Why:** a "camera" on a show is several devices: PTZ from one connection, tally from the switcher, record state from a recorder, an iris from a CCU. A composite makes "Camera A" one target. Its template gives every camera the same shape, so one component or flow works with all of them, and devices from different plugins are bridged in the template, where users can see and change it, without writing a plugin. A composite's state is only as fresh as what it reads.
- **Rejected:**
  - *Aggregator plugins:* hand-written per combination, and the journal sees only the aggregator.
  - *Device interfaces that composites implement, with `delegate` to pass a whole interface through:* dropped with device interfaces themselves ([plugin protocol §13.9](plugin-protocol.md#139-dynamic-targets-proposed)). Without them, a template declares each action it offers, which is more typing for a composite that only passes a PTZ through, and keeps its shape the same whatever an instance binds.
  - *Standalone interface implementations* (an entity mapping a connection onto an interface): moot without device interfaces; a composite does the mapping.
  - *Targets spanning several connections* (`{conn: [a, b]}`): every place that resolves a target would merge state and route actions.
  - *Component parameters only:* every component, binding and flow repeats the wiring, and nothing can select "a camera" as one thing.
- **Each item of a `forEach` composite is a connection** (§6.4), with an ID derived from the instance and the key, its home as its alias, and a read-only entry in the connections list. Targets stay `{conn}` everywhere, so the gate, the journal, constraints and the editor don't learn a second kind.
  - *Items as `{conn, key}` targets:* the shape plugin protocol §13.9 rejected for plugins, for the same reasons.
  - *A random ID per item:* it would change on every restart, since items are never saved (§4), so a stored target would stop pointing at its camera.
- **A composite's `forEach` over `targets` picks plugins' connections only** (§6.4). Components' and flows' lists can pick composites.
  - *Letting it pick composites:* composites would contain composites, which is out of scope, and a composite whose list picks its own template's instances would grow an item each time it listed one.

### 11.5 Params that hold a component
- **Decided:** a param can be `kind: "component"`, bound to a component's ID as a literal, and a body names it with `{param}` wherever it would name a component (§1.2). What's chosen is checked against where it's used, for every instance, on save.
- **Why:** reuse by params left Detach as the only way for one copy to differ, and Detach cuts it off from every later fix (§11.1). One camera with a different recorder shouldn't cost that. The template's author declares which parts may be swapped, so "what does this do?" is still answered by the template and the instance's params.
- **Rejected:**
  - *Overriding a part in one instance:* the overrides §11.1 rejects, one part at a time.
  - *Bindings that follow state:* a key would change what it's made of mid-show, rebuilding its cells and flows on a value change, and it couldn't be checked on save.
  - *Source params:* a source isn't a template yet (§10, question 4).
  - *Flow params* (built in M9, dropped in M10 with flow templates, §11.2): a composite action names its flow, and a key's press is a flow its component owns, so the only use left was a `call` to a flow chosen per instance, which a branch on a param does in the open.
  - *A second template for the copy that differs:* two templates to keep in step by hand, which is the drift §11.1 exists to stop.

### 11.6 Deleting a template
- **Decided:** a template with instances can't be deleted; the answer names them (§5). Nor can a component a param holds, as a default or a binding (§1.2): the children made of it would have no body either.
- **Why:** an instance without its template has no body, so it would stop doing anything, and the show would find out when a camera stopped working.
- **Rejected:**
  - *Deleting the instances with it,* as a layer takes its bindings: one delete would take out every camera.
  - *Detaching them automatically:* copies appear that nobody asked for, and nothing says they were ever the same.

### 11.7 The instance chain in the journal
- **Decided:** entries carry the chain as IDs; `run.started` records the params a run started with; the journal and the runs list filter by instance (at any depth, and by item) and by template; the server resolves names when it answers (§5).
- **Why:** "why did this fire?" has to say which camera it was, and params can follow state, so their value now isn't their value then. A run is where actions come from and it's kept on disk, so recording params once per run answers the question that matters at the cost of one field.
- **Rejected:**
  - *IDs only, with params read back from state history:* params are cells, kept only in memory (state spec §2.4), so on a Pi the answer would be gone within the hour.
  - *Params on every entry made inside an instance:* every cell patch and event made heavier, for entries whose question is rarely "with which params?".
  - *Names in the chain:* a rename would leave history naming something that no longer exists, and every entry grows.

### 11.8 One component for keys, strips and pages
- **Decided:** a component is whatever is on a set of controls, at any size, and contains other components as children (§7, §8). It replaces layers, control bindings as entities, placements, parts, control groups and layer templates (§7.4). **Containment recurses; activation doesn't.** Only components with `show` take part in resolution, by the flat rule of surfaces §5.2 (`when`, level, rank, recency); a child is on wherever its container is, and has no `when`. Bindings are embedded in their component, each keeping an `id`. A child with `forEach` spreads a list over its container's controls. Composites stay their own kind. The `layer` state root becomes `component`.
- **Why:** putting something on keys took seven nouns, each with its own fields, rules and editor: a binding for one key, a component for a reusable key, a placement to put it on a layer, a part to put it in another component, a layer for a page, a layer template to reuse a page, and a control group to fill keys from a list. They're one idea at different sizes. With one, users learn "a component covers controls, can contain components, takes params, and can repeat", and pages, shift layers and popovers are presets of when it's shown. Only layers and control bindings were built, so little had to be rewritten.
- **Rejected:**
  - *Keeping the seven:* every improvement (a new capability check, a scroll mode, `why` through nesting) built for each, and a key editor that changes shape with what the key happens to be.
  - *Activation by position in the tree* (a child `when`, or switch nodes as in SKAARHOJ Reactor): surfaces §11.3 rejected it, and the reasons hold. Moving a branch in the editor would change the show, and "the last mode turned on wins" or a strip under every page don't fit a tree. The tree preset (surfaces §5.3) stays a way to write `when`, not a structure resolution walks.
  - *Inline component bodies in children:* a second way to write a key beside a binding. A repeated child names a component; the editor makes one from a key in one step.
  - *Bindings and children as their own entities pointing at their container,* as `control_binding` and `placement` were: two shapes for the same thing, a plugin's component and a project's page stored differently, and one key's meaning spread across rows.
  - *Composites as components with no controls:* a composite is a device you build, targeted by actions and constraints; a component is what's on keys. Merging them would make every component a possible target.
  - *Keeping the `layer` root and naming:* two names for one thing in every expression, path and API.
  - *Migrating projects saved with layers:* none had been saved outside development, so the code would only ever have run on test data. A project saved before M9 doesn't load.

### 11.9 Children run on their shown component
- **Decided:** a shown component's children, at every depth, are expanded when it's saved or loaded into its own bindings, params' cells and owned flows' owners, each kept under the child's home and mapped onto the shown component's controls (§8). Resolution sees one component with its bindings, as before children. A child is identified by its container's identity and its slug, and editing a component re-expands every component that contains it, at any depth. A child with `forEach` re-expands its shown component whenever its list's items or scroll offset change, which is rare beside input and draws.
- **Why:** containment recurses and activation doesn't (§11.8), so resolution, drawing and input never need to know a key is inside a strip. Expanding once keeps the per-input path the same as for a flat page, and the slug is already the child's unique name in its container, so its identity needs no stored ID and survives a restart and a reorder.
- **Rejected:**
  - *Children as candidates in resolution of their own:* activation would depend on nesting again, which §11.8 rejects.
  - *A stored ID per child:* a second name beside the slug, kept unique by hand, for something that isn't an entity.
  - *Expanding at each input or draw:* the same result recomputed on the hot path, which has a turn budget (dataflow §5).

### 11.10 A child's scroll moves by a core action
- **Decided:** the offset of a child with `overflow: "scroll"` is state at `<home>.offset`, and only the `scroll` core action writes it, clamped to its items (§8.2).
- **Why:** paging a grid is something a key or a flow does, so it's an action like `navigate`: journaled, gated, and with the run as its origin. Clamping where it's written means a "next page" key can't scroll into nothing.
- **Rejected:**
  - *A `set` step on `component.…offset`:* `set` writes `vars` and `local` only, and opening the `component` root to it would let a flow write params and helpers' cells too.
  - *The offset as a param the container binds:* every container would need a variable to hold it, for something only the child uses.

### 11.11 Each item of a shown instance is a shown component
- **Decided:** a shown instance with `forEach` is resolved as one shown component per item, with ID `<instance>[<key>]`, slug `<instance's slug>[<key>]` and home `component.<slug>.items[<key>]`; the instance itself is never a candidate (§7.3).
- **Why:** resolution, navigation, `when: {nav}`, drawing and input already work per shown component, so an item that is one needs nothing new from them. The slug with the key in brackets reads as the item's path, so `self.current.main` and `shown` say which camera's page is up.
- **Rejected:**
  - *`current.<group>` as `{component, item}`:* every reader of `current` and `shown`, and every `when: {nav}` comparison, would learn a second shape for the rare page that repeats.
  - *The item as state the page reads, with one shown component:* two cameras' pages couldn't be up on two decks at once, and each item's helpers and owned flows would share one home.

### 11.12 Composites are their own entity
- **Decided:** a composite is a project entity, `composite`, saved at `/composites` with flat fields (`alias`, `params`, `state`, `connected`, `actions`), and listed with the connections as plugin `core.composite` (§6).
- **Why:** it's defined, validated, edited and deleted like the project's other entities, with batches, `badInstance` on its template and `409` on deleting a template with instances, which plugin connections have none of. Listing it with the connections keeps "nothing downstream knows it's composite" true for pickers and targets.
- **Rejected:**
  - *A connection with `plugin: "core.composite"` and the definition in `config`:* connections are registered with the plugin host and have no update or delete, so every one of those would need a special case, and `config` would hold a second schema the connection API doesn't check.

### 11.13 One instance panel for every kind
- **Decided:** the UI edits an instance of any kind with one panel: the template it uses, a binding per param, `forEach` with its live items read from `<home>.items`, Detach, and where else the template is used. A connection param picks a connection its constraint accepts, or follows state; a component param picks one by name, as its binding is a literal ID (§1.2). A template's params are edited with one params editor for both kinds, which offers only the kinds a template of that kind can hold.
- **Why:** the model is one primitive (§11.2), so the user learns one way to bind a template, and a fix to the panel reaches every kind.
- **Rejected:**
  - *An editor per kind:* a way per kind to do the same thing, which would drift apart.
  - *Params as free source fields only:* a connection or a component chosen from a list is what's meant nearly every time, and an ID typed into a value field is easy to get wrong.

### 11.14 A key is made directly, and what it does when pressed is edited on it
- **Decided:** "New key" makes a one-control component, and the key editor edits a press as one action, saved as a flow the component owns (§7.1, §7.2). The flow editor still edits it, and anything more than one action.
- **Why:** a router key took a page made first, a binding to throw away, "Save as component", a param declared by hand, then a trip to the flow editor to write `params.input` into an action. Each step was a feature built for something else. An owned flow, not a free-standing one, is what a key that's placed many times needs: each copy runs it with its own params (§2).
- **Rejected:**
  - *A press action as a binding property that isn't a flow:* bindings keep state in step and never run steps (bindings spec), and a press that's a flow has runs, `why` and a journal like any other.
  - *Plugins shipping ready-made keys for each device:* every plugin would carry UI content for its actions, and a key that differs a little from the shipped one would be a copy. One editor works for every plugin's actions.
  - *A free-standing flow on `{component, controls}`, as the key editor made before:* it fires for every copy but can't read their params (§2).

### 11.15 A param can be like an action's param
- **Decided:** one param kind copies an action param's schema and records it in `x-like` (§1). Picking from a connection's live list comes from the copied `x-choices`.
- **Why:** a param that holds a router input as a bare number shows `0` for "Camera 1", and counts outputs from 0. The plugin already says what the action's param is, so the param can say the same.
- **Rejected:**
  - *A param kind per kind of thing (an input, an output, a clip, a preset):* the list would grow with every plugin, and each would repeat what the action's schema already says.
  - *`x-like` as a live reference the core resolves:* a param would change type when a plugin updates, and a project would fail to load without the plugin. A copy keeps the project checkable on its own; `x-like` says where to look again.
  - *Plugins declaring what state each action sets, for keys that light when it's done:* it fits only actions that leave state behind, like a route, and not a cut or a recalled preset. A key's look compares state with its params, as any binding does.

### 11.16 The UI shows one kind of flow
- **Decided:** the editor calls a flow with an `owner` one of that component's or composite's flows, and says what it belongs to (§2). "Owned" is the spec's word, not the user's.
- **Why:** there's one flow entity, and `owner` is one field on it. A free-standing flow is in effect owned by the project. Naming owned flows as a second kind made users ask what the difference was, when the only differences are what `params` means, which keys a trigger can name, and when it's deleted.
- **Rejected:**
  - *Making the project an explicit owner:* every free-standing flow would carry an owner that says nothing, and `{controls}` and `params` would still need the real owner to mean anything.

### 11.17 What a composite action does is a flow (M10)
- **Decided:** every composite action runs a flow its composite owns (§6.2). One that only passes on to another target is a one-action flow, edited as one action, as a key's press is (§11.14).
- **Why:** `forward` was a one-step flow with its own shape, validation and editor, and no run, so `why` on a forwarded action had one hop fewer than on a flow action, and turning "recall the preset" into "recall, wait, open the iris" meant rewriting it. Keys already chose a flow for one action. With one shape there's one editor, and every composite action has a run, a status and a concurrency mode.
- **Cost:** a run per call, journaled as `run.started`, a step and `run.finished`. A sink driving a composite action at its default 20 ms rate limit makes 50 runs a second; M10 measures that against the journal and the turn budget before `forward` goes.
- **Rejected:**
  - *Keeping `forward` beside flows:* two ways to say what an action does, chosen by how many steps it has today.
  - *A flow with no journaled run for one-action flows:* a flow that journals differently by its length, which is the second shape again.

### 11.18 A component's controls are heard by its own flows (M10)
- **Decided:** there's no `{component, controls}` event source. A component's flows hear its controls with `{controls}` (§2), and any other flow hears a control through its surface, `{surface, controls}`, or its path. Events keep `component` and `instance` in their context.
- **Why:** a free-standing flow on `{component}` fired for every copy of a component but couldn't read the copy's `params`, so the key editor moved to owned flows (§11.14) and the spec already steered users away from it: two ways to hear a key, one of them a trap.
- **Rejected:**
  - *Keeping it for components a project can't add flows to, such as a plugin's:* place the plugin's component as a child of a component of your own, which owns the flow and binds the child's params. Its `{controls}` hears input on the child's controls, since the container is in the event's instance chain.
