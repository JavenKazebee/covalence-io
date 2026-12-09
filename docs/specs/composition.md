# Spec: Composition

- **Status:** Draft v0.3
- **Related:** [dataflow](dataflow.md), [surfaces](surfaces.md), [bindings](bindings.md), [flows](flows.md)

Users build bigger things out of smaller ones, and reuse them by giving them parameters, never by copying and editing. There is **one way to do that**: a **template** declares `params`, and an **instance** binds them (§1). It works the same for three kinds of entity:

| Kind | A template is | An instance is | Its body (§2) | Section |
|---|---|---|---|---|
| **Custom connection** | a connection built from others: "Camera" | a connection: "Camera A" | state, actions, events, owned flows, parts | §6 |
| **Component** | anything on controls, with `params`: a "Tally key", a "Camera strip", a "Camera page" | a component shown on surfaces, or a **child** inside another component | controls, bindings, children, owned flows, state, events, actions | §7, §8 |
| **Flow** | a flow with `params`: "Recorder watchdog" | a flow | steps | §9 |

**A component is whatever is on a set of controls,** at any size: one key, a strip of three, a whole page. It contains other components as children, so a page is made of strips and a strip of keys, and every level works the same way. Pages, shift layers and popovers are components **shown** on surfaces, with a rule for when (§7.3). Where a component sits in the nesting never decides when it's shown ([§11.8](#118-one-component-for-keys-strips-and-pages)).

**Instances take parameters, not overrides.** An instance can't change, add to or remove anything inside its template. Where copies may differ, the template says so with a param, which can hold a whole component or flow (§1.2). If one copy has to differ anywhere else, "Detach" turns it into a plain entity with no link back. That keeps "what does this do?" answerable from one place.

