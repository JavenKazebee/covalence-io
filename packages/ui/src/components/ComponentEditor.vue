<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch, type Ref } from "vue";
import { api, ApiError } from "../api";
import type { ControlBinding, RuntimeProblem } from "../bindings/model";
import { usePreviews } from "../bindings/usePreviews";
import { controlsTriggered } from "../flows/model";
import { useLiveState } from "../live/useLiveState";
import { hrefOf, navigate } from "../nav";
import { useCatalogStore } from "../stores/catalog";
import { useFlowsStore } from "../stores/flows";
import { useSurfacesStore } from "../stores/surfaces";
import { useAliases } from "../bindings/editing";
import type { Source } from "../sources/model";
import {
  candidatesText,
  gridOf,
  levels,
  literalRank,
  MAIN_GROUP,
  neighbour,
  presetNames,
  presetOf,
  presetWhen,
  shiftKey,
  whenExpr,
  bindingRuntime,
  chainAt,
  childAt,
  coveredBy,
  freshChildSlug,
  placeAt,
  showForPreset,
  showPresetNames,
  showPresetOf,
  type Child,
  type ChainLink,
  type Component,
  type ShowPreset,
  type Level,
  type Preset,
  type Show,
  componentReservedState,
} from "../surfaces/model";
import { declaredFromDraft, declaredToDraft, type ActionDraft, type DeclaredDraft } from "../custom-connections/model";
import BindingEditor from "./bindings/BindingEditor.vue";
import ChildPanel from "./ChildPanel.vue";
import DeclaredPanels from "./DeclaredPanels.vue";
import InstancePanel from "./InstancePanel.vue";
import OwnedFlows from "./OwnedFlows.vue";
import ParamDefsEditor from "./ParamDefsEditor.vue";
import SourceInput from "./SourceInput.vue";
import { connOf, homeOf, literalBinding, type ForEach, type ParamDef } from "../compose/model";
import type { ShownProblem } from "../flows/model";
import { literalText, toExpr } from "../sources/model";

/**
 * A component (composition spec §7): its controls where they are on the
 * surface, keys drawn by the core from live state, and the bindings of the
 * control that's selected. Its name and `show` are below.
 */
const props = defineProps<{ id: string; control?: string }>();

const surfaces = useSurfacesStore();
const flows = useFlowsStore();
const catalog = useCatalogStore();
const component = computed(() => surfaces.component(props.id));

const bindings = computed<ControlBinding[]>(() => component.value?.bindings ?? []);
const runtime = ref<RuntimeProblem[]>([]);
const loadError = ref<string | null>(null);

/** Its bindings' runtime problems (bindings spec §3). Its bindings come with it. */
async function load() {
  const id = props.id;
  try {
    const problems = bindingRuntime(await api.componentProblems(), id);
    if (id !== props.id) return;
    runtime.value = problems;
    loadError.value = null;
  } catch (e) {
    loadError.value = e instanceof Error ? e.message : String(e);
  }
}

watch(() => props.id, load, { immediate: true });
// Bindings name connections by alias, and keys link to their flows.
onMounted(() => void Promise.all([flows.refresh(), catalog.refresh()]));

// Evaluation errors come and go with state; the editor checks now and then.
const problemTimer = setInterval(async () => {
  try {
    runtime.value = bindingRuntime(await api.componentProblems(), props.id);
  } catch {
    // Kept as they were; the next try may work.
  }
}, 5000);
onBeforeUnmount(() => clearInterval(problemTimer));

const byControl = computed(() => new Map(bindings.value.map((b) => [b.control, b])));
const { results } = usePreviews(() => bindings.value);
const grid = computed(() => gridOf(component.value?.controls ?? []));
const controls = computed(() => grid.value.cells.map((c) => c.control.id));
/** Whether a control shows an image, which is all the key editor's bindings set. */
const hasImage = (control: string) =>
  component.value?.controls.find((c) => c.id === control)?.outputs?.includes("image") ?? false;
const failing = (control: string) => {
  const id = byControl.value.get(control)?.id;
  return id !== undefined && runtime.value.some((p) => p.binding === id);
};
/** Controls a flow's event trigger names on this component, for the grid's corner mark. */
const triggered = computed(() => {
  const out = new Set<string>();
  for (const f of flows.flows) for (const c of controlsTriggered(f, props.id)) out.add(c);
  return out;
});

