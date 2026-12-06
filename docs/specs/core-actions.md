# Spec: The core connection

- **Status:** Draft v0.1
- **Related:** [surfaces](surfaces.md), [flows](flows.md), [plugin protocol §4](plugin-protocol.md), [dataflow](dataflow.md)

Everything Covalence itself can do (navigate a surface, inject input, scroll a list, cancel a flow) is an action, used by flows, sinks, custom connections and the API exactly as a plugin's actions are, with the same gate, journal, `why` and typing. Each is an action **of the kind it acts on**: a surface, a component or a flow is the target, as a connection is for its own actions ([overview: one interface](overview.md#one-interface-for-every-kind-m11)). A built-in connection, `core`, is there for what's system-wide.

**Markers.** **(M6)** is [M6](../milestones/m6-primitives.md). **(M7)** is [M7](../milestones/m7-surfaces-from-plugins.md). **(M11)** is [M11](../milestones/m11-one-interface.md), not built yet: a component's declared actions and surfaces made of others. **(Later)** has no milestone yet.

---

## 1. The connection (M6)

- **ID and alias `core`.** Both are reserved: no connection can take them, and `core` is reserved as a state root, so an alias can't shadow it.
- **It has no state subtree of its own.** Its state is the core's roots: `sys`, `surface`, `component`, `flow` and `vars`.
- **It always exists and is always connected.** It can't be created, edited, disabled or deleted, and it's listed with the connections in the API, marked `builtIn: true`.
- **Its manifest is served like a plugin's,** so the editor validates `core` actions, parameters and results the same way. It's listed in `GET /plugins` with the ID `core`.
- **It has no actions:** surfaces, components and flows take their own (§3). It keeps its place for a system-wide action when one is needed (a show lock, a shutdown), and a step that names one of `core`'s old actions is `unknownAction`.
- **Actions run in-process.** Built-in actions, `core`'s or a kind's, never cross the plugin host, and they answer in the same scheduler turn unless they wait for a surface to be drawn.

## 2. The thing acted on is the target

