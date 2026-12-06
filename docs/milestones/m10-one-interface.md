# Milestone 10: One interface

- **Status:** Planned

Every kind of thing in a project (a plugin's connection, a custom connection, a component, a surface, a flow) offers the same ports: values in, state out, actions in, events out, things inside, and templates where the kind is reusable ([overview: one interface for every kind](../specs/overview.md#one-interface-for-every-kind-m10), and its [decision](../specs/overview.md#one-interface-for-every-kind-m10-1)). The kinds stay separate where they live differently; what changes is that anything can read, target, contain or reuse anything else by the same rules. It also finishes what M9 left written more than one way. Nobody runs Covalence yet, so stored shapes are replaced outright, with no migration.

- **One shape for each idea.** A composite action runs a flow ([composition §11.17](../specs/composition.md#1117-what-a-composite-action-does-is-a-flow-m10)), and every declared value is a `Cell`: variables, helpers, and composite and component state ([dataflow §5](../specs/dataflow.md#5-cells-m8)).
- **Every kind is a target** ([plugin protocol §13.9](../specs/plugin-protocol.md#139-dynamic-targets-proposed)). Surfaces and flows take their own actions, which `core` took by parameter until now ([core actions](../specs/core-actions.md)), and components declare actions of their own.
- **Components have state, events and actions** in the shapes a composite has ([composition §7.5](../specs/composition.md#75-a-components-own-state-events-and-actions-m10)).
- **Things inside recurse in every kind:** custom connections contain custom connections as parts ([composition §6.8](../specs/composition.md#68-parts-m10)), and a surface can be made of surfaces ([surfaces §1](../specs/surfaces.md#1-entities)).
- **Composites are renamed custom connections** ([composition §11.20](../specs/composition.md#1120-composites-are-called-custom-connections-m10)), and the glossary is rewritten around five primitives and five kinds.

Flow templates and the `{component, controls}` event source were considered for removal, and stay ([composition §11.2](../specs/composition.md#112-one-template-primitive-for-three-kinds), [§11.5](../specs/composition.md#115-params-that-hold-a-component-or-a-flow), [§11.14](../specs/composition.md#1114-a-key-is-made-directly-and-what-it-does-when-pressed-is-edited-on-it)). A single node type was considered for the whole design, and rejected ([overview: Foundations](../specs/overview.md#one-interface-for-every-kind-m10-1)).

## Order

Each phase leaves the project working, and the specs' **(M10)** markers come off as it lands.

1. **Measure, then one shape per idea.** The run-cost measurement first, then composite actions as flows and every declared value as a `Cell`.
2. **Every kind is a target.** `Target` gains `{component}`, `{surface}` and `{flow}` and the `{kind}` constraint; `core`'s surface, flow and scroll actions move to their kinds; the gate, the journal, `target(t)`, sinks and the editor's pickers learn them.
3. **Components get state, events and actions,** on the shapes and editors phase 1 settled.
4. **Parts**, and `forEach` over custom connections.
5. **Surfaces made of surfaces.**
6. **The rename and the glossary,** once the shapes have stopped moving.

## Done when

**Measured first**

- [ ] A `velocity` helper with a sink on a composite's `zoom` action, at the default 20 ms rate limit, holds the 16 ms budget, and the journal keeps up for 10 minutes on a Raspberry Pi 5. If it doesn't, stop and revisit [composition §11.17](../specs/composition.md#1117-what-a-composite-action-does-is-a-flow-m10) before `forward` is removed. The result is recorded against [dataflow §9, question 6](../specs/dataflow.md#9-open-questions): whether a sink could be a flow.

**One shape per idea**

- [ ] "Camera"'s `recallPreset` is a one-action owned flow: the PTZ recalls the preset, the composite action's result is the step's, and `why` on the PTZ's `action.result` walks back through the run to the composite's `action.requested`. A composite saved with `forward` is `invalid`. This replaces the forward in M9's first acceptance test.
- [ ] The composite editor edits a one-action flow as one action, and links to the flow editor once it has more.
- [ ] A helper is `{value: {use: …}, scope?, to?, journal?}`, keyed by name, and a helper with `as`, or its options spread beside `to`, is `invalid`. A project transform with an option named `to` works as a helper. A helper whose `value` is a stateless source is a computed cell at its control.
- [ ] A composite's `state` is keyed by dotted path, each a `Cell`: one leaf drives a sink, and a writable leaf is set by a flow the composite owns and refused (`readOnly`) from any other.
- [ ] A variable, a helper and a composite's state leaf are edited in the same cell panel.

**Every kind is a target**

- [ ] A step `navigate` on `{surface: {ref: vars.deck}}` with the constraint `{kind: "surface"}` changes the page on whichever deck the variable holds; `cancelRuns` and `run` on `{flow}` and `scroll` on `{component}` work; `core` has no actions, and the old `core.navigate` is `unknownAction`.
- [ ] `{template: <Camera strip>}` picks component instances as it picks composite instances; a step on a component, surface or flow is typed against that kind's actions in the editor and on save.
- [ ] Simulate mode still navigates decks and cancels runs, and suppresses `setBrightness`.

**Components have state, events and actions**

- [ ] A "Camera strip" with a writable `mode`, a computed `live`, a `setMode` action and a `selected` event, a child of a page three times. A flow on another deck runs `setMode` on the second strip by its child identity: only that strip's keys change, and `why` walks from the key's look through the owned flow's run to the action. `selected` fires at the strip's home with its instance chain, and `{target: {template: <Camera strip>}}` hears all three.
- [ ] A page's `anyLive` state, computed from its strips, colours a key on it; a state first segment of `params` or `controls` is `invalid`.

**Things inside recurse**

- [ ] A "Camera rig" custom connection with a `forEach` part per seat over "Camera": `rig.parts.cams.items["Cam A"].tally.program` follows the switcher, the rig's own `anyLive` reads its parts, and a rig action runs a flow that recalls a preset on one part, with `why` walking rig → camera → PTZ. Adding a seat adds a camera, journaled `instance.added`. A "Camera" template with a "Camera rig" part is `recursiveTemplate`.
- [ ] A custom connection with `forEach: {targets: {template: <Camera>}}` lists every camera, including one added during the test; one over its own template is `recursiveTemplate`, and `{plugin: "core.custom"}` is `unsupported`.
- [ ] Two virtual decks as members of a "Wide deck" surface: a page shown on it covers both through qualified IDs; a strip shown `over` it wins over a page shown on one deck; a press on `left/k3` fires once, at the member's path; detaching one deck darkens only its half; a wide deck that contains itself is `cycle`.

**The rename and the glossary**

- [ ] The UI says "custom connection" ("New connection → from a plugin / custom"), the entity is `custom_connection` at `/custom-connections` with plugin `core.custom`, and a project saved with `composite` doesn't load.
- [ ] The overview's core concepts are the five primitives and five kinds, and the specs say "custom connection" throughout.

**Throughout**

- [ ] Fixtures, the UI's mirrored types and its editors follow the new shapes; `cargo test --workspace --locked` and `pnpm --filter ui type-check lint test` pass.
- [ ] The **(M10)** markers in the specs are removed as each change lands, along with each "until M10 lands" note.

## Out of scope

New kinds (a timeline chasing timecode, scenes captured mid-show) · sinks as flows, which waits for the measurement · cells declared on a surface · an `emit` step for flows' own events · a spread for passing many params (composition §3.1) · named source templates (composition §10, question 4).
