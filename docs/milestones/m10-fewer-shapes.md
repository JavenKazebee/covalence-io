# Milestone 10: Fewer shapes

- **Status:** Done

M9 left two ideas written more than one way. This milestone keeps what each can do and removes the second shape, so each has one editor and one set of rules. Nobody runs Covalence yet, so stored shapes are replaced outright, with no migration.

- **A composite action runs a flow** ([composition §11.17](../specs/composition.md#1117-what-a-custom-connection-action-does-is-a-flow)). `forward` becomes a one-action owned flow, edited as one action, as a key's press already is.
- **A declared cell is one shape** ([dataflow §5](../specs/dataflow.md#5-cells-m8), [§10.3](../specs/dataflow.md#103-sources-transforms-and-sinks-helpers-are-transforms)). Variables and helpers share `Cell`'s `value`, `to` and `journal`, and a helper's reducer moves under `value`, keyed by name.

Flow templates and the `{component, controls}` event source were considered too, and stay ([composition §11.2](../specs/composition.md#112-one-template-primitive-for-three-kinds), [§11.5](../specs/composition.md#115-params-that-hold-a-component-or-a-flow), [§11.14](../specs/composition.md#1114-a-key-is-made-directly-and-what-it-does-when-pressed-is-edited-on-it)).

## Done when

- [x] Measured first: a `velocity` helper with a sink on a composite's `zoom` action, at the default 20 ms rate limit, holds the 16 ms budget, and the journal keeps up for 10 minutes. If it doesn't, stop and revisit [composition §11.17](../specs/composition.md#1117-what-a-custom-connection-action-does-is-a-flow) before `forward` is removed. `composite_sink_load` (covalence-server) turns a virtual encoder 100 times a second for 10 minutes on an M3, with `zoom` as a one-action owned flow: 46 runs a second, all finished, and a run takes 3.8 ms median and 11 ms p99 in both the first and the last minute. A cut to a redrawn key takes 3.8 ms median, 10.6 ms p99. A run costs about 6 more stored journal rows than `forward` (697 rows a second against 441), and the store grew 120 MiB in the 10 minutes; batching inputs (state spec §2.4) isn't built yet.
- [x] "Camera"'s `recallPreset` is a one-action owned flow: the PTZ recalls the preset, the composite action's result is the step's, and `why` on the PTZ's `action.result` walks back through the run to the composite's `action.requested`. A composite saved with `forward` is `invalid`. This replaces the forward in M9's first acceptance test. `composition_acceptance` stands a Videohub route in for the PTZ, which has no result, so the camera's is empty; a step the gate suppresses leaves the composite action ok with no result (`flows_api`).
- [x] The composite editor edits a one-action flow as one action, and links to the flow editor once it has more.
- [x] A helper is `{value: {use: …}, scope?, to?, journal?}`, keyed by name, and a helper with `as`, or its options spread beside `to`, is `invalid`. A project transform with an option named `to` works as a helper. A helper whose `value` is a stateless source is a computed cell at its control.
- [x] A variable and a helper are edited in the same cell panel.
- [x] Fixtures, the UI's mirrored types and its editors follow the new shapes, and `pnpm --filter ui type-check lint test` passes.
- [x] The **(M10)** markers in the specs are removed as each change lands, along with each "until M10 lands" note.

## Out of scope

Cells declared on a component apart from any control (dataflow §9, question 5) · an `emit` step for flows' own events · composites containing composites · named source templates (composition §10, question 4).
