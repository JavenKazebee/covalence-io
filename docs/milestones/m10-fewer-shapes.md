# Milestone 10: Fewer shapes

- **Status:** Planned

M9 left some ideas written more than one way. This milestone keeps the capabilities and removes the duplicate shapes, so each idea has one entity, one editor and one set of rules. Nobody runs Covalence yet, so stored shapes are replaced outright, with no migration.

- **Flows aren't templates** ([composition §11.2](../specs/composition.md#112-one-template-primitive-for-two-kinds), [§9](../specs/composition.md#9-flows-arent-templates-m10)). A flow reads its owner's `params` and its own `inputs`. A flow per item belongs to a composite with `forEach`.
- **A composite action runs a flow** ([composition §11.17](../specs/composition.md#1117-what-a-composite-action-does-is-a-flow-m10)). `forward` becomes a one-action owned flow, edited as one action, as a key's press already is.
- **A declared cell is one shape** ([dataflow §5](../specs/dataflow.md#5-cells-m8), [§10.3](../specs/dataflow.md#103-sources-transforms-and-sinks-helpers-are-transforms)). Variables and helpers share `Cell`'s `value`, `to` and `journal`, and a helper's reducer moves under `value`, keyed by name.
- **A component's controls are heard by its own flows** ([composition §11.18](../specs/composition.md#1118-a-components-controls-are-heard-by-its-own-flows-m10)). The `{component, controls}` event source goes.

## Done when

- [ ] A "Recorder" composite template with a `recorder` param owns a watchdog flow. One instance with `forEach: {targets: {plugin: <recorder sim>}}` runs it once per recorder, including one connected during the test, and `<alias>.items.*.flows.watchdog:failed` hears any of them failing. This replaces M9's flow template test.
- [ ] Saving a flow with `params`, `template` or `forEach`, a `kind: "flow"` param, or a `call` step whose `flow` is `{param}` is `invalid`. `POST /flows/{id}/detach` is gone.
- [ ] "Camera"'s `recallPreset` is a one-action owned flow: the PTZ recalls the preset, the composite action's result is the step's, and `why` on the PTZ's `action.result` walks back through the run to the composite's `action.requested`. A composite saved with `forward` is `invalid`.
- [ ] Measured: a `velocity` helper with a sink on a composite's `zoom` action, at the default 20 ms rate limit, holds the 16 ms budget, and the journal keeps up for 10 minutes on a Raspberry Pi 5. If it doesn't, stop and revisit [composition §11.17](../specs/composition.md#1117-what-a-composite-action-does-is-a-flow-m10) before `forward` is removed.
- [ ] A helper is `{value: {use: …}, scope?, to?, journal?}`, keyed by name, and a helper with `as` or its options spread beside `to` is `invalid`. A project transform with an option named `to` works as a helper. A helper whose `value` is a stateless source is a computed cell at its control.
- [ ] A variable and a helper are edited in the same cell panel.
- [ ] One flow owned by "Tally key" with `{controls: "key"}` fires for every tally key on every page, with each copy's `params`, replacing M9's `{component: <Tally key>}` test. A plugin's component placed as a child of a project component is heard by its container's owned flow. A flow with a `{component}` event source is `invalid`.
- [ ] Fixtures, the UI's mirrored types and its editors (flows, instance panel, composite actions, helpers, key editor) follow the new shapes, and `pnpm --filter ui type-check lint test` passes.
- [ ] The **(M10)** markers in the specs are removed as each change lands, along with each "until M10 lands" note.

## Out of scope

Cells declared on a component apart from any control (dataflow §9, question 5) · an `emit` step for flows' own events · composites containing composites · named source templates (composition §10, question 4).