function select(control: string) {
  navigate({ tab: "surfaces", component: props.id, control });
}

// Arrow keys move the selection to the nearest control that way.
const steps: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
function move(ev: KeyboardEvent) {
  const step = steps[ev.key];
  if (step === undefined || props.control === undefined) return;
  const next = neighbour(grid.value.cells, props.control, ...step);
  if (next === undefined) return;
  ev.preventDefault();
  select(next);
  const target = [...(ev.currentTarget as HTMLElement).querySelectorAll<HTMLElement>("[data-control]")].find(
    (el) => el.dataset.control === next,
  );
  target?.focus();
}

const runtimeFor = computed(() => {
  const id = props.control === undefined ? undefined : byControl.value.get(props.control)?.id;
  return runtime.value.filter((p) => p.binding === id);
});

// ---- Where it's shown ----

const live = useLiveState("surface");
/** Surfaces where it's active now (surfaces spec §5.2). */
const shownOn = computed(() =>
  surfaces.surfaces.filter((s) => {
    const leaf = live.leaves.value.find((l) => l.path === `surface.${s.slug}.shown`);
    return component.value !== undefined && Array.isArray(leaf?.value) && leaf.value.includes(component.value.slug);
  }),
);
/** Which shown components could control the selected control, highest first. */
const candidates = computed(() =>
  props.control === undefined ? null : candidatesText(props.control, surfaces.components),
);

// ---- Settings ----

// Shallow, as its sources nest deeply: changed by replacing it (`patch`).
const draft = shallowRef<Component | null>(null);

function patch(fields: Partial<Component>) {
  if (draft.value !== null) draft.value = { ...draft.value, ...fields };
}
/** Changes `show`'s fields; one set to `undefined` is left out. */
function patchShow(fields: Partial<Show>) {
  if (draft.value === null) return;
  const show: Record<string, unknown> = { ...draft.value.show, ...fields };
  for (const k of Object.keys(show)) if (show[k] === undefined) delete show[k];
  draft.value = { ...draft.value, show: show as Show };
}
const saveError = ref<string | null>(null);
const savedNote = ref<string | null>(null);

// ---- State, actions and events (composition spec §7.5) ----

// Deeply reactive, so the event-source editor can edit events in place, but
// typed without unwrapping: sources nest too deeply for `UnwrapRef`.
const declared = ref(null) as unknown as Ref<DeclaredDraft>;
declared.value = declaredToDraft({});
const declaredErrors = ref<Record<string, string>>({});
const declaredPanels = ref<InstanceType<typeof DeclaredPanels> | null>(null);
/** Takes what the component declares, keeping actions still waiting for a flow. */
function resetDeclared(c: Component | undefined) {
  const pending = declared.value.actions.filter((a) => a.flow === "");
  declared.value = declaredToDraft(c ?? {});
  declared.value.actions.push(...pending);
  declaredErrors.value = {};
}
/** A flow was made or picked for an action: the component names it, and is saved. */
async function chose(a: ActionDraft, flow: string) {
  a.flow = flow;
  await saveSettings();
}

watch(
  [() => props.id, () => component.value !== undefined],
  ([id], previous) => {
    draft.value = component.value === undefined ? null : { ...component.value };
    if (previous?.[0] !== id) declared.value = declaredToDraft({});
    resetDeclared(component.value);
    saveError.value = null;
    savedNote.value = null;
  },
  { immediate: true },
);

// ---- When, level and rank (surfaces spec §5.2, §5.3) ----

const aliases = useAliases();
const preset = computed(() => presetOf(draft.value?.show?.when));
const presets = Object.keys(presetNames) as Preset[];
const group = computed({
  get: () => {
    const w = draft.value?.show?.when;
    return w !== undefined && "nav" in w ? w.nav : MAIN_GROUP;
  },
  set: (nav: string) => {
    patchShow({ when: nav === MAIN_GROUP ? undefined : { nav } });
  },
});
const shift = computed({
  get: () => shiftKey(draft.value?.show?.when) ?? "",
  set: (key: string) => {
    patchShow({ when: presetWhen("shift", key.trim() || "k0") });
  },
});
const condition = computed<Source>({
  get: () => {
    const w = draft.value?.show?.when;
    return w !== undefined && "while" in w ? w.while : true;
  },
  set: (source) => {
    patchShow({ when: { while: source } });
  },
});
const compiled = computed(() =>
  draft.value === null ? null : whenExpr(draft.value.show?.when, draft.value.slug, aliases.value),
);
const rank = computed<number | null>({
  get: () => literalRank(draft.value?.show?.rank),
  set: (n) => {
    patchShow({ rank: n === null || n === 0 ? undefined : Math.max(0, Math.min(99, n)) });
  },
});
const cascade = computed<"replace" | "through">({
  get: () => draft.value?.show?.cascade ?? "replace",
  set: (c) => patchShow({ cascade: c === "replace" ? undefined : c }),
});
const level = computed<Level>({
  get: () => draft.value?.show?.level ?? "normal",
  set: (l) => {
    patchShow({ level: l === "normal" ? undefined : l });
  },
});

