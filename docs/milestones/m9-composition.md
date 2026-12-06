# Milestone 9: Composition

- **Status:** Done

Users build bigger things out of smaller ones, and reuse them by parameters, never by copying ([composition §11.4](../specs/composition.md#114-composite-connections), [composition §11.1](../specs/composition.md#111-reuse-is-by-parameters-never-by-copying-or-overriding), [composition §11.2](../specs/composition.md#112-one-template-primitive-for-three-kinds)):
- **One template primitive.** Composite connections, components and flows declare `params`, and instances bind them. Binding, scope, identity, validation and Detach are built once, for all three.
- **Composite connections** make "Camera A" one target out of a PTZ head, a switcher's tally and a recorder, and a composite template lets one page control cameras from different plugins.
- **One component at every size** ([composition §11.8](../specs/composition.md#118-one-component-for-keys-strips-and-pages)): a key, a strip and a page are components, with bindings, helpers, owned flows and parameters, and bigger ones contain smaller ones as children. They replace layers, control bindings as entities, placements, parts, control groups and layer templates. Plugins ship them in place of presets.
- **Templates nest,** so a camera strip is made of tally keys, and **`forEach`** makes one instance per item of a live list: a composite per camera, a key per camera, a watchdog flow per recorder.
- **Transforms from plugins and projects** run in the core's sandbox beside the built-ins ([dataflow §10.3](../specs/dataflow.md#103-sources-transforms-and-sinks-helpers-are-transforms)).

## Done when

Every item is shown end to end in `crates/covalence-server/tests/composition_acceptance.rs` or the test it names. A simulated Videohub stands in for a PTZ head and the simulated show (`plugins/showsim`) for the switcher, a second make of PTZ and the recorders, as there are no PTZ or recorder simulators: what's tested is how templates bridge devices, not the devices.

- [x] A composite "Camera A" over a simulated PTZ camera, a simulated switcher and a simulated recorder: its `tally.program` follows the switcher, `recallPreset` forwards to the PTZ, and `takeLive` runs a flow it owns. `why` on the PTZ's `action.result` walks back through the flow's run to the composite's `action.requested`.
- [x] A step constrained to `{template: <Camera>}` accepts "Camera A" and refuses the bare PTZ. An event trigger on `{target: {template: <Camera>}}` fires for every instance. Shown with a "Monitor" template over a simulated Videohub, as there's no PTZ simulator yet (`flows_api`: composites).
- [x] Two simulated PTZ plugins with different preset actions behind one "Camera" template: its `recallPreset` is an owned flow that branches on `target(params.ptz).plugin`, and one page recalls presets on both. A step constrained to `{plugin: …}` works on a selected camera of that plugin with no composite (`flows_api`: a step on the router a variable holds).
- [x] A composite template "Camera" with three instances, one per camera. Editing the template changes all three, and a change that breaks an instance's params is refused, naming it.
- [x] One "Cameras" composite instance with `forEach` over a list in `vars`. Each item is a target at `cams.items[<key>]`, accepted by `{template: <Camera>}`. Adding an item to the list adds a camera, journaled `instance.added`; removing one ends it, and its owned flow's active run is cancelled with `removed`. Shown with "Monitors" over a simulated Videohub (`flows_api`: forEach composite).
- [x] A shown component template "Camera control" with a `camera` param, instanced per camera. One flow owned by the template handles a key on every instance with that instance's `params.camera`. A free-standing flow on the same key gets `trigger.instance` and `trigger.component` but no `params`.
- [x] A "Camera strip" with a `recordKey` component param, a child of a page three times with one bound to a different record key: that strip's record key is the other component, a fix to the strip reaches all three, and a record key whose controls don't fit is refused with `badInstance`.
- [x] A "Tally key" component, a child of a page four times with a different camera each, draws each key's tally, and its owned flow selects that key's camera. One event trigger `{component: <Tally key>}` fires for all four. The key editor shows "Tally key, camera = Cam B" (the UI's chain of containers, `surfaces/model.test.ts`).
- [x] A "Camera strip" component with a "Tally key" child, inside an instance of a shown component template. The tally follows the strip's camera, which follows the page instance's. `why` on its owned flow's action shows the chain: page instance, strip, key. A component that contains itself can't be saved (`recursiveTemplate`).
- [x] A child with `forEach` puts a "Tally key" on the next key per camera in a live list, scrolls when there are more cameras than keys, and a press carries `trigger.item`.
- [x] A flow template "Recorder watchdog" with a `recorder` param, instanced with `forEach: {targets: {plugin: <recorder sim>}}`, runs once per recorder, including one connected during the test. A `call` to a flow with `inputs` still binds them per run.
- [x] A test plugin ships a component and a transform. The component can be placed; the transform runs in the core (it still works with the plugin host stopped) and is named `<plugin id>/<id>`.
- [x] A project transform (`project/<slug>`) is defined in the UI and used as a helper. Its transform editor saves one through the same API that `surfaces_api` (project transform) tests.
- [x] "Detach" turns an instance of each kind, and a child, into plain entities with no link back, and a `forEach` instance into one entity per current item.

## Known gaps

- Batches are saved all or nothing, but not as one `batch` op with base revisions, one timeline entry and one undo. That needs the project op log ([state spec §2.3](../specs/state-and-event-log.md)), which isn't built.
- Lists inside a shown instance's items, and owned flow instances, aren't built ([composition spec](../specs/composition.md), Markers).
- A plugin component's inline owned flows aren't built ([plugin protocol §4](../specs/plugin-protocol.md)).
- A run doesn't record its flow's revision in `run.started`, old revisions aren't kept while a run uses them, and saving a flow with active runs doesn't offer `cancelRuns` ([state spec §7.6](../specs/state-and-event-log.md#76-editing-a-running-show)).

## Out of scope

Composites containing composite instances · a child `when` (composition §10, question 8) · surface and variable templates · templates derived from templates · a registry for sharing components and transforms between projects.

## History

The phase-by-phase build log was trimmed once the milestone closed. It's in git: `git log -p -- docs/milestones/m9-composition.md`.
