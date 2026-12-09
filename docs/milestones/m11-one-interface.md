# Milestone 11: One interface

- **Status:** In progress

Every kind of thing in a project (a plugin's connection, a custom connection, a component, a surface, a flow) offers the same ports: values in, state out, actions in, events out, things inside, and templates where the kind is reusable ([overview: one interface for every kind](../specs/overview.md#one-interface-for-every-kind-m11), and its [decision](../specs/overview.md#one-interface-for-every-kind-m11-1)). The kinds stay separate where they live differently; what changes is that anything can read, target, contain or reuse anything else by the same rules. Nobody runs Covalence yet, so stored shapes are replaced outright, with no migration.

- **Every declared value is a `Cell`:** custom connection state joins variables and helpers, which [M10](m10-fewer-shapes.md) made one shape ([dataflow §5](../specs/dataflow.md#5-cells-m8)).
- **Every kind is a target** ([plugin protocol §13.9](../specs/plugin-protocol.md#139-dynamic-targets)). Surfaces, components and flows take their own actions, which `core` took by parameter until now ([core actions](../specs/core-actions.md)).
- **Components have state, events and actions** in the shapes a custom connection has ([composition §7.5](../specs/composition.md#75-a-components-own-state-events-and-actions)).
- **Things inside recurse in every kind:** custom connections contain custom connections as parts ([composition §6.8](../specs/composition.md#68-parts)), and a surface can be made of surfaces ([surfaces §1](../specs/surfaces.md#1-entities)).
- **Composites are renamed custom connections** ([composition §11.20](../specs/composition.md#1120-composites-are-called-custom-connections)). The specs already use the new names, with the old ones noted where they're still built.

A single node type was considered for the whole design, and rejected ([overview: Foundations](../specs/overview.md#one-interface-for-every-kind-m11-1)).

## Order

Each phase leaves the project working, and the specs' **(M11)** markers come off as it lands.

1. **The rename,** first, so every later change is written in the new names: entity, route, plugin ID, types, the UI and fixtures.
2. **Custom connection state as `Cell`s,** keyed by path, with writable leaves.
3. **Every kind is a target.** `Target` gains `{component}`, `{surface}` and `{flow}` and the `{kind}` constraint; `core`'s actions move to their kinds, and `run` joins the flow's; the gate, the journal, `target(t)`, sinks and the editor's pickers learn them.
4. **Components get state, events and actions,** on the shapes and editors phase 2 settled.
5. **Parts**, and `forEach` over custom connections.
6. **Surfaces made of surfaces.**

## Done when

**The rename**

- [x] The UI says "custom connection" ("New connection → from a plugin / custom"), the entity is `custom_connection` at `/custom-connections` with plugin `core.custom`, and its types are `CustomConnection`, `DeclaredAction` and `DeclaredEvent`. What's saved as `composite` isn't loaded: those rows are ignored, not refused.

**One shape for every declared value**

- [x] A custom connection's `state` is keyed by dotted path, each a `Cell`: one leaf drives a sink, and a writable leaf is set by a flow the custom connection owns and refused (`readOnly`) from any other. A variable, a helper and a state leaf are edited in the same cell panel. The panel now holds a writable value's type and initial value too, and the flow editor's `set` offers `state` in a flow a custom connection owns.

**Every kind is a target**

- [x] A step `navigate` on `{surface: {ref: vars.deck}}` with the constraint `{kind: "surface"}` changes the page on whichever deck the variable holds; `run` and `cancelRuns` on `{flow}` and `scroll` on `{component}` work; `core` has no actions, and the old `core.navigate` is `unknownAction`.
- [x] `{template: <Camera strip>}` picks component instances as it picks custom connection instances; a step on a component, surface or flow is typed against that kind's actions in the editor and on save. The kinds' manifests are served in `GET /plugins`, and the editor's Target picker lists connections, surfaces, shown components, flows, and plugins, kinds and templates for a target in a variable. Events from components, surfaces and flows, and their state in `target(t)`, are still to come.
- [x] Simulate mode still navigates decks and cancels runs, and suppresses `setBrightness`.

**Components have state, events and actions**

- [x] A "Camera strip" with a writable `mode`, a computed `live`, a `setMode` action and a `selected` event, a child of a page three times. A flow on another deck runs `setMode` on the second strip by its child identity: only that strip's keys change, and `why` walks from the key's look through the owned flow's run to the action. `selected` fires at the strip's home with its instance chain, and `{target: {template: <Camera strip>}}` hears all three.
- [x] A page's `anyLive` state, computed from its strips, colours a key on it; a state first segment of `params` or `controls` is `invalid`. Both are `a_strip_has_its_own_state_events_and_actions` (composition_acceptance). The component editor edits state, actions and events in the custom connection's panels, and a step on a component lists its template's actions after `scroll`.

**Things inside recurse**

- [x] A "Camera rig" custom connection with a `forEach` part per seat over "Camera": `rig.parts.cams.items["Cam A"].tally.program` follows the switcher, the rig's own `anyLive` reads its parts, and a rig action runs a flow that recalls a preset on one part, with `why` walking rig → camera → PTZ. Adding a seat adds a camera, journaled `instance.added`. A "Camera" template with a "Camera rig" part is `recursiveTemplate`. `a_rig_is_made_of_a_camera_per_seat` (composition_acceptance); the custom connection editor has a Parts panel, each part edited in the instance panel.
- [x] A custom connection with `forEach: {targets: {template: <Camera>}}` lists every camera, including one added during the test; one over its own template is `recursiveTemplate`, and `{plugin: "core.custom"}` is `unsupported`. `a_list_over_a_template_picks_every_camera` (composition_acceptance) and `a_custom_connection_over_targets_is_one_per_connection` (flows_api).
- [ ] Two virtual decks as members of a "Wide deck" surface: a page shown on it covers both through qualified IDs; a strip shown `over` it wins over a page shown on one deck; a press on `left/k3` fires once, at the member's path; detaching one deck darkens only its half; a wide deck that contains itself is `cycle`.

**Throughout**

- [ ] Fixtures, the UI's mirrored types and its editors follow the new shapes; `cargo test --workspace --locked` and `pnpm --filter ui type-check lint test` pass.
- [ ] The **(M11)** markers in the specs, and each "built now" note beside them, are removed as each change lands.

## Out of scope

New kinds (a timeline chasing timecode, scenes captured mid-show) · sinks as flows (dataflow §9, question 6) · cells declared on a surface · an `emit` step for flows' own events · a spread for passing many params (composition §3.1) · named source templates (composition §10, question 4).