function pickPreset(next: Preset) {
  const d = draft.value;
  if (d === null) return;
  const when = next === "nav" ? undefined : presetWhen(next, shiftKey(d.show?.when) ?? "k0");
  // A popover or a shift sits over the page, and an always-on strip under
  // it, unless a level was chosen.
  const level = d.show?.level ?? (next === "popover" || next === "shift" ? "over" : next === "always" ? "under" : undefined);
  patchShow({ when, level });
}

const problems = ref<ShownProblem[]>([]);

/** Saves the draft: its name, `show`, params, children and instance fields. */
async function saveSettings(bindings?: ControlBinding[]): Promise<boolean> {
  if (draft.value === null) return false;
  saveError.value = null;
  savedNote.value = null;
  const errors: Record<string, string> = {};
  const own = isInstance.value ? {} : declaredFromDraft(declared.value, componentReservedState, errors);
  declaredErrors.value = errors;
  if (Object.keys(errors).length > 0) {
    saveError.value = "Fix the highlighted fields first.";
    return false;
  }
  try {
    // With its bindings as they are now: they're saved one by one, above.
    const body: Component = {
      ...draft.value,
      name: draft.value.name.trim(),
      bindings: bindings ?? component.value?.bindings,
    };
    delete body.state;
    delete body.actions;
    delete body.events;
    const saved = await surfaces.saveComponent({ ...body, ...own });
    draft.value = { ...(surfaces.component(saved.component.id) ?? saved.component) };
    resetDeclared(draft.value);
    problems.value = saved.warnings.map((p) => ({ ...p, warning: true }));
    savedNote.value = saved.warnings.length > 0 ? saved.warnings.map((w) => w.message).join(" ") : "Saved.";
    return true;
  } catch (e) {
    const found = e instanceof ApiError ? e.problems : null;
    if (found !== null) problems.value = found.errors.map((p) => ({ ...p, warning: false }));
    saveError.value = found !== null ? found.errors.map((p) => p.message).join(" ") : e instanceof Error ? e.message : String(e);
    return false;
  }
}

// ---- Shown as (surfaces spec §5.3) ----

const showPreset = computed(() => showPresetOf(draft.value?.show));
const showPresets = Object.keys(showPresetNames) as ShowPreset[];
function pickShowPreset(p: ShowPreset) {
  if (draft.value === null) return;
  const d = { ...draft.value, show: showForPreset(p, draft.value.show, props.control ?? draft.value.controls[0]?.id) };
  if (d.show === undefined) delete d.show;
  draft.value = d;
}

// ---- Template and instance (composition spec §1, §7.3) ----

const isInstance = computed(() => draft.value?.template !== undefined);
/** A param a key's "When pressed" made, like an action's param: saved with the component straight away. */
async function addParam(name: string, def: ParamDef) {
  const before = paramDefs.value;
  paramDefs.value = { ...before, [name]: def };
  let ok = await saveSettings();
  // Copies already placed don't bind it yet, so a required one is refused (composition spec §1): add it optional.
  if (!ok && def.required === true) {
    const optional = { ...def };
    delete optional.required;
    paramDefs.value = { ...before, [name]: optional };
    ok = await saveSettings();
  }
  if (ok) savedNote.value = `Added the param ${name}. Each copy of ${draft.value?.name ?? "it"} sets its own.`;
}