**Both kinds offer the interface every kind does** ([overview: one interface](overview.md#one-interface-for-every-kind-m11)): params in, state out, actions in, events out, and things inside: a custom connection's parts (§6.8), a component's children (§8).

**Markers.** Everything here is built ([M9](../milestones/m9-composition.md)), unless marked **(Later)**, except: lists inside a shown instance's items, owned flow instances, a plugin component's inline owned flows, and batches as one op with one undo, which wait for the project op log ([state spec §2.3](state-and-event-log.md)).

**(M11)** marks what [M11](../milestones/m11-one-interface.md) proposes, which isn't built.


---

## 1. Templates and instances

```ts
interface ParamDef extends StateSchemaNode {   // type, kind (a target with a constraint, a component, a flow…), description
  default?: Source<Value>;            // used by the template itself, and by instances that don't bind it
  required?: boolean;                 // no default and required: the template is abstract
}

interface TemplateFields {            // on a custom connection's CustomConnectionDef, a component, a flow
  params?: { [name: string]: ParamDef };
}

interface InstanceFields {            // on a connection, a component, a child (§8), a flow
  template: string;                   // the template's ID
  params?: { [name: string]: Source<Value> };  // bound in the placer's scope (dataflow §8)
  forEach?: ForEach;                  // §4
}
```

- **A template is any entity of the three kinds that declares `params`.** An instance is an entity of the same kind with `template`, plus its own identity (`id`, `name`, `slug` or `alias`) and the fields that say where it appears:
  - a component instance: `show` (§7.3)
  - a child: the controls it takes in its container (§8)
  - a flow instance: `enabled`, `owner` (§2)
  - a custom connection instance: `enabled`
- **An entity is a template or an instance, never both.** A template can't derive from another template (`templateIsInstance`). It can contain instances (§3).
- **A template is usable itself where its kind can be** (a component with `show` is shown, a custom connection connects, a flow runs), with its params' defaults. One with a `required` param and no default is **abstract**: it can only be used through instances, and using it directly is `unboundParam`.
- **A param can be like an action's param.** Its def copies that param's schema (`type`, range, `enum`, `x-choices`) and says where it came from in `x-like: {conn, action, param}`, so it's checked as the action checks it, and offered as the action's form offers it: Videohub's `route` input as a list of the router's inputs by name, not a number. The core checks the copied schema and ignores `x-like`; it's the editor's, to show the choices. One kind covers every plugin's lists ([§11.15](#1115-a-param-can-be-like-an-actions-param)).
- **Params are sources** ([dataflow §1](dataflow.md)), evaluated reactively in the placer's scope, so an instance can follow state: `camera: {ref: {root: "vars", path: ["selectedCam"]}}`. A param's value is state at `<home>.params.<name>`, where `<home>` is the instance's home (§1.1).
- **Edits that span a template and its instances are saved together** as one batch, and cells keep their values through an edit when they still fit ([state spec §7.6](state-and-event-log.md#76-editing-a-running-show)).
- **Editing a template changes every instance at once.** A change an instance can no longer satisfy (a new required param, a type an existing binding doesn't match, a control that no longer fits) is refused with `badInstance`, listing the instances.
- **One module, `covalence_core::compose`,** binds, validates and evaluates instances of every kind. The UI shows one "instance of X, with these params" panel for all of them.

### 1.1 Homes

Each instance has a home in the state tree. Its params, cells and owned flows' status are under it.

| Kind | Home | Per item (§4) |
|---|---|---|
| Custom connection | `<alias>` | `<alias>.items[<key>]` |
| Component | `component.<slug>` | `component.<slug>.items[<key>]` |
| Flow | `flow.<slug>` | `flow.<slug>.items[<key>]` |
| A child (§8) | `<container's home>.parts.<slug>` | `<container's home>.parts.<slug>.items[<key>]` |

`component` replaces the `layer` root that M5 and M8 built (§7.4).

### 1.2 Params that hold a component or a flow
A template can declare where its instances may differ by more than a value: a param of `kind: "component"` or `kind: "flow"` holds a template, and the body uses it wherever it would name one.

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

- **Where a body names a component or a flow, it can name a param instead:** `{param: <name>}` as a child's `template`, or a `call` step's `flow`.
- **The binding is an ID, given as a literal.** It doesn't follow state: `{expr: …}` or `{ref: …}` is `templateNotLiteral`. Changing which component a key is made of rebuilds its cells and flows, so it's an edit, not a value that moves during the show.
- **What's chosen must fit where it's used,** checked on save for every instance at every depth (`badInstance`):
  - a component: it has the controls the child maps, with the capabilities they need (`doesNotFit`); every param the use binds is one it declares, of a matching type (`unknownParam`, `badParam`); and its required params are all bound (`unboundParam`)
  - a flow: it has a `call` trigger, and the `call` step's inputs fit its `inputs`, as for any call (flows §8.3)
- **The instance chain names the template that was chosen** (§5), so `why` shows "Special record key, in Camera strip, camera = Cam C".
- **`recursiveTemplate` and `tooDeep` follow the bindings,** so a component can't reach itself through a param either.
- **A component's params hold a value or a component.** Nothing in a component names a flow, so `kind: "flow"` on one is `unsupported`.
- **Where it's checked:** a template's default with the template, an instance's or a child's binding with whatever binds it, and every use again when the template or the chosen component is saved: a change that breaks one is `badInstance` at `params`, naming it. A component a param holds can't be deleted (`409`, naming where it's chosen), as a template with instances can't.

---

## 2. Bodies and owned flows

- **A template's body** is the entity plus everything that belongs to it. A component embeds its bindings and children (§7, §8), and a custom connection its state, actions and events. Both own flows (by `owner`).
- **The body is evaluated once per instance,** with that instance's `params`. A component template's bindings and helpers have their cells under each instance: `<instance's home>.controls.<id>.<name>`.
- **Owned flows** are flows that belong to a component or a custom connection:

  ```ts
  interface Flow {                    // flows §1, with:
    owner?: string;                   // a component or custom connection ID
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
- **The editor doesn't say "owned".** A component or custom connection lists its flows under "Flows", a flow with an owner says "Belongs to <owner>", and the flows list shows the owner beside the flow ([§11.16](#1116-the-ui-shows-one-kind-of-flow)).
- **Free-standing flows see only their own `params`.** A free-standing flow triggered by a control event gets `trigger.component` and `trigger.instance` (§5), not the component's params. A flow that should handle every instance of a component is owned by it.

### 2.1 Params and inputs
Flows have both, with the same `ParamDef` shape, binding shape and editor:

| | `params` | `inputs` |
|---|---|---|
| Bound | where an instance is placed | each time it's invoked: `call`, a custom connection action, the API, OSC |
| Evaluated | reactively, for as long as the instance exists | once, when the run starts |
| In scope as | `params` | `input` |
| Gives | an identity and a home (§1.1) | a run, which already has a handle and a journal identity |

---

## 3. Nesting

- **A template's body can contain instances of other templates:**

  | Container | Can contain |
  |---|---|
  | Component | children: component instances on its controls, one or one per item (§8); flow instances it owns |
  | Custom connection | flow instances it owns; custom connection instances, as parts (§6.8) |
  | Flow | nothing; a flow uses others with `call` |

- **A nested instance binds its params in its container's scope.** `params` is always the innermost instance's own, so a value passes down one visible binding at a time: a "Camera strip" component's tally child gets `camera: {ref: {scope: "params", path: ["camera"]}}`, the strip's own camera.
- **No recursion.** A template that contains itself, directly or through others, can't be saved (`recursiveTemplate`). Instances nest at most 16 deep (`tooDeep`).
- **Editing a nested template** changes it everywhere it's used, at any depth, and the `badInstance` check covers every level.

### 3.1 Passing one thing, not many
- **Explicit scope means every level declares what it passes on.** A camera page that contains a camera strip that contains a tally key, where the key needs a switcher, an input and a recorder channel, has the page and the strip each declare and bind all three, though only the key uses them.
- **Bind a custom connection, not its parts.** Make "Cam B" a custom connection (§6) that holds the switcher, the input and the recorder, and pass one `camera` param down. Each level binds one value, and the key reads `target(params.camera).tally.program`. Adding an iris later changes the custom connection, not every level.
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
  - **A custom connection with `forEach`** makes each item a target (§6.4).
  - **A shown component with `forEach`** is one shown component per item, each navigated by `{component, item: key}` ([core actions §3.1](core-actions.md)): a page per camera.
  - **A child with `forEach`** is one child per item, each on the next control of its `over` selector: a key per camera, a grid of ISO values (§8.2).
  - **A flow with `forEach`** is one flow per item, each with its own runs and concurrency: a watchdog per recorder.
- **`forEach` instances nest.** Inside a per-item instance, a nested `forEach` sees its own `item`, not the outer one's. The outer item reaches it through a param.

---

## 5. Identity, validation and Detach

- **Every journal entry made inside an instance carries `instance`:**

  ```ts
  type InstanceChain = { template: string; instance: string; key?: PathSegment }[];   // outermost first
  ```

  Runs, steps, actions, cells' patches and events made inside an instance all carry it, and an event's `trigger.instance` is it. It replaces the separate `placement` field and the `<component>/<flow>` run identity planned before it.
- **The chain holds IDs, never names or values,** so a rename doesn't rewrite history and every entry stays small. The server resolves names when it answers: each link of an entry from `GET /journal` and `why` has `name` and `templateName` from the entities as they are now. One since deleted is named from the op log.
- **A run records the params it started with:** `run.started` has `params`, the owner instance's bound values at that moment (state spec §2.2). Everything a run does points back to its start, so `why` on an action shows "Tally key, camera = Cam B, in Cameras[camB]", even after the param has moved on and past the memory window. An entry outside a run (a cell's patch, a control event) shows its instances, and their param values only while the patches that set them are still in memory.
- **Filtering:** `GET /journal` and `GET /runs` take `instance=<id>`, which matches an entry with that instance anywhere in its chain, so "Cameras" gives every camera and "Cam B" gives everything inside it; `key=<key>` narrows to one item of a `forEach` instance; and `template=<id>` matches any instance of that template, at any depth. The timeline and the runs list offer both.
- **A custom connection's history is the journal filtered by its instance.** It has no run history or traffic view of its own; its actions' runs and the real devices' traffic are already there.
- **Validation** (errors block saving):
  - `badInstance`: a required param unbound, a binding whose type doesn't match the `ParamDef`, a child whose controls don't fit its template's. When a template is saved, every instance of it at every depth is checked, children included, and the error lists the ones that fail.
  - `doesNotFit` and `unmappedControl`: a child on a control without the capabilities its template's control needs, or one that leaves a control of its template unmapped (§8).
  - `unknownTemplate`, `templateIsInstance`, `recursiveTemplate`, `tooDeep`.
  - `unboundParam`: an abstract template used directly.
  - `tooMany` is reported at run time, not at save.
- **Detach** works the same for every kind. It turns an instance into a plain entity with its template's body copied in and its params left as they were bound, as sources: the template's params become the entity's own, each defaulting to the instance's binding, so the body reads `params` as before. A `forEach` instance detaches to one plain entity per current item, with each item's value written in as a literal (an expression that reads `item` is wrapped in a function that's given it). The editor warns that they won't follow the list anymore. Detach is one-way: for a flow, `POST /flows/{id}/detach` answers `{flows}`; for a component, `POST /components/{id}/detach` answers `{components, flows}`; for a custom connection, `POST /custom-connections/{id}/detach` answers `{customConnections, flows}`.
  - A template's body includes the flows it owns (§2), so each plain entity gets copies of them, with IDs and slugs of their own and itself as `owner`.
  - A single instance keeps its ID, and a custom connection its alias. A `forEach` instance is deleted, and each item becomes a new entity named `<name> <key>`; a custom connection's item gets the alias `<alias>_<key>` (the key's letters, digits and `_`), numbered if that's taken.
- **Detaching a child** copies its template into a new plain component, with no link back, and points the child at the copy, which nothing else uses. The child keeps its params and its controls. It's `POST /components/{id}/children/{slug}/detach`, answering `{component, flows}`: the copy, named `<template> for <container> <slug>`, and its copies of the template's owned flows. A child made of what a param holds (§1.2) can't be detached (`409`): the param is what to change.
- **A template with instances can't be deleted** (`409`, naming them). Detach or delete them first.

---

## 6. Custom connections

Once called a *composite* ([§11.20](#1120-composites-are-called-custom-connections)).

A **custom connection** is a connection whose definition is a project entity, not a plugin. It has an alias, state, actions and events like any other connection, so nothing downstream knows it isn't a plugin's. A **custom connection template** is also the project's own contract for a kind of thing: a component, binding or flow constrained to it works with every instance, whatever devices each one binds (§6.5).

```ts
interface CustomConnection extends TemplateFields {   // project entity `custom_connection`, at /custom-connections
  id: string; name: string; alias: string;
  enabled?: boolean;                  // default true
  state?: { [path: string]: Cell | WritableValue };   // §6.1: its state at <alias>.<path>
  connected?: Source<boolean>;        // default: every target param that's bound is connected
  actions?: { [id: string]: DeclaredAction };
  events?: { [id: string]: DeclaredEvent };
  parts?: { [slug: string]: InstanceFields };   // §6.8: custom connections inside it
  // as an instance (§1): template, params, and forEach (§6.4); its body is its template's
}
```

- **It's saved at `/custom-connections`,** with every entity's five routes, answering `{customConnection, warnings}`, and listed in `GET /connections` as a connection of plugin `core.custom`, with `template` for an instance ([§11.12](#1112-custom-connections-are-their-own-entity)). Its alias is taken from every other connection's and custom connection's, and a new connection can't take it.
- **What `target(t)` reads of it** is at `sys.connections.<id>`, as for any connection: `plugin: "core.custom"`, its `actions`, `template` for an instance, and `connected`, which is its cell. An abstract template isn't a connection: it has no alias in expressions and no state until an instance gives it one.

```ts

interface WritableValue {             // a leaf with no `value`, which the flows it owns set (§6.1)
  schema?: StateSchemaNode;           // as a variable's (dataflow §6)
  initial?: Value;
}

interface DeclaredAction {
  name?: string;
  params: JSONSchema;
  result?: JSONSchema;
  idempotent?: boolean;
  flow: string;                       // run this owned flow; the action's params are its inputs
}

interface DeclaredEvent {
  from: EventSource; event: string | string[]; filter?: Expr;   // dataflow §3.1
  payload?: Source<Value>;            // `trigger` in scope; default the source event's payload
}
```

### 6.1 State
- **Each leaf is a cell** (dataflow §5) at `<home>.<path>`, keyed by its dotted path: `"tally.program": {value: {expr: "target(params.switcher).program == params.input"}}`. A computed leaf is read-only, journaled with `cause` → what it read, and `stale` while anything it read is, and like any cell it can have sinks (`to`) and sampling (`journal`). A path is names joined by `.`, and its first segment can't be what else is at the home: `params` (the params' cells, `<alias>.params.<name>`), `flows` (owned flows' status), `items` (a `forEach` instance's) or `parts` (§6.8). A leaf can't be inside another (`tally` and `tally.program`). Each is `invalid`. A state leaf's sinks see what its value does: `params` and `state` ([§11.21](#1121-a-custom-connections-state-is-cells-keyed-by-path)).
- **A leaf with no `value` is writable,** with `schema` and `initial`, and only the flows the custom connection owns write it, with `set` on `state.<path>` (flows §2.1): a camera's last recalled preset. A `set` on `<alias>.<path>` anywhere is `readOnly`, `state.<path>` in a flow nothing with state owns is `notInScope`, and on a computed leaf it's `readOnly`. Each instance and item has its own value, at its home. It starts at `initial`, and keeps its value through an edit while the value still fits `schema`, as a cell does (dataflow §5.4); otherwise it goes back to `initial`. It isn't kept across a restart. A writable leaf has no sinks (`unsupported`), as a writable variable has none: a computed leaf that reads it can have them.
- **In scope in the body:** `params`, the instance's params; `state`, its own state at its home; and `parts`, its parts (§6.8) (dataflow §8).
- **`connected`** is a cell at `sys.connections.<id>.connected`, which is what `target(t).connected` and the UI show. By default it's whether every target param that's bound reads as connected.

### 6.2 Actions
- **`flow`:** invoking the action starts a run of that flow, which the custom connection owns (§2), with `input` = the action's params, `params` = the custom connection instance's, and `trigger` = `{kind: "action", target, call}` (**(M11)**; `conn` for `target` now, and a component's (§7.5) has `component`). The flow's `outputs` are the action's result, and a failed run is the action's error. `run.started` has `cause` → the `action.requested`, so `why` walks through the custom connection into the real device's action.
- **The flow must declare `inputs`** that accept the action's params, and `outputs` that match its `result` (flows §1). Otherwise saving the custom connection fails (`badAction`). Its concurrency mode applies, per instance.
  - It's a flow with `owner` the custom connection template and an `action` trigger (flows §1.1), which only a custom connection's flow may have, or a component's (§7.5). Each property of the action's `params` is one of its inputs, each input it requires is a required param, and each property of `result` is one of its outputs; a flow with another owner or no `action` trigger is `badAction` too.
  - It runs once per instance that runs, and for the template if it runs by itself, as `<flow>@<instance>` (§2), with its status at `<alias>.flows.<slug>`. A custom connection has no controls, so `{controls}` in its flows is `notInScope`.
  - The run's outputs are the action's result; a run that fails is the action's error, with the run's code; one that's cancelled is `cancelled`.
- **Passing an action on is a one-action flow.** An action that only passes on to another target, as `recallPreset` does to the PTZ, is an owned flow with an `action` trigger, one `action` step and, when the action declares a `result`, a `stop` that hands back the step's result. The custom connection editor edits it as one action, as the key editor edits a press (§7.2): saving it makes or updates the flow, with `inputs` and `outputs` from the action's `params` and `result`, and names it in the action. Picking a flow with more steps links to the flow editor. Its step is checked like any `action` step, with `params` (the custom connection's) and `input` (the action's params) in scope. A custom connection saved with `forward` is `invalid` (§11.17).
- **A step the gate suppresses** (simulate mode, a lock) fails the run with `suppressed`, as in any flow, and the custom connection action succeeds with no result: it did what the gate let it, as `forward` did.
- **Every action is typed like a connection's:** a step on a custom connection, or constrained to its template, is checked against the action's `params` as against a plugin's manifest.
- **Custom connection actions are `internal`** (core actions §4). The actions they cause go through the gate themselves, so simulate mode still stops the real device.

### 6.3 Events
- Each event is re-emitted at the instance's home, `<alias>:<id>` (or `<alias>.items[<key>]:<id>`), with `cause` → the event it came from. `trigger` is in scope in `filter` and `payload`.
  - `from` is any event source but `{controls}` (a custom connection has none), with `params` in scope, so `{target: {expr: "params.switcher"}}` hears the instance's own switcher. `trigger` is the source event's: `{path, event, payload, captures?, source?}`.
  - The re-emitted event has `conn` the custom connection, so `{target}` sources pick it like any connection's event, `{target: {template}}` every instance's, and the custom connection's manifest lists its events. It's made inside the custom connection's instance.
  - A custom connection never hears its own events; one that names itself in `from` is `invalid`.

### 6.4 Custom connections per item
- **Each item of a custom connection with `forEach` is a target,** with its state at `<alias>.items[<key>]`. A target is a connection with nothing within it (plugin protocol §13.9), so each item is a connection of its own:
  - **Its ID is derived:** `<instance ID>[<key>]`, the key in the state path's text form (state spec §1.1). It's the same for as long as the item's key is, and across restarts, so a variable or a journal entry that holds it keeps meaning the same camera.
  - **Its alias is its home,** `cams.items["Cam A"]`, which is what the editor shows and what `target(t).alias` reads.
  - **It's listed with the connections,** in `GET /connections`, with `item: {instance, key}`. It can't be edited, disabled or deleted itself: change the instance, or the list.
- **Each item is an instance of the template,** so `{template}` selects each item as it does a single instance (§6.5).
- **Actions and events are per item:** an action on an item's target runs with that item's `params`, and an item's events carry its key in `instance`.
- **Over `targets`, it picks plugins' connections, and custom connections by `{template}`, never its own** ([§11.4](#114-custom-connections)). A list that could pick instances of its own template, or of a template that contains its template as a part at any depth, is `recursiveTemplate` on save, and `{plugin: "core.custom"}` is `unsupported`, as it would pick the instance itself. A selector the save can't see through, such as an expression, still never picks its own template's instances: they're left out when it's listed. Each item is `{conn}`, keyed by the connection's ID, so `params: {hub: {ref: {scope: "item", path: []}}}` binds it.
- **What's built:** the instance with `forEach` lists its items whenever what the list reads changes, or over `targets`, whenever a connection comes or goes, and isn't a connection itself, though its alias is the root its items' state is under. Each item's params, state and `connected` are cells under `<alias>.items[<key>]` and at `sys.connections.<item ID>`, with `item` in scope while its params are bound; `sys.connections.<item ID>.at` says where its state is (`{conn, alias, path}`), so `target(t)` reads it there. Each item runs its template's owned flows as `<flow>@<instance>[<key>]`; when it leaves the list, its runs are cancelled with `removed`.

### 6.5 Templates as contracts
- **A constraint `{template: <id>}` accepts every instance of a custom connection template,** and each item of a `forEach` one, and nothing else ([plugin protocol §13.9](plugin-protocol.md#139-dynamic-targets)). The editor types parameters and `target(t)` from the template's actions and state, which every instance shares.
- **Different devices behind one template are bridged by the template, in the open.** Instances bind whatever devices they have; where plugins differ, the template's state expressions and owned flows handle it, for example by branching on `target(params.ptz).plugin`. `why` follows the branch to the real device.
- **Every action is declared.** A custom connection offers only the actions it lists, each an owned flow. Nothing is passed through wholesale, so the template's shape is the same whatever an instance binds.

### 6.6 Limits
- **Custom connections combine others by reference,** through target params, or by containing them as parts (§6.8). A state cycle is `cycle` (dataflow §5.3). An action that ends up invoking itself is stopped by the loop guard (flows §8.6), and calls nest at most 16 deep (`tooDeep`).
  - A custom connection action whose `action.requested` descends, through `cause`, from a request for the same action on the same custom connection fails with `loop`, and so does every action it was made inside. One made inside 16 custom connection actions already fails with `tooDeep`. A loop through an action's owned flow is blocked where the flow is triggered, as any flow's (flows §8.6).

### 6.7 Example

A template, and one instance per camera in a list:

```yaml
name: Camera
alias: camera
plugin: core.custom
config:
  params:
    ptz:      { kind: target, constraint: { plugin: io.covalence.ptzsim }, required: true }
    switcher: { kind: target, constraint: { plugin: io.covalence.switchersim }, required: true }
    input:    { type: integer, required: true }
    recorder: { kind: target, constraint: { plugin: io.covalence.recsim } }
  state:                       # keyed by path, each a Cell or writable
    tally.program: { value: { expr: "target(params.switcher).program == params.input" } }
    tally.preview: { value: { expr: "target(params.switcher).preview == params.input" } }
    recording:     { value: { expr: "target(params.recorder).recording" } }
    lastPreset:    { schema: { type: integer } }   # writable: recallPreset's flow sets state.lastPreset
  actions:
    recallPreset:
      params: { type: object, properties: { preset: { type: integer } }, required: [preset] }
      flow: 01JC0RECALL0PRESET000000000  # one action: recallPreset on params.ptz, preset = input.preset
    takeLive:
      params: { type: object }
      flow: 01JC0TAKE0LIVE0FLOW00000000   # a flow with owner: this custom connection
---
name: Cameras
alias: cams
plugin: core.custom
template: <Camera's ID>
forEach: { items: { ref: { root: vars, path: [cameraRig] } }, key: "item.name" }
params:
  ptz:      { expr: "item.ptz" }
  switcher: { ref: { root: vars, path: [switcher] } }
  input:    { expr: "item.input" }
```

`cams.items["Cam A"].tally.program` follows the switcher, and the "Cam A" item, as a target, is accepted by `{template: <Camera's ID>}`. A recorder that isn't set reads as disconnected. A rig with a second make of PTZ widens `ptz` to an unconstrained target and adds a branch on `target(params.ptz).plugin` to `recallPreset`'s flow.

### 6.8 Parts

A **part** is a custom connection instance inside another custom connection's body: a "Camera rig" with a camera per seat, a stage box with a channel per input. Parts are to custom connections what children are to components (§8).

```yaml
name: Camera rig
alias: rig
plugin: core.custom
params:
  switcher: { kind: target, constraint: { plugin: io.covalence.switchersim }, required: true }
  seats:    { type: array, required: true }       # [{ name, ptz, input }]
parts:
  cams:
    template: <Camera's ID>
    forEach: { items: { ref: { scope: params, path: [seats] } }, key: "item.name" }
    params:
      switcher: { ref: { scope: params, path: [switcher] } }
      ptz:      { expr: "item.ptz" }
      input:    { expr: "item.input" }
state:
  anyLive: { value: { expr: "parts.cams.some(c => target(c).tally.program)" } }
```

- **A part binds its params in its container's scope** (dataflow §8), so the rig passes its own switcher down, one visible binding per level (§3).
- **Each part is a custom connection.** Its ID is `<container's ID>/<slug>`, its name `<container's name>/<slug>`, and its alias its home, `rig.parts.cams` (with `forEach`, each item is `rig.parts.cams.items["Cam A"]`, ID `<container's ID>/<slug>[<key>]`). It's listed with the connections with `part: {container, slug}`, and `item` too for an item, and can't be edited, disabled or deleted itself: change the container. A part of an item of a `forEach` container is inside that item: `<container's ID>[<key>]/<slug>`.
- **Its items follow its list** as a `forEach` instance's do (§4, §6.4): the list is evaluated in the container's scope, an added seat is journaled `instance.added` with the chain down to the part, and items are never saved.
- **The container reaches its parts as targets:** `parts` is in scope in its body, `parts.<slug>` a target, `{conn}`, or with `forEach` a list of them in item order. Its state reads them, its owned flows send them actions, and its events listen to them. `parts` is at `sys.connections.<container's ID>.parts`, beside what else `target(t)` reads, so it changes as items come and go.
- **A part's actions and events are its own.** The container offers only what it declares (§6.5); nothing of a part passes through. Others can target a part directly, as any custom connection.
- **Nesting follows §3:** `recursiveTemplate`, `tooDeep` at 16, and `badInstance` for every part of every instance when a template is saved. Every journal entry made inside a part carries the chain down to it (§5).
- **Detach** copies a container with its parts left as instances. **(Later)** A part detached as a child is (§5), into a new template only it uses.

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
  state?: { [path: string]: Cell };           // §7.5: its own values, at <home>.<path>
  events?: { [id: string]: DeclaredEvent };   // §7.5: re-emitted at <home>:<id>
  actions?: { [id: string]: DeclaredAction }; // §7.5: each runs a flow it owns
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
- **An event on a control carries `component`,** the shown component that controlled it when the input arrived (surfaces §5.2), and `instance`, the chain down to the child whose control it is (§5). An event trigger `{component, controls?}` matches input on that component's controls wherever it's shown or used, so one trigger on "Tally key" covers every tally key on every page.
- **The key editor edits what a key does when pressed,** beside its look. It's a flow the component owns, made with a `press` trigger on the control and one `action` step, so every copy of the component runs it with its own `params`. Each of the action's params is fixed or follows a param of the component, and "New param like this" adds a param like that action param (§1) for the copies to set. A press flow with more than one trigger, a condition or more than one step is edited in the flow editor, and the key links to it ([§11.14](#1114-a-key-is-made-directly-and-what-it-does-when-pressed-is-edited-on-it)).
- **An instance can't add bindings** to controls its template leaves blank. A component shown over it does that (surfaces §5).

### 7.3 Showing a component

```ts
interface Show {                      // surfaces §5
  on?: Selector<SurfaceId>;           // surfaces it may appear on, (M11) made of others or not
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
  - Its list is `items`, read where the instance is placed, so not `params`, or `targets`, which can pick custom connections too: a page per camera is `{targets: {template: <Camera>}}`. A template with a child with `forEach` is `unsupported` for now (lists inside items aren't built).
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
| `{layer, controls}`, `{slot}`, `{group}` event sources; `trigger.layer` | `{component, controls}`; `trigger.component` |
| `navigate {layer}`, `POST /surfaces/{id}/current {layer}` | `{component}` |
| `/layers`, `/control-bindings` | `/components` (surfaces §9) |

### 7.5 A component's own state, events and actions

A component offers what a custom connection does (§6.1–§6.3), in the same shapes, checked by the same rules and edited in the same panels.

- **State** is `{ [path: string]: Cell }` at `<home>.<path>`, per instance: computed, a reducer, or writable by the flows the component owns (`set` on `state.<path>`). Its bindings, helpers, children's params and owned flows read it as `state`, as they read `params` (dataflow §8). A first segment that a home already uses (`params`, `controls`, `parts`, `flows`, `items`, `offset`) is `invalid`. A value of the whole component, such as "any camera on this page is live", has a home of its own rather than a helper on a control that doesn't need it.
- **Events** are `DeclaredEvent`s, re-emitted at `<home>:<id>` with the instance chain (§5), journaled with `target: {component: <ID>}` (dataflow §3). Unlike a custom connection's, `from` may be `{controls}`, the component's own, on whatever controls it's placed on. A component never hears its own events. A page hears its strips' events at their homes, and `{target: {template: <Camera strip>}}` hears every strip's, as each event's chain ends in the strip's template.
- **Actions** are `DeclaredAction`s: each runs a flow the component owns, with an `action` trigger (flows §1.1), per instance, as a custom connection's does (§6.2): `trigger` is `{kind: "action", component, call}`, and the loop guard counts them with custom connections' (§6.6). A component is a target, `{component: <ID>}`, and so is each item of a shown instance (`<ID>[<key>]`) and each child, by its identity (`<shown component's ID>/<slug>…`, §8). A step on one is typed by its template's actions, after the ones its kind takes: `scroll` is built in (§8.2). A declared action is `internal`.
- **A component is still not a connection.** It has no alias, no config and no `connected`, isn't listed with the connections, and is placed only as a child or by `show` ([§11.18](#1118-components-have-their-own-state-events-and-actions)).

```yaml
name: Camera strip
params:
  camera: { kind: target, constraint: { template: <Camera's ID> }, required: true }
state:
  mode: { schema: { enum: [tally, iris] }, initial: tally }   # writable
  live: { value: { expr: "target(params.camera).tally.program" } }
events:
  selected: { from: { controls: tally }, event: press }
actions:
  setMode:
    params: { type: object, properties: { mode: { enum: [tally, iris] } }, required: [mode] }
    flow: <owned flow: set state.mode = input.mode>
```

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
- **The list is `items` or `targets`.** `items`, `key` and a targets selector's `expr` read the container's `params`, and the list is evaluated again whenever what it reads changes, and over `targets`, whenever a connection comes or goes. A target item is `{conn}`, keyed by the connection's ID, and custom connections are targets too, so a key per camera is `{targets: {template: <Camera>}}`.
- **The child owns every control of `over`.** A binding or another child on one of them is `duplicateControl`.
- **Each item is an instance** at `<container's home>.parts.<slug>.items[<key>]`, created and ended with the list (§4), whether or not it's scrolled onto a control: its params, helpers' cells and owned flows go on while it's off. Its identity is `<child's identity>[<key>]`, and its owned flows run as `<flow>@<child's identity>[<key>]`. Nothing is saved per item.
- **Triggers see the item.** An event from one of its controls carries `item`, `index` and `key` in `trigger`, so one flow owned by the template, or one trigger on the container's controls, handles the whole grid.
- **`overflow: "scroll"`** keeps the offset at `<container's home>.parts.<slug>.offset`: the first item on a control. The shown component's `scroll` action moves it, to an offset or by some from where it is ([core actions §3.2](core-actions.md#32-on-a-component)), kept between 0 and the number of items past the controls. A list that shrinks is shown from the furthest offset that still fills its controls.

---

## 9. Flow templates

- **A flow with `params` is a template.** Its instances are flows with `template` and `params`, and their own `slug`, `enabled` and `owner`. Triggers, conditions, concurrency, inputs, outputs and steps come from the template; an instance that has any of its own is `invalid`. A template with no required param runs by itself too, with its defaults; an abstract one only runs through its instances.
- **An instance's params are cells** at `flow.<slug>.params.<name>`, and its steps, triggers and conditions read them as `params`. `run.started` records them.
- **`params` and `inputs` are different** (§2.1): params are bound once per instance and follow state, inputs are bound per run.
- **A flow instance with `forEach`** is one flow per item: `template: recorderWatchdog`, `forEach: {targets: {plugin: "io.covalence.recsim"}}`, `params: {recorder: {ref: {scope: "item", path: []}}}` watches every recorder, including ones added during the show. A target item is `{conn}`, keyed by the connection's ID. Each item runs as the flow `<instance ID>[<key>]` (the key as in a state path's brackets), at `flow.<slug>.items[<key>]`: `POST /flows/{that}/run` starts it.
- **Each instance has its own runs** and its own concurrency. `flow.<slug>.items[<key>]:failed` is one recorder's watchdog failing, and `flow.<slug>.items.*:failed` (dataflow §2) is any of them.
- **A `call` step names a flow,** or `{param}` for the flow a `flow` param holds (§1.2). Calling a flow template binds its `inputs`. Its `params` take their defaults, and calling an abstract one is `unboundParam`. A `forEach` instance is a flow per item, so a call can't name it (`notCallable`).

---

## 10. Open questions

1. ~~Should components nest?~~ Decided: yes, as children, with params bound in the outer component's scope (§8, §11.8).
2. ~~Should an instance be allowed to add bindings to controls its template leaves unbound?~~ Decided: no. A component shown over it does that.
3. ~~Do custom connections need their own run history and traffic view in the UI, or is the journal, filtered by `instance`, enough?~~ Decided: the journal filtered by `instance` (§5).
4. Should surfaces, variables and sources become template kinds? A **source template** (a `Source` with `params`) would let a configured chain, such as "audio taper with a dead zone" or "seconds remaining → `MM:SS`, amber under 60 s", be named and reused without writing a project transform in JS. Or are custom connections, components and flows enough until real projects ask?
5. ~~Is 256 the right `forEach` limit, or should it follow the turn budget, as dataflow open question 4 asks for cell depth?~~ Decided: a fixed 256 (§11.3).
6. ~~**Params that hold a template.** Should a `ParamDef` be able to hold a component, a flow or a source, so a template declares where it can vary?~~ Decided: a component or a flow (§1.2). A source waits on source templates (question 4).
7. ~~**How a `forEach` custom connection's items are targets** (§6.4).~~ Decided: each is a connection with an ID derived from the instance and the key, its home as its alias, listed with the connections (§6.4, §11.4).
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

### 11.2 One template primitive for three kinds
- **Decided:** custom connections, components and flows are all templates the same way, and one module binds, validates and evaluates instances of every kind, with one identity in the journal (`instance` chains), one `badInstance`, one Detach and one UI panel. Owned flows run per instance with its params, and free-standing flows see only their own. Flows keep `inputs` beside `params`: params are bound where an instance is placed and follow state; inputs are bound per invocation, and a run isn't an instance. There were four kinds until layers became components (§11.8).
- **Why:** M9 had planned four mechanisms (layer templates, component placements, custom connection templates, flows with inputs) that would each build their own binding, scope, evaluation, identity, validation and Detach. That's the problem sources and selectors fixed for values (dataflow §10.1): the copies drift, and users learn four editors for one idea. Built once, nesting and per-item instances work for every kind, and a new kind only needs its body defined.
- **Rejected:**
  - *Four mechanisms:* each simpler alone, every later improvement built four times.
  - *A single `template` entity with kind-specific payloads:* each kind has its own store, API and editor, and an instance must be its kind's entity anyway to appear where that kind does.
  - *Merging flow `inputs` into `params`:* every call would create an instance with a state home and a lifetime, for something that already has a run.
  - *Dropping flow templates, with a flow per item made by a custom connection that owns it* (considered for M10): the two do the same for one kind of device, but a custom connection's list can't pick custom connections (§6.4), so one watchdog over cameras and recorders would need a copy in each template; and turning connections into a custom connection only to give each a flow adds an alias and an entry per item in the connections list.
- **Decided:** an owned flow is part of its owner's body (§2), so deleting the owner deletes it, as a component's bindings go with it.
- **Why:** an owned flow has no meaning without its owner: its `params`, its `{controls}` sources and its home are the owner's.
- **Rejected:**
  - *Refusing to delete an owner that has owned flows, as a template with instances is refused (§11.6):* instances are separate entities that something else uses, but an owned flow is inside the thing being deleted, the way a binding is.
  - *Keeping them as free-standing flows:* their `{controls}` sources and `params` would name nothing.

### 11.3 One instance per item of a live list
- **Decided:** `forEach` makes one instance per item of a list or target selector (§4), keyed so a reorder doesn't reset them, created and removed with the list and journaled with `cause`, at most 256. Each item of a custom connection with `forEach` is a target. A child with `forEach` spreads its items over its container's controls (§8.2), which replaces control groups.
- **Why:** lists that change while the show runs were handled in one place only (control groups). A custom connection per camera, a page per camera or a watchdog flow per recorder would otherwise need a copy per item. Per-item instances are never saved: the entity is the one `forEach` instance and its items come from state, so the core still never edits the project.
- **Rejected:** per-item copies made by the editor; copies don't follow the list while the show runs.
- **The cap is a fixed 256.** It's there so a list bound to the wrong thing (10,000 clips rather than 6 cameras) reports `tooMany` and the show keeps running, rather than every turn stalling while thousands of instances are built.
  - *A cap set per instance:* a setting nobody needs until a real rig is over 256, and it can be added then.
  - *A cap from the turn budget:* stopping where the budget runs out would make the same project build a different number of items on a Pi and on a Mac.

### 11.4 Custom connections
- **Decided:** a custom connection is a connection (plugin `core.custom`) defined in the project, with params, state as cells, actions that each run a flow it owns (§11.17), and re-emitted events (§6). A custom connection template is the contract that a constraint names (§6.5). Nothing downstream knows it isn't a plugin's. Causation runs through it, so `why` reaches the real device, and its actions are `internal` while the actions they cause are gated themselves.
- **Why:** a "camera" on a show is several devices: PTZ from one connection, tally from the switcher, record state from a recorder, an iris from a CCU. A custom connection makes "Camera A" one target. Its template gives every camera the same shape, so one component or flow works with all of them, and devices from different plugins are bridged in the template, where users can see and change it, without writing a plugin. A custom connection's state is only as fresh as what it reads.
- **Rejected:**
  - *Aggregator plugins:* hand-written per combination, and the journal sees only the aggregator.
  - *Device interfaces that custom connections implement, with `delegate` to pass a whole interface through:* dropped with device interfaces themselves ([plugin protocol §13.9](plugin-protocol.md#139-dynamic-targets)). Without them, a template declares each action it offers, which is more typing for a custom connection that only passes a PTZ through, and keeps its shape the same whatever an instance binds.
  - *Standalone interface implementations* (an entity mapping a connection onto an interface): moot without device interfaces; a custom connection does the mapping.
  - *Targets spanning several connections* (`{conn: [a, b]}`): every place that resolves a target would merge state and route actions.
  - *Component parameters only:* every component, binding and flow repeats the wiring, and nothing can select "a camera" as one thing.
- **Each item of a `forEach` custom connection is a connection** (§6.4), with an ID derived from the instance and the key, its home as its alias, and a read-only entry in the connections list. Targets stay `{conn}` everywhere, so the gate, the journal, constraints and the editor don't learn a second kind.
  - *Items as `{conn, key}` targets:* the shape plugin protocol §13.9 rejected for plugins, for the same reasons.
  - *A random ID per item:* it would change on every restart, since items are never saved (§4), so a stored target would stop pointing at its camera.
- **A custom connection's `forEach` over `targets` picks plugins' connections only** (§6.4). Components' and flows' lists can pick custom connections.
  - *Letting it pick custom connections:* custom connections would contain custom connections, which is out of scope, and a custom connection whose list picks its own template's instances would grow an item each time it listed one.
  - **Revised:** custom connections contain custom connections as parts (§6.8, [§11.19](#1119-custom-connections-contain-custom-connections)), so a list may pick them by `{template}`. The growth is stopped where it's written: a list that could pick its own template's instances, or a template that contains it, is `recursiveTemplate`, and `{plugin: "core.custom"}` stays `unsupported`.

### 11.5 Params that hold a component or a flow
- **Decided:** a param can be `kind: "component"` or `kind: "flow"`, bound to a template's ID as a literal, and a body names it with `{param}` wherever it would name a component or a flow (§1.2). What's chosen is checked against where it's used, for every instance, on save.
- **Why:** reuse by params left Detach as the only way for one copy to differ, and Detach cuts it off from every later fix (§11.1). One camera with a different recorder shouldn't cost that. The template's author declares which parts may be swapped, so "what does this do?" is still answered by the template and the instance's params.
- **Rejected:**
  - *Overriding a part in one instance:* the overrides §11.1 rejects, one part at a time.
  - *Bindings that follow state:* a key would change what it's made of mid-show, rebuilding its cells and flows on a value change, and it couldn't be checked on save.
  - *Source params:* a source isn't a template yet (§10, question 4).
  - *Dropping flow params for a plain value and a branch* (considered for M10): the branch has to list every flow a copy might run, so adding one means editing the template, and the template's author decides the options where a flow param lets each copy bring its own.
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
- **Decided:** a component is whatever is on a set of controls, at any size, and contains other components as children (§7, §8). It replaces layers, control bindings as entities, placements, parts, control groups and layer templates (§7.4). **Containment recurses; activation doesn't.** Only components with `show` take part in resolution, by the flat rule of surfaces §5.2 (`when`, level, rank, recency); a child is on wherever its container is, and has no `when`. Bindings are embedded in their component, each keeping an `id`. A child with `forEach` spreads a list over its container's controls. Custom connections stay their own kind. The `layer` state root becomes `component`.
- **Why:** putting something on keys took seven nouns, each with its own fields, rules and editor: a binding for one key, a component for a reusable key, a placement to put it on a layer, a part to put it in another component, a layer for a page, a layer template to reuse a page, and a control group to fill keys from a list. They're one idea at different sizes. With one, users learn "a component covers controls, can contain components, takes params, and can repeat", and pages, shift layers and popovers are presets of when it's shown. Only layers and control bindings were built, so little had to be rewritten.
- **Rejected:**
  - *Keeping the seven:* every improvement (a new capability check, a scroll mode, `why` through nesting) built for each, and a key editor that changes shape with what the key happens to be.
  - *Activation by position in the tree* (a child `when`, or switch nodes as in SKAARHOJ Reactor): surfaces §11.3 rejected it, and the reasons hold. Moving a branch in the editor would change the show, and "the last mode turned on wins" or a strip under every page don't fit a tree. The tree preset (surfaces §5.3) stays a way to write `when`, not a structure resolution walks.
  - *Inline component bodies in children:* a second way to write a key beside a binding. A repeated child names a component; the editor makes one from a key in one step.
  - *Bindings and children as their own entities pointing at their container,* as `control_binding` and `placement` were: two shapes for the same thing, a plugin's component and a project's page stored differently, and one key's meaning spread across rows.
  - *Custom connections as components with no controls:* a custom connection is a device you build, targeted by actions and constraints; a component is what's on keys. Merging them would make every component a possible target.
    - **(M11)** Every component becomes a target anyway (§7.5), and the two share their state, events and actions. They still aren't merged: a custom connection has an alias and is listed and picked as a device, and a component is placed on controls and chosen by resolution ([overview: Foundations](overview.md#one-interface-for-every-kind-m11-1)).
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
- **Decided:** the offset of a child with `overflow: "scroll"` is state at `<home>.offset`, and only the `scroll` action writes it, clamped to its items (§8.2). It's the shown component's own action, as every kind takes its own ([core actions](core-actions.md)); it was `core`'s, naming the component by parameter.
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

### 11.12 Custom connections are their own entity
- **Decided:** a custom connection is a project entity, `custom_connection`, saved at `/custom-connections` with flat fields (`alias`, `params`, `state`, `connected`, `actions`), and listed with the connections as plugin `core.custom` (§6).
- **Why:** it's defined, validated, edited and deleted like the project's other entities, with batches, `badInstance` on its template and `409` on deleting a template with instances, which plugin connections have none of. Listing it with the connections keeps "nothing downstream knows it isn't a plugin's" true for pickers and targets.
- **Rejected:**
  - *A connection with `plugin: "core.custom"` and the definition in `config`:* connections are registered with the plugin host and have no update or delete, so every one of those would need a special case, and `config` would hold a second schema the connection API doesn't check.

### 11.13 One instance panel for every kind
- **Decided:** the UI edits an instance of any kind with one panel: the template it uses, a binding per param, `forEach` with its live items read from `<home>.items`, Detach, and where else the template is used. A connection param picks a connection its constraint accepts, or follows state; a component or flow param picks one by name, as its binding is a literal ID (§1.2). A template's params are edited with one params editor for all three kinds, which offers only the kinds a template of that kind can hold.
- **Why:** the model is one primitive (§11.2), so the user learns one way to bind a template, and a fix to the panel reaches every kind.
- **Rejected:**
  - *An editor per kind:* three ways to do the same thing, which would drift apart.
  - *Params as free source fields only:* a connection or a component chosen from a list is what's meant nearly every time, and an ID typed into a value field is easy to get wrong.

### 11.14 A key is made directly, and what it does when pressed is edited on it
- **Decided:** "New key" makes a one-control component, and the key editor edits a press as one action, saved as a flow the component owns (§7.1, §7.2). The flow editor still edits it, and anything more than one action.
- **Why:** a router key took a page made first, a binding to throw away, "Save as component", a param declared by hand, then a trip to the flow editor to write `params.input` into an action. Each step was a feature built for something else. An owned flow, not a free-standing one, is what a key that's placed many times needs: each copy runs it with its own params (§2).
- **Rejected:**
  - *A press action as a binding property that isn't a flow:* bindings keep state in step and never run steps (bindings spec), and a press that's a flow has runs, `why` and a journal like any other.
  - *Plugins shipping ready-made keys for each device:* every plugin would carry UI content for its actions, and a key that differs a little from the shipped one would be a copy. One editor works for every plugin's actions.
  - *A free-standing flow on `{component, controls}`, as the key editor made before:* it fires for every copy but can't read their params (§2).
  - *Removing the `{component, controls}` source* (considered for M10), since the key editor no longer makes it: it stays the one way to hear every copy of a component from outside it, such as a plugin's component the project can't add flows to, without wrapping it or filtering every control's input by `trigger.component`. A flow that needs the copy's params is owned by the component instead.

### 11.15 A param can be like an action's param
- **Decided:** one param kind copies an action param's schema and records it in `x-like` (§1). Picking from a connection's live list comes from the copied `x-choices`.
- **Why:** a param that holds a router input as a bare number shows `0` for "Camera 1", and counts outputs from 0. The plugin already says what the action's param is, so the param can say the same.
- **Rejected:**
  - *A param kind per kind of thing (an input, an output, a clip, a preset):* the list would grow with every plugin, and each would repeat what the action's schema already says.
  - *`x-like` as a live reference the core resolves:* a param would change type when a plugin updates, and a project would fail to load without the plugin. A copy keeps the project checkable on its own; `x-like` says where to look again.
  - *Plugins declaring what state each action sets, for keys that light when it's done:* it fits only actions that leave state behind, like a route, and not a cut or a recalled preset. A key's look compares state with its params, as any binding does.

### 11.16 The UI shows one kind of flow
- **Decided:** the editor calls a flow with an `owner` one of that component's or custom connection's flows, and says what it belongs to (§2). "Owned" is the spec's word, not the user's.
- **Why:** there's one flow entity, and `owner` is one field on it. A free-standing flow is in effect owned by the project. Naming owned flows as a second kind made users ask what the difference was, when the only differences are what `params` means, which keys a trigger can name, and when it's deleted.
- **Rejected:**
  - *Making the project an explicit owner:* every free-standing flow would carry an owner that says nothing, and `{controls}` and `params` would still need the real owner to mean anything.

### 11.17 What a custom connection action does is a flow
- **Decided:** every custom connection action runs a flow its custom connection owns (§6.2). One that only passes on to another target is a one-action flow, edited as one action, as a key's press is (§11.14).
- **Why:** `forward` was a one-step flow with its own shape, validation and editor, and no run, so `why` on a forwarded action had one hop fewer than on a flow action, and turning "recall the preset" into "recall, wait, open the iris" meant rewriting it. Keys already chose a flow for one action. With one shape there's one editor, and every custom connection action has a run, a status and a concurrency mode, so checks, branches per make, waits and retries are steps added to a flow that's already there.
- **Cost:** a run per call, journaled as `run.started`, a step and `run.finished`. A sink driving a custom connection action at its default 20 ms rate limit makes 50 runs a second. Measured end to end (`custom_connection_sink_load` in covalence-server), each run takes about 4 ms, runs keep up over 10 minutes, and a key still redraws in about 4 ms. The real cost is the store: a run adds about 6 stored rows to each call, so the sink writes about 700 rows a second where `forward` wrote 440, until inputs are batched (state spec §2.4).
- **Rejected:**
  - *Keeping `forward` beside flows:* two ways to say what an action does, chosen by how many steps it has today.
  - *A flow with no journaled run for one-action flows:* a flow that journals differently by its length, which is the second shape again.
  - *A suppressed step failing the custom connection action:* it would fail where `forward` succeeded, so a flow that calls the custom connection would stop at a step the gate only meant to hold back.

### 11.18 Components have their own state, events and actions
- **Decided:** a component declares state, events and actions in the shapes a custom connection uses (§7.5), and is a target, as is each item and child of it. Owned flows write its writable state; nothing else does.
- **Why:** one interface for every kind ([overview: Foundations](overview.md#one-interface-for-every-kind-m11-1)). A value of a whole component, such as "any camera on this page is live", had to sit on a helper of a control that didn't need it, or in a variable shared by every instance (dataflow §9, question 5). A strip couldn't be told "show iris" by a flow on another deck, or say "my camera was picked" as one event. The shapes are the custom connection's, so one editor and one validator serve both.
- **Rejected:**
  - *Helpers only:* a value tied to one control, and lost when that control is reassigned.
  - *Variables per component:* one value for every instance, so params can't reach it.
  - *Commanding a component through a custom connection made for it:* two things to keep in step for one, which is the drift §11.1 exists to stop.
  - *Making a component a connection when it has actions:* it would gain an alias, config and a place in the connections list it has no use for, and a component's kind would change with its fields.
  - *Journaling a component's events with `component`, the field control input uses:* a `{component, controls}` source with no `controls` would hear them as input on the component. They carry `target` instead, as a connection's carry `conn`.

### 11.19 Custom connections contain custom connections
- **Decided:** a custom connection's body can hold instances of other custom connection templates as parts, one or one per item (§6.8). Each part is a custom connection with a derived ID and its home as its alias, reached by the container as `parts`.
- **Why:** a rig is made of cameras, and a stage box of channels. With references only (§3.1), each container binds loose devices, and the rig can't give its cameras a lifetime and a home that come and go with it. Parts are to custom connections what children are to components, so nesting works the same in both kinds.
- **Rejected:**
  - *References only,* through target params: what custom connections had, which can't make the cameras the rig is made of.
  - *Parts as stored entities pointing at their container:* the shape §11.8 rejected for bindings and placements.
  - *Passing a part's actions through:* the container's shape would change with what its parts are (§6.5).
- **`parts` is read from `sys.connections.<container's ID>.parts`.** Each part is a target there, as `target(t)` reads a connection's name and plugin.
  - *`parts` as the container's `<home>.parts`:* that's where each part's own state is, `rig.parts.cams.tally.program`, so `parts.cams` would be a camera's state rather than the camera.
  - *A value given to each source when it's evaluated, as `item` is:* the container's owned flows and events would need it passed too, and a source wouldn't be re-evaluated when a seat is added.

### 11.20 Composites are called custom connections
- **Decided:** what was a *composite* is a **custom connection**: a connection the user makes, beside a plugin's. The entity becomes `custom_connection` at `/custom-connections`, its plugin `core.custom`, and its action and event types `DeclaredAction` and `DeclaredEvent`, as components declare them too. Nothing saved as `composite` is loaded, as nobody runs Covalence yet.
- **Why:** users look for it with the connections, and "composite" said how it's made rather than what it is: one more term to learn for a connection.
- **Rejected:**
  - *Keeping "composite":* a word of its own for something used exactly as a connection.
  - *"Built connection":* considered; "custom" is the plainer word for one the user made.
  - *Renaming the UI only:* the specs, API and fixtures would use a word the user never sees.

### 11.21 A custom connection's state is cells keyed by path
- **Decided:** a custom connection's `state` is `{ [path]: Cell | WritableValue }`, keyed by dotted path, replacing a tree of plain sources (§6.1). A computed leaf is a cell, with sinks and journaling, and its sources and sinks see `params` and `state`. A leaf with no `value` is writable, set only by the flows the custom connection owns with `set` on `state.<path>`; it starts at `initial`, keeps a value that still fits its `schema` through an edit, and isn't persisted. A first segment of `params`, `flows`, `items` or `parts`, and a leaf inside another, are `invalid`. Saves answer `{customConnection, warnings}`.
- **Why:** with one interface for every kind, every declared value takes one shape and one editor panel (dataflow §5). A flat key can't be read as a branch or a source, which the tree could. Values only its own flows write let a custom connection keep what it did, such as the last preset it recalled, without a variable per instance that anything could overwrite.
- **Rejected:**
  - *Keeping the tree, with `Cell`s as its leaves:* a leaf's `{value}` and a branch named `value` would be told apart only by guessing.
  - *Letting any flow set a custom connection's state:* a show's flows could then change what a connection reports about its devices, and `why` on a camera's state would lead anywhere.
  - *Persisting writable leaves, as a variable's `persist`:* nothing needs it yet; a custom connection's state describes devices that are re-read after a restart.
  - *A writable leaf with sinks:* a computed leaf that reads it does the same, as for variables.