A surface, a component or a flow is a target of its own kind, `{surface: <id>}`, `{component: <id>}` or `{flow: <id>}` ([plugin protocol §13.9](plugin-protocol.md#139-dynamic-targets)), and its actions are its own.

- **It's an ID, not a slug,** so renaming a deck or a flow never breaks a step. The editor shows names and stores IDs; a literal that names nothing is `unknownTarget` on save, and at run time the step fails with `no_target`.
- **It can follow state like any target,** with the constraint `{kind}`. "Navigate the selected deck" is `navigate` on `{surface: {ref: vars.deck}}`, constrained to `{kind: "surface"}`, with `vars.deck` holding a surface ID, as "the selected camera" already is.
- **A template constrains it to its instances,** `{template: <id>}`, for a component template as for a custom connection's: "scroll the selected camera page" follows a variable holding one of the template's instances, and anything else is `no_target`.
- **Surfaces from plugins** (M7) are surfaces like any other: `navigate` targets them by surface ID, not through their provider connection.
- **Each kind's actions are served like a plugin's manifest,** in `GET /plugins` beside `core`'s, with the kind's name as the ID (`surface`, `component`, `flow`) and `kind` set, so the editor types and offers them as it does a plugin's. `POST /actions` takes `{target, action, params}` for one of them.

## 3. Actions

Each table's actions are that kind's, with no parameter naming it.

### 3.1 On a surface

| Action | Params | Result | Effect | Notes |
|---|---|---|---|---|
| `navigate` | `{group?: string = "main", component: ComponentId \| null, item?: PathSegment}` | `{component, item?}` | internal | **(M6)** As `POST /surfaces/{id}/current` (surfaces §9): answers once the surface has been sent its outputs. `component` was `layer`, and must be a shown component. Errors `unknownComponent`, `doesNotFit`, and **(M8)** `invalid` for a group that isn't a name. Idempotent. `item` picks one instance of a shown component with `forEach` ([composition §4](composition.md)); `unknownItem` if it has none by that key, if it's missing for one with `forEach`, or if it's given for one without. **(M11)** On a surface made of others, it navigates that surface's own groups (surfaces §1) |
| `back` | `{group?: string = "main"}` | `{component}` | internal | **(Later)** Pops the group's history |
| `inject` | `{control: string, input: "down" \| "up" \| "turn" \| "value" \| "touch", value?: Value}` | none | internal | **(M6)** Applied as if the device had sent it (surfaces §4.5), with the run as origin. Errors `notAttached`, `unknownControl`, `unsupported`. **(M11)** On a surface made of others, `control` is qualified (`left/k3`) and the input is the member's |
| `setBrightness` | `{level: number}` (0 to 1) | none | device | Gated as a device action, so simulate mode suppresses it. **(Later)** Surface-wide outputs: until then a dispatched one fails with `unsupported`. **(M11)** On a surface made of others, it sets each member's |

### 3.2 On a component

| Action | Params | Result | Effect | Notes |
|---|---|---|---|---|
| `scroll` | `{child: string, to?: integer, by?: integer}` | `{offset}` | internal | Moves a child with `forEach` and `overflow: "scroll"` ([composition §8.2](composition.md#82-one-child-per-item)): to `to`, default where it is, plus `by`, kept within its items. `child` is its slugs from the shown component down, joined by `/`. Journaled as a core patch of its offset, and answers once the surfaces have been sent their outputs. The target must be a shown component (`unknownComponent`). Errors `unknownChild` |

**(M11)** A component also accepts the actions it declares, each running a flow it owns ([composition §7.5](composition.md#75-a-components-own-state-events-and-actions-m11)).

### 3.3 On a flow

| Action | Params | Result | Effect | Notes |
|---|---|---|---|---|
| `run` | `{inputs?: object}` | `{run}` | internal | Starts a run and answers at once, as `call` with `wait: false` does (flows §2.1), so the flow must have a `call` trigger (`notCallable`), and a run that requested it is its caller. `inputs` are bound and checked as `call`'s are (`badInputs`); a flow that's disabled fails with `disabled`, and one its concurrency or conditions don't start, with `blocked` |
| `cancelRuns` | none | `{cancelled: number}` | internal | **(M6)** Cancels every active and queued run of the flow |
| `setEnabled` | `{enabled: boolean}` | none | internal | **(M6)** Journaled as a project change too, with origin the run |

Running another flow and waiting for its outputs is the `call` step, not an action: the outputs are the caller's run's (flows §2.1).

## 4. The output gate (M6)

- **`ActionDef` gains `effect: "internal" | "device"`** (plugin protocol §4), default `device`.
- **`simulate` suppresses `device` actions only.** Navigating a deck or cancelling a flow still happens in simulate mode, which is what rehearsing needs.
- **Role and term apply to every action.** A standby node runs no flows, and a stale term is refused, whatever the effect.
- Every built-in action is journaled `action.requested` → `action.dispatched` or `action.suppressed` → `action.result`, as any other ([state spec §2.2](state-and-event-log.md)).

## 5. Open questions

1. Should `navigate` accept a selector of surfaces (every deck showing the page), or is a `forEach` loop over surface IDs enough?
2. Should project edits (`setEnabled`) be possible from flows at all while a show lock is on?

---

## 6. Decisions

### 6.1 The core is a connection
- **Decided:** a built-in connection, ID and alias `core`, always present and connected, owned everything Covalence itself can do. Its actions named a surface or a flow by parameter (§2), its state is the core's roots (with `core` reserved as a root), and `ActionDef.effect` (`internal` or `device`) lets simulate mode suppress only device effects, so a rehearsal still navigates decks. No new step kinds: `call`, `set`, `wait` and the blocks stay steps because they're about the run itself.
- **Why:** actions already have typed parameters and results, journaling, the output gate, simulate mode and idempotency. So flows navigate, inject and cancel with the step they already have, "navigate the selected deck" is a parameter that follows state, and sinks and custom connections can drive core actions (an encoder `select` reducer paging through pages).
- **Rejected:**
  - *New step kinds* (`navigate`, `inject`): each a one-off with its own editor, typing and gate rules.
  - *A `core` target that isn't a connection:* a special case everywhere connections are listed, manifests checked or targets resolved.
  - *One connection per surface:* surfaces already have a provider connection, and two for one device would confuse the UI.
- **Revised:** `core` keeps its place but no actions. What Covalence itself does to a surface, a component or a flow is that kind's own action (§3), as every kind is a target ([overview: Foundations](overview.md#one-interface-for-every-kind-m11-1)). The reasons above still hold for the actions themselves: they're actions, not step kinds, and a surface is a target of its own kind, not a connection.

### 6.2 Surfaces and flows are parameters, not items
- **Decided:** a `core` target is the connection, `{conn: "core"}`, and each action names its surface or flow in a `surface` or `flow` parameter, by ID, marked with `format` (§2). This replaces `core`'s two collections, `surfaces` and `flows`, whose items were targets `{conn: "core", key}` constrained by `{plugin: "core", collection}`.
- **Why:** surfaces and flows are in state (`surface.<slug>`, `flow.<slug>`), so a parameter can choose from them as a Videohub's `route` chooses an output. Parameters already follow state, so "the selected deck" needs no target kind of its own, and with no plugin needing collections (plugin protocol §13.9) the core would have kept a second way of addressing things only for itself.
- **Rejected:** *collections of items as targets* (`{conn: "core", key: <surface ID>}`): a key on every target, a collection on every constraint, and `key` on the journal and the core call, for something a parameter does.
- **Revised: surfaces, components and flows are targets of their own kind.** With one interface for every kind ([overview: Foundations](overview.md#one-interface-for-every-kind-m11-1)), each accepts its actions itself, as `{surface}`, `{component}` or `{flow}` (§2), and "the selected deck" is a target that follows state, as "the selected camera" is. This isn't the collection form rejected above: each target is a whole entity, tagged by kind, with no collection on the constraint.
  - *Keeping them as `core`'s parameters:* a surface would be the one kind acted on through another, the editor would offer "core" as the target of "go to page 2", and "any deck" would be a parameter format where every other kind is a constraint.
  - *Keeping `core`'s old actions as aliases of the kinds':* two ways to write one step, and nobody's project to keep working, so `core.navigate` is `unknownAction`.