const paramDefs = computed<Record<string, ParamDef>>({
  get: () => (isInstance.value ? {} : ((draft.value?.params ?? {}) as Record<string, ParamDef>)),
  set: (defs) => {
    if (draft.value === null) return;
    const d: Component = { ...draft.value, params: defs as Record<string, unknown> };
    if (Object.keys(defs).length === 0) delete d.params;
    draft.value = d;
  },
});
const templates = computed(() =>
  surfaces.components
    .filter((c) => c.id !== props.id && c.template === undefined && c.params !== undefined && Object.keys(c.params).length > 0)
    .map((c) => ({ id: c.id, name: c.name, params: c.params as Record<string, ParamDef> })),
);
const instanceTemplate = computed({
  get: () => draft.value?.template ?? "",
  set: (t: string) => patch({ template: t }),
});
const instanceParams = computed({
  get: () => (draft.value?.params ?? {}) as Record<string, Source>,
  set: (p: Record<string, Source>) => patch({ params: p }),
});
const instanceEach = computed({
  get: () => draft.value?.forEach as ForEach | undefined,
  set: (f: ForEach | undefined) => {
    if (draft.value === null) return;
    const d = { ...draft.value, forEach: f as Component["forEach"] };
    if (f === undefined) delete d.forEach;
    draft.value = d;
  },
});

/** Makes a component of a template into one with a template, or back. */
async function makeInstance() {
  if (draft.value === null) return;
  const name = prompt("The new instance's name")?.trim();
  if (!name) return;
  try {
    const saved = await surfaces.saveComponent({
      id: "",
      name,
      slug: "",
      controls: [],
      template: draft.value.id,
      show: draft.value.show ?? {},
    });
    navigate({ tab: "surfaces", component: saved.component.id });
  } catch (e) {
    const found = e instanceof ApiError ? e.problems : null;
    saveError.value = found !== null ? found.errors.map((p) => p.message).join(" ") : e instanceof Error ? e.message : String(e);
  }
}

async function detachInstance() {
  const d = draft.value;
  if (d === null) return;
  const each = d.forEach !== undefined ? " Each item becomes a component of its own, and they won't follow the list any more." : "";
  if (!confirm(`Detach "${d.name}"? It gets a copy of its template's controls, bindings and children and won't follow the template.${each}`)) return;
  try {
    const out = await api.detachComponent(d.id);
    await Promise.all([surfaces.refresh(), flows.refresh()]);
    const first = out.components[0];
    if (first !== undefined && first.id !== d.id) navigate({ tab: "surfaces", component: first.id });
    else draft.value = component.value === undefined ? null : { ...component.value };
  } catch (e) {
    saveError.value = e instanceof Error ? e.message : String(e);
  }
}

// ---- Children (composition spec §8) ----

const covered = computed(() => coveredBy(draft.value ?? { children: {} }));
const selectedChild = computed(() =>
  props.control === undefined || draft.value === null ? null : childAt(draft.value, props.control),
);
const childModel = computed<Child | null>({
  get: () => (selectedChild.value === null ? null : selectedChild.value.child),
  set: (c) => {
    const slug = selectedChild.value?.slug;
    if (draft.value === null || slug === undefined || c === null) return;
    patch({ children: { ...(draft.value.children ?? {}), [slug]: c } });
  },
});
/** Components that can be placed here: ones not shown, which aren't this one. */
const palette = computed(() => surfaces.components.filter((c) => c.id !== props.id && c.show === undefined && c.controls.length > 0));
const placeId = ref("");
const placeError = ref<string | null>(null);

async function place() {
  const d = draft.value;
  const t = surfaces.component(placeId.value);
  if (d === null || t === undefined || props.control === undefined) return;
  const taken = new Set([...covered.value.keys(), ...bindings.value.map((b) => b.control)]);
  taken.delete(props.control);
  const controls = placeAt(t, d, props.control, taken);
  if (controls === null) {
    placeError.value = `${t.name} needs ${t.controls.length} free controls here.`;
    return;
  }
  placeError.value = null;
  const slug = freshChildSlug(d, t.slug);
  patch({ children: { ...(d.children ?? {}), [slug]: { template: t.id, controls } } });
  // A binding on a control it takes would be a second thing on it.
  const kept = bindings.value.filter((b) => !Object.values(controls).includes(b.control));
  await saveSettings(kept);
}

async function removeChild(slug: string) {
  const d = draft.value;
  if (d === null || !confirm(`Remove the child "${slug}"?`)) return;
  const children = { ...(d.children ?? {}) };
  delete children[slug];
  patch({ children });
  await saveSettings();
}

async function detachChild(slug: string) {
  if (!confirm(`Detach the child "${slug}"? It gets a copy of its component that nothing else uses, and later fixes to the original won't reach it.`)) return;
  try {
    const out = await api.detachChild(props.id, slug);
    await Promise.all([surfaces.refresh(), flows.refresh()]);
    draft.value = component.value === undefined ? null : { ...component.value };
    savedNote.value = `"${slug}" is now made of ${out.component.name}.`;
  } catch (e) {
    saveError.value = e instanceof Error ? e.message : String(e);
  }
}

/** "Save as component" (composition spec §7.1): the key's binding becomes a one-control component, and a child takes its place. */
async function saveAsComponent() {
  const control = props.control;
  const binding = control === undefined ? undefined : byControl.value.get(control);
  const spec = draft.value?.controls.find((c) => c.id === control);
  if (control === undefined || binding === undefined || spec === undefined || draft.value === null) return;
  const name = prompt("The new component's name")?.trim();
  if (!name) return;
  try {
    const made = await surfaces.saveComponent({
      id: "",
      name,
      slug: "",
      controls: [{ id: "key", inputs: spec.inputs, outputs: spec.outputs }],
      bindings: [{ ...binding, control: "key" }],
    });
    const t = made.component;
    const slug = freshChildSlug(draft.value, t.slug);
    patch({ children: { ...(draft.value.children ?? {}), [slug]: { template: t.id, controls: { key: control } } } });
    if (await saveSettings(bindings.value.filter((b) => b.control !== control))) savedNote.value = `${control} is now a "${name}" child.`;
  } catch (e) {
    const found = e instanceof ApiError ? e.problems : null;
    saveError.value = found !== null ? found.errors.map((p) => p.message).join(" ") : e instanceof Error ? e.message : String(e);
  }
}

// ---- The key's chain of containers (composition spec §7.1) ----

const chain = computed<ChainLink[]>(() =>
  props.control === undefined || draft.value === null ? [] : chainAt(draft.value, props.control, surfaces.component),
);
function bindingText(source: unknown): string {
  const conn = connOf(source as Source);
  if (conn !== undefined) return catalog.alias(conn);
  const v = literalBinding(source as Source);
  if (v !== undefined) return literalText(v);
  // A `{scope}` ref (dataflow §8) reads as `params.camera`, which `toExpr` doesn't know.
  const ref = (source as { ref?: { scope?: string; path?: unknown[] } }).ref;
  if (ref?.scope !== undefined) return [ref.scope, ...(ref.path ?? [])].join(".");
  return toExpr(source as Source, aliases.value) ?? "from state";
}
/** "Tally key, camera = Cam B, in Camera strip, in Cameras": deepest first. */
const chainText = computed(() => {
  if (chain.value.length === 0 || draft.value === null) return null;
  const links = [...chain.value].reverse().map((l) => {
    const name = l.template?.name ?? (typeof l.child.template === "string" ? l.child.template : `what ${l.child.template.param} holds`);
    const params = Object.entries(l.child.params ?? {}).map(([k, v]) => `${k} = ${bindingText(v)}`);
    return [name, ...params].join(", ");
  });
  return [...links, draft.value.name].join(", in ");
});

async function remove() {
  const p = component.value;
  if (p === undefined) return;
  const n = bindings.value.length;
  const also = n === 0 ? "" : ` Its ${n} ${n === 1 ? "binding is" : "bindings are"} deleted too.`;
  if (!confirm(`Delete "${p.name}"?${also}`)) return;
  try {
    await surfaces.removeComponent(p.id);
    navigate({ tab: "surfaces" });
  } catch (e) {
    saveError.value = e instanceof Error ? e.message : String(e);
  }
}
</script>

<template>
  <p>
    <a :href="hrefOf({ tab: 'surfaces' })">← Surfaces and pages</a>
  </p>
  <p
    v-if="component === undefined || draft === null"
    class="muted panel"
  >
    {{ surfaces.loaded ? "No such component." : "Loading…" }}
  </p>
  <template v-else>
    <section class="panel">
      <div class="row title">
        <h2>{{ component.name }}</h2>
        <span class="muted">
          <template v-if="shownOn.length > 0">
            Showing on
            <template
              v-for="(s, i) in shownOn"
              :key="s.id"
            >{{ i > 0 ? ", " : "" }}<a :href="hrefOf({ tab: 'surfaces', surface: s.id })">{{ s.name }}</a></template>
          </template>
          <template v-else>Not on any surface right now</template>
        </span>
      </div>
      <p
        v-if="loadError"
        class="error"
      >
        {{ loadError }}
      </p>
      <div class="editor">
        <div
          class="grid"
          :style="{
            gridTemplateColumns: `repeat(${grid.cols}, var(--key))`,
            gridTemplateRows: `repeat(${grid.rows}, var(--key))`,
          }"
          role="listbox"
          aria-label="Controls"
          @keydown="move"
        >
          <button
            v-for="cell in grid.cells"
            :key="cell.control.id"
            type="button"
            class="key"
            role="option"
            :style="{ gridColumn: `${cell.x + 1} / span ${cell.w}`, gridRow: `${cell.y + 1} / span ${cell.h}` }"
            :aria-selected="cell.control.id === control"
            :aria-label="`Control ${cell.control.id}${byControl.has(cell.control.id) ? ', bound' : ''}`"
            :class="{ selected: cell.control.id === control, failing: failing(cell.control.id), plain: !hasImage(cell.control.id) }"
            :data-control="cell.control.id"
            @click="select(cell.control.id)"
          >
            <img
              v-if="results.get(cell.control.id)?.preview"
              :src="`data:image/png;base64,${results.get(cell.control.id)!.preview!.image}`"
              alt=""
            >
            <span
              v-else
              class="key-id"
            >{{ cell.control.id }}</span>
            <span
              v-if="covered.has(cell.control.id)"
              class="child-tag"
              :title="`Child ${covered.get(cell.control.id)}`"
            >{{ covered.get(cell.control.id) }}</span>
            <span
              v-if="triggered.has(cell.control.id)"
              class="mark"
              title="A flow triggers on this key"
            />
          </button>
        </div>
        <div class="selected-key">
          <p
            v-if="candidates !== null && controls.includes(control!)"
            class="muted candidates"
          >
            {{ candidates }}
          </p>
          <p
            v-if="control !== undefined && controls.includes(control) && !hasImage(control)"
            class="muted"
          >
            {{ control }} has no image output here, so its look can't be bound. It can have helpers, and
            flows can trigger on it.
          </p>
          <p
            v-if="chainText !== null"
            class="chain"
            data-testid="chain"
          >
            {{ chainText }}
          </p>
          <ChildPanel
            v-if="control !== undefined && childModel !== null && selectedChild !== null"
            :key="`${component.id}/${selectedChild.slug}`"
            v-model="childModel"
            :container="draft"
            :slug="selectedChild.slug"
            :problems="problems"
            :readonly="isInstance"
            @save="saveSettings()"
            @remove="removeChild(selectedChild.slug)"
            @detach="detachChild(selectedChild.slug)"
          />
          <template v-else-if="control !== undefined && controls.includes(control)">
            <p
              v-if="isInstance"
              class="muted"
            >
              Its bindings are its template's. Open the template to change them.
            </p>
            <BindingEditor
              v-else
              :key="`${component.id}/${control}`"
              :component="component"
              :control="control"
              :stored="byControl.get(control)"
              :runtime="runtimeFor"
              :image="hasImage(control)"
              @saved="load"
              @add-param="addParam"
            />
            <div
              v-if="!isInstance"
              class="place"
            >
              <h4>Or put a component here</h4>
              <div class="row">
                <select
                  v-model="placeId"
                  aria-label="Component to place"
                >
                  <option
                    value=""
                    disabled
                  >
                    {{ palette.length === 0 ? "No components to place yet" : "Pick a component" }}
                  </option>
                  <option
                    v-for="c in palette"
                    :key="c.id"
                    :value="c.id"
                  >
                    {{ c.name }} ({{ c.controls.length }} {{ c.controls.length === 1 ? "control" : "controls" }})
                  </option>
                </select>
                <button
                  type="button"
                  class="secondary"
                  :disabled="placeId === ''"
                  @click="place"
                >
                  Place on {{ control }}
                </button>
                <button
                  v-if="byControl.has(control)"
                  type="button"
                  class="secondary"
                  title="Turn this key's binding into a component of its own, with a child here in its place"
                  @click="saveAsComponent"
                >
                  Save as component…
                </button>
              </div>
              <small
                v-if="placeError"
                class="error"
              >{{ placeError }}</small>
            </div>
          </template>
          <p
            v-else
            class="muted"
          >
            Pick a control to bind what it shows: a label, a text colour and a background, each from live state.
          </p>
        </div>
      </div>
    </section>

    <form
      class="panel"
      novalidate
      @submit.prevent="saveSettings()"
    >
      <h3>Settings</h3>
      <div class="row">
        <div class="field">
          <label for="component-name">Name</label>
          <input
            id="component-name"
            :value="draft.name"
            autocomplete="off"
            @input="patch({ name: ($event.target as HTMLInputElement).value })"
          >
          <small
            v-if="draft.show !== undefined"
            class="hint"
          >
            {{ component.controls.length }} {{ component.controls.length === 1 ? "control" : "controls" }}, copied from a
            surface when it was made. A surface shows it if it has each of them.
          </small>
          <small
            v-else
            class="hint"
          >
            {{ component.controls.length }} {{ component.controls.length === 1 ? "control" : "controls" }}. Placed on a
            page, each takes one of the page's keys.
          </small>
        </div>
      </div>
      <div class="row">
        <div class="field">
          <label for="component-shown">Shown as</label>
          <select
            id="component-shown"
            :value="showPreset"
            @change="pickShowPreset(($event.target as HTMLSelectElement).value as ShowPreset)"
          >
            <option
              v-for="p in showPresets"
              :key="p"
              :value="p"
            >
              {{ showPresetNames[p] }}
            </option>
          </select>
        </div>
        <div
          v-if="showPreset === 'section'"
          class="field"
        >
          <label for="component-group">Group</label>
          <input
            id="component-group"
            v-model.lazy="group"
            autocomplete="off"
          >
          <small class="hint">A region of the deck with its own current component.</small>
        </div>
        <div
          v-else-if="showPreset === 'shift'"
          class="field"
        >
          <label for="component-shift">Held key</label>
          <input
            id="component-shift"
            v-model.lazy="shift"
            autocomplete="off"
          >
          <small class="hint">A key on the surface. For a latching shift, use a condition on a toggle helper.</small>
        </div>
        <small
          v-else-if="showPreset === 'popover'"
          class="hint"
        >Opened by navigating the <code>popover</code> group to it, closed by navigating it to nothing.</small>
        <small
          v-else-if="showPreset === 'overlay'"
          class="hint"
        >Over everything, changing only what it binds: a lock, rehearsal grey.</small>
        <small
          v-else-if="showPreset === 'none'"
          class="hint"
        >Placed inside other components as a child.</small>
      </div>
      <SourceInput
        v-if="showPreset === 'while'"
        v-model="condition"
        label="Condition"
        expect="boolean"
        top
      />
      <details
        v-if="showPreset !== 'none'"
        class="advanced"
      >
        <summary>Advanced</summary>
        <div class="row">
          <div class="field">
            <label for="component-when">Active</label>
            <select
              id="component-when"
              :value="preset"
              @change="pickPreset(($event.target as HTMLSelectElement).value as Preset)"
            >
              <option
                v-for="p in presets"
                :key="p"
                :value="p"
              >
                {{ presetNames[p] }}
              </option>
            </select>
          </div>
          <div
            v-if="preset === 'nav'"
            class="field"
          >
            <label for="component-group-adv">Group</label>
            <input
              id="component-group-adv"
              v-model.lazy="group"
              autocomplete="off"
            >
          </div>
          <div class="field">
            <label for="component-level">Level</label>
            <select
              id="component-level"
              v-model="level"
            >
              <option
                v-for="l in levels"
                :key="l"
                :value="l"
              >
                {{ l }}
              </option>
            </select>
          </div>
          <div class="field">
            <label for="component-cascade">Covers</label>
            <select
              id="component-cascade"
              v-model="cascade"
            >
              <option value="replace">
                its keys entirely
              </option>
              <option value="through">
                only what it binds
              </option>
            </select>
          </div>
          <div class="field">
            <label for="component-rank">Rank</label>
            <input
              v-if="rank !== null"
              id="component-rank"
              type="number"
              min="0"
              max="99"
              :value="rank"
              @change="rank = Number(($event.target as HTMLInputElement).value) || 0"
            >
            <small
              v-else
              class="hint"
            >Follows state</small>
            <small class="hint">Within its level: higher wins, then whichever became active last.</small>
          </div>
        </div>
        <p
          v-if="compiled !== null"
          class="muted"
        >
          Active when <code>{{ compiled }}</code>
        </p>
      </details>
      <div class="row">
        <button type="submit">
          Save
        </button>
        <button
          type="button"
          class="secondary danger"
          @click="remove"
        >
          Delete
        </button>
        <span
          v-if="saveError"
          class="error"
          role="alert"
        >{{ saveError }}</span>
        <span
          v-else-if="savedNote"
          class="muted"
          role="status"
        >{{ savedNote }}</span>
      </div>
    </form>

    <section
      v-if="isInstance"
      class="panel"
    >
      <h3>Instance</h3>
      <InstancePanel
        v-model:template="instanceTemplate"
        v-model:params="instanceParams"
        v-model:each="instanceEach"
        kind="component"
        :templates="templates"
        :home="homeOf('component', component)"
        :problems="problems"
        :saved="true"
        :for-each="draft.show !== undefined"
        :self-id="component.id"
        @detach="detachInstance"
      />
      <button
        type="button"
        @click="saveSettings()"
      >
        Save
      </button>
    </section>
    <section
      v-else
      class="panel"
    >
      <h3>Params</h3>
      <ParamDefsEditor
        v-model="paramDefs"
        kind="component"
        :problems="problems"
        :self-id="component.id"
      />
      <div class="row">
        <button
          type="button"
          @click="saveSettings()"
        >
          Save
        </button>
        <button
          v-if="Object.keys(paramDefs).length > 0"
          type="button"
          class="secondary"
          title="A shown component that uses this one with its own params"
          @click="makeInstance"
        >
          New shown instance…
        </button>
      </div>
    </section>

    <template v-if="!isInstance">
      <DeclaredPanels
        ref="declaredPanels"
        v-model="declared"
        :owner="component.id"
        :owner-name="component.name"
        what="component"
        :home="homeOf('component', component)"
        :param-names="Object.keys(paramDefs)"
        :problems="problems"
        :local-errors="declaredErrors"
        controls
        @chosen="chose"
      />
      <section class="panel row">
        <button
          type="button"
          :disabled="declaredPanels?.anyBad ?? false"
          @click="saveSettings()"
        >
          Save
        </button>
        <span
          v-if="saveError"
          class="error"
          role="alert"
        >{{ saveError }}</span>
      </section>
    </template>

    <section
      v-if="!isInstance"
      class="panel"
    >
      <h3>Flows</h3>
      <OwnedFlows
        :owner="component.id"
        :owner-name="component.name"
        kind="component"
        :first-control="control ?? component.controls[0]?.id"
      />
    </section>
  </template>
</template>

<style scoped>
.title {
  justify-content: space-between;
  margin-bottom: 0.75rem;
}

.title h2 {
  margin: 0;
}

.editor {
  --key: 64px;
  display: flex;
  flex-wrap: wrap;
  gap: 1.5rem;
  align-items: flex-start;
}

.grid {
  display: inline-grid;
  gap: 8px;
  padding: 12px;
  border-radius: 14px;
  background: #0b0b0c;
  position: sticky;
  top: 1rem;
}

.key {
  position: relative;
  width: 100%;
  height: 100%;
  padding: 0;
  border: none;
  border-radius: 8px;
  overflow: hidden;
  background: #000;
  box-shadow: 0 0 0 1px #26272b;
}

.key img {
  display: block;
  width: 100%;
  height: 100%;
}

.key.selected {
  box-shadow: 0 0 0 3px var(--accent);
}

.key.failing::after {
  content: "";
  position: absolute;
  inset: 0;
  border: 2px solid #fc8181;
  border-radius: 8px;
}

.key:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}

.key-id {
  color: #5d6068;
  font-size: 0.8em;
}

.mark {
  position: absolute;
  left: 5px;
  bottom: 5px;
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #6b9cf0;
}

.child-tag {
  position: absolute;
  right: 3px;
  top: 3px;
  padding: 0 4px;
  border-radius: 4px;
  background: #2b4a7a;
  color: #dbe6ff;
  font-size: 0.65em;
  max-width: 90%;
  overflow: hidden;
  text-overflow: ellipsis;
}

.chain {
  margin-top: 0;
  font-weight: 600;
}

.place {
  margin-top: 1rem;
}

.advanced summary {
  cursor: pointer;
  margin: 0.5rem 0;
}

.candidates {
  margin-top: 0;
}

.selected-key {
  flex: 1;
  min-width: min(100%, 26rem);
}

.key.plain {
  background: #16171a;
}

button.danger {
  border-color: var(--bad);
  color: var(--bad);
}
</style>
