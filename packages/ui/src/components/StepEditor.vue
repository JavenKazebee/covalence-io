<script setup lang="ts">
import { computed, watch } from "vue";
import { stepsBefore } from "../flows/expr";
import {
  BUILT_IN_KINDS,
  CORE,
  freshStepId,
  isDuration,
  newArmDraft,
  ownForm,
  paramProblems,
  pluginOf,
  problemsAt,
  valuesOf,
  type PathSegment,
  type ShownProblem,
  type StepContext,
  type StepDraft,
  type TargetConstraint,
  type TargetKey,
} from "../flows/model";
import { fieldsOf, initialValues } from "../forms/schema";
import { newSource, type Expect, type Json } from "../sources/model";
import { useCatalogStore } from "../stores/catalog";
import { useFlowsStore } from "../stores/flows";
import { useSurfacesStore } from "../stores/surfaces";
import { componentManifest, declaringComponent } from "../surfaces/model";
import ExprInput from "./ExprInput.vue";
import SchemaForm from "./SchemaForm.vue";
import SourceInput from "./SourceInput.vue";
import StepList from "./StepList.vue";

/**
 * One step of the flow editor (flow spec §8.3): an action with a params form,
 * a wait, a wait-until, a set, or a branch with its own step lists.
 */
const props = defineProps<{
  index: number;
  count: number;
  /** Where the step sits in the flow: `["body", 1]`, `["body", 1, "arms", 0, "steps", 2]`. */
  path: PathSegment[];
  /** Every problem in the flow; the step picks its own. */
  problems: ShownProblem[];
  localErrors: Map<number, Record<string, string>>;
  ctx: StepContext;
  /** The only step, edited on its own (a key's "When pressed"): no number, kind, moving or removing. */
  solo?: boolean;
  /** The owner's params, which an action's params can follow; absent where there are none to offer. */
  paramNames?: string[];
}>();
const step = defineModel<StepDraft>({ required: true });
const emit = defineEmits<{ move: [by: -1 | 1]; remove: []; reshape: [path: PathSegment[]]; newParam: [key: string] }>();

const catalog = useCatalogStore();
const surfaces = useSurfacesStore();
const flows = useFlowsStore();
const conn = computed(() =>
  step.value.targetKey === "conn" ? (catalog.connections.find((c) => c.id === step.value.conn) ?? null) : null,
);
/** A target that follows state, typed by its constraint (plugin protocol §13.9). */
const held = computed(() => step.value.targetSource !== null);
/**
 * The actions' manifest: a surface's, component's or flow's own, a
 * connection's plugin's, or a held one's constraint's. A component's are its
 * kind's and the ones it declares (composition spec §7.5).
 */
const manifest = computed(() => {
  const c = step.value.constraint;
  const template = held.value && c !== null && "template" in c ? surfaces.component(c.template) : undefined;
  if (template !== undefined) {
    const kind = catalog.manifest("component");
    return kind === null ? null : componentManifest(kind, template);
  }
  const plugin = pluginOf(step.value) ?? (held.value ? undefined : conn.value?.plugin);
  const m = plugin === undefined ? null : catalog.manifest(plugin);
  if (m === null || step.value.targetKey !== "component" || held.value) return m;
  return componentManifest(m, declaringComponent(step.value.conn, surfaces.components));
});
const actions = computed(() => manifest.value?.actions ?? []);
const action = computed(() => actions.value.find((a) => a.id === step.value.action) ?? null);
const fields = computed(() => (action.value === null ? [] : fieldsOf(action.value.params)));
const prefix = computed(() => `step-${step.value.key}`);

const kindLabel: Record<StepDraft["kind"], string> = {
  action: "action",
  wait: "wait",
  waitUntil: "wait until",
  set: "set",
  branch: "branch",
  call: "call",
  stop: "stop",
};

/** Steps an expression here can read, as `steps.<id>`. */
const known = computed(() => stepsBefore(props.ctx.body, step.value));
const current = computed(() => props.ctx.position.includes(step.value.id));

const at = (...rest: PathSegment[]) => problemsAt(props.problems, [...props.path, ...rest]);
/** Problems for the step itself: not its fields shown elsewhere, nor its nested steps. */
const ownProblems = computed(() =>
  problemsAt(
    props.problems,
    props.path,
    ["params", "for", "until", "path", "value", "arms", "else"].map((k) => [...props.path, k]),
  ),
);
const paramErrors = computed(() => ({
  ...paramProblems(props.problems, props.path),
  ...props.localErrors.get(step.value.key),
}));

// A manifest that loads after the editor opened fills the form from the stored params.
watch(
  fields,
  (next) => {
    if (next.length > 0 && Object.keys(step.value.values).length === 0) {
      step.value.values = valuesOf(next, step.value.params);
    }
  },
  { immediate: true },
);

/** A new target or action starts from that action's defaults, and renames an ID still left as generated. */
function retarget(actionId: string) {
  const s = step.value;
  const generated = new RegExp(`^(step|${s.action || "step"})\\d+$`).test(s.id);
  s.action = actionId;
  s.params = {};
  s.sources = {};
  const def = manifest.value?.actions.find((a) => a.id === actionId);
  s.values = def === undefined || ownForm(s) ? {} : initialValues(fieldsOf(def.params));
  if (ownForm(s)) s.params = ownDefaults(actionId);
  if (generated && actionId !== "") s.id = freshStepId(actionId, [...props.ctx.all].filter((id) => id !== s.id));
}

/**
 * The target `<select>`'s options, each `<key>\u0000<id>` for a fixed one,
 * or `held\u0000<constraint as JSON>` for one that follows state.
 */
const SEP = "\u0000";
const fixedValue = (key: TargetKey, id: string) => `${key}${SEP}${id}`;
const heldValue = (key: TargetKey, c: TargetConstraint) => `held${SEP}${key}${SEP}${JSON.stringify(c)}`;
const kindNames: Record<string, string> = { surface: "surface", component: "component", flow: "flow" };

/** Connections that take actions: every one but `core`, which has none. */
const targetConns = computed(() => catalog.connections.filter((c) => c.id !== CORE));

/** Plugins with a connection; component templates; and the kinds, for a target held in a variable. */
const heldOptions = computed(() => {
  const plugins = [...new Set(catalog.connections.filter((c) => c.id !== CORE).map((c) => c.plugin))].map((id) => ({
    value: heldValue("conn", { plugin: id }),
    name: `The ${catalog.manifest(id)?.name ?? id} in a variable…`,
  }));
  const kinds = BUILT_IN_KINDS.map((k) => ({ value: heldValue(k, { kind: k }), name: `The ${kindNames[k]} in a variable…` }));
  const templates = surfaces.components
    .filter((c) => c.template === undefined && Object.keys(c.params ?? {}).length > 0)
    .map((c) => ({ value: heldValue("component", { template: c.id }), name: `The ${c.name} in a variable…` }));
  return [...plugins, ...kinds, ...templates];
});

const targetValue = computed(() => {
  const s = step.value;
  return s.targetSource === null
    ? fixedValue(s.targetKey, s.conn)
    : heldValue(s.targetKey, s.constraint ?? { kind: s.targetKey === "conn" ? "connection" : s.targetKey });
});
/** What's picked, when it isn't one of the options: a held target with a constraint the editor doesn't offer, or an unknown ID. */
const targetUnlisted = computed(() => {
  const v = targetValue.value;
  const listed = [
    ...catalog.connections.filter((c) => c.id !== CORE).map((c) => fixedValue("conn", c.id)),
    ...surfaces.surfaces.map((x) => fixedValue("surface", x.id)),
    ...surfaces.shown.map((x) => fixedValue("component", x.id)),
    ...flows.flows.map((f) => fixedValue("flow", f.id)),
    ...heldOptions.value.map((o) => o.value),
  ];
  return listed.includes(v) ? null : v;
});
const targetLabel = computed(() => {
  const s = step.value;
  if (s.targetSource !== null) return `The ${s.targetKey === "conn" ? "connection" : s.targetKey} in a variable`;
  if (s.conn === "") return "Pick a target";
  return s.targetKey === "conn" ? s.conn : `${s.targetKey} ${s.conn}`;
});

function pickTarget(value: string) {
  const s = step.value;
  const parts = value.split(SEP);
  if (parts[0] === "held") {
    const key = parts[1] as TargetKey;
    s.targetKey = key;
    s.conn = "";
    s.targetSource ??= { ref: { root: "vars", path: [key === "conn" ? "target" : key === "surface" ? "deck" : key] } };
    s.constraint = JSON.parse(parts.slice(2).join(SEP)) as TargetConstraint;
  } else {
    s.targetKey = parts[0] as TargetKey;
    s.conn = parts.slice(1).join(SEP);
    s.targetSource = null;
    s.constraint = null;
  }
  const list = manifest.value?.actions ?? [];
  retarget(list.some((a) => a.id === s.action) ? s.action : (list[0]?.id ?? ""));
}

/** A fresh `navigate` shows the first shown component; a fresh `inject` presses the first key. */
function ownDefaults(action: string): Record<string, Json> {
  switch (action) {
    case "navigate":
      return { component: surfaces.shown[0]?.id ?? null };
    case "inject":
      return { control: "k0", input: "down" };
    default:
      return {};
  }
}

// ---- call: a flow with a `call` trigger, and its inputs ----

/** Flows a `call` step can start (flow spec §8.3). */
const callable = computed(() => flows.flows.filter((f) => f.triggers.some((t) => t.kind === "call")));
const callee = computed(() => flows.flows.find((f) => f.id === step.value.flow) ?? null);
/** The callee's inputs, and any the step gives that it doesn't declare, so they can be removed. */
const calleeInputs = computed(() => {
  const declared = Object.entries(callee.value?.inputs ?? {}).map(([name, def]) => ({ name, def, known: true }));
  const extra = Object.keys(step.value.inputs)
    .filter((name) => !declared.some((d) => d.name === name))
    .map((name) => ({ name, def: undefined, known: false }));
  return [...declared, ...extra];
});
const expectOf = (type: string | undefined): Expect =>
  type === "boolean" ? "boolean" : type === "number" || type === "integer" ? "number" : type === "string" ? "text" : "any";

function pickCallee(id: string) {
  step.value.flow = id;
  step.value.inputs = {};
}

function setGiven(name: string, on: boolean) {
  if (!on) {
    delete step.value.inputs[name];
    return;
  }
  const def = callee.value?.inputs?.[name];
  step.value.inputs[name] = newSource("literal", expectOf(def?.type));
}

// ---- stop: the flow's outputs ----

const outputNames = computed(() => Object.keys(props.ctx.outputs));

function setOutput(name: string, on: boolean) {
  if (!on) {
    delete step.value.outputs[name];
    return;
  }
  step.value.outputs[name] = newSource("literal", expectOf(props.ctx.outputs[name]?.type));
}

/** The controls the shown components list, to pick from. */
const controlIds = computed(() => [...new Set(surfaces.shown.flatMap((l) => l.controls.map((c) => c.id)))]);

const pressInputs: Record<string, string> = {
  down: "Press",
  up: "Release",
  turn: "Turn",
  value: "Move to",
  touch: "Touch",
};

// ---- wait ----

function toggleWaitExpr() {
  const s = step.value;
  if (s.forSource === null) {
    s.forSource = { expr: s.for.trim() === "" ? "" : JSON.stringify(s.for.trim()) };
  } else {
    s.forSource = null;
    if (!isDuration(s.for.trim())) s.for = "1s";
  }
}

// ---- set ----

const setRoot = computed({
  get: () => step.value.path.match(/^(vars|state)\./)?.[1] ?? "local",
  set: (root: string) => (step.value.path = `${root}.${setName.value}`),
});
const setName = computed({
  get: () => step.value.path.replace(/^(local|vars|state)\./, ""),
  set: (name: string) => (step.value.path = `${setRoot.value}.${name.trim()}`),
});
const setHints: Record<string, string> = {
  local: "Lasts for this run.",
  vars: "A user variable, readable everywhere.",
  state: "A writable value of the custom connection or component that owns this flow.",
};

// ---- branch ----

function addArm() {
  step.value.arms.push(newArmDraft());
}

function removeArm(index: number) {
  step.value.arms.splice(index, 1);
  emit("reshape", props.path);
}

function toggleElse() {
  step.value.otherwise = step.value.otherwise === null ? [] : null;
  emit("reshape", props.path);
}
</script>

<template>
  <li
    class="step"
    :class="{ disabled: !step.enabled, current, block: step.kind === 'branch' }"
    :data-step="step.id"
  >
    <div
      v-if="!solo"
      class="row step-head"
    >
      <span class="step-no">{{ index + 1 }}</span>
      <span class="badge muted">{{ kindLabel[step.kind] }}</span>
      <input
        v-model="step.name"
        class="step-name"
        :placeholder="step.kind === 'action' ? action?.name ?? 'Action' : step.id"
        :aria-label="`Step ${step.id} name`"
      >
      <label class="muted"><input
        v-model="step.enabled"
        type="checkbox"
      > Enabled</label>
      <span class="spacer" />
      <button
        type="button"
        class="secondary icon"
        :disabled="index === 0"
        :aria-label="`Move step ${step.id} up`"
        title="Move up"
        @click="emit('move', -1)"
      >
        ↑
      </button>
      <button
        type="button"
        class="secondary icon"
        :disabled="index === count - 1"
        :aria-label="`Move step ${step.id} down`"
        title="Move down"
        @click="emit('move', 1)"
      >
        ↓
      </button>
      <button
        type="button"
        class="secondary icon"
        :aria-label="`Remove step ${step.id}`"
        title="Remove"
        @click="emit('remove')"
      >
        ×
      </button>
    </div>

    <template v-if="step.kind === 'action'">
      <div class="row">
        <div class="field">
          <label :for="`${prefix}-conn`">Target</label>
          <select
            :id="`${prefix}-conn`"
            :value="targetValue"
            @change="pickTarget(($event.target as HTMLSelectElement).value)"
          >
            <option
              v-if="targetUnlisted !== null"
              :value="targetUnlisted"
            >
              {{ targetLabel }}
            </option>
            <optgroup label="Connections">
              <option
                v-for="c in targetConns"
                :key="c.id"
                :value="fixedValue('conn', c.id)"
              >
                {{ c.alias }}
              </option>
            </optgroup>
            <optgroup label="Surfaces">
              <option
                v-for="x in surfaces.surfaces"
                :key="x.id"
                :value="fixedValue('surface', x.id)"
              >
                {{ x.name }}
              </option>
            </optgroup>
            <optgroup label="Components">
              <option
                v-for="x in surfaces.shown"
                :key="x.id"
                :value="fixedValue('component', x.id)"
              >
                {{ x.name }}
              </option>
            </optgroup>
            <optgroup label="Flows">
              <option
                v-for="f in flows.flows"
                :key="f.id"
                :value="fixedValue('flow', f.id)"
              >
                {{ f.name }}
              </option>
            </optgroup>
            <optgroup label="In a variable">
              <option
                v-for="o in heldOptions"
                :key="o.value"
                :value="o.value"
              >
                {{ o.name }}
              </option>
            </optgroup>
          </select>
        </div>
        <div
          v-if="step.targetSource !== null"
          class="field"
        >
          <label>Held in</label>
          <SourceInput
            v-model="step.targetSource"
            label="Target"
            :forms="['ref', 'expr']"
            :problems="at('target')"
            :known="known"
            :all="ctx.all"
          />
          <small class="hint">{{ step.targetKey === "conn" ? `A connection of ${manifest?.name ?? "its plugin"}` : `A ${step.targetKey}` }}, by ID.</small>
        </div>
        <div class="field">
          <label :for="`${prefix}-action`">Action</label>
          <select
            :id="`${prefix}-action`"
            :value="step.action"
            :disabled="manifest === null"
            @change="retarget(($event.target as HTMLSelectElement).value)"
          >
            <option
              v-if="action === null"
              :value="step.action"
            >
              {{ step.action }}
            </option>
            <option
              v-for="a in actions"
              :key="a.id"
              :value="a.id"
            >
              {{ a.name }} ({{ a.id }})
            </option>
          </select>
        </div>
      </div>
      <div
        v-if="ownForm(step)"
        class="row core"
      >
        <template v-if="step.action === 'navigate'">
          <div class="field">
            <label :for="`${prefix}-component`">To page</label>
            <select
              :id="`${prefix}-component`"
              :value="step.params.component ?? ''"
              @change="step.params.component = ($event.target as HTMLSelectElement).value || null"
            >
              <option value="">
                Nothing
              </option>
              <option
                v-for="l in surfaces.shown"
                :key="l.id"
                :value="l.id"
              >
                {{ l.name }}
              </option>
            </select>
          </div>
        </template>
        <template v-else-if="step.action === 'inject'">
          <div class="field">
            <label :for="`${prefix}-input`">Do</label>
            <select
              :id="`${prefix}-input`"
              :value="step.params.input"
              @change="step.params.input = ($event.target as HTMLSelectElement).value"
            >
              <option
                v-for="(name, input) in pressInputs"
                :key="input"
                :value="input"
              >
                {{ name }}
              </option>
            </select>
          </div>
          <div class="field">
            <label :for="`${prefix}-control`">Control</label>
            <input
              :id="`${prefix}-control`"
              :value="step.params.control"
              :list="`${prefix}-controls`"
              spellcheck="false"
              @input="step.params.control = ($event.target as HTMLInputElement).value"
            >
            <datalist :id="`${prefix}-controls`">
              <option
                v-for="c in controlIds"
                :key="c"
                :value="c"
              />
            </datalist>
          </div>
          <div
            v-if="step.params.input === 'turn' || step.params.input === 'value'"
            class="field"
          >
            <label :for="`${prefix}-value`">{{ step.params.input === "turn" ? "Detents" : "Value" }}</label>
            <input
              :id="`${prefix}-value`"
              type="number"
              step="any"
              :value="step.params.value ?? ''"
              @change="step.params.value = Number(($event.target as HTMLInputElement).value)"
            >
          </div>
        </template>
        <small
          v-for="(p, j) in at('params')"
          :key="j"
          :class="p.warning ? 'warn' : 'error'"
        >{{ p.message }}</small>
      </div>
      <SchemaForm
        v-if="action !== null && !ownForm(step)"
        v-model="step.values"
        v-model:sources="step.sources"
        :fields="fields"
        :errors="paramErrors"
        :alias="conn?.alias"
        :manifest="manifest"
        :id-prefix="`${prefix}-param`"
        :known="known"
        :all="ctx.all"
        :param-names="paramNames"
        @new-param="emit('newParam', $event)"
      />
      <p
        v-else-if="step.conn !== '' && manifest === null"
        class="muted"
      >
        This target's actions haven't loaded, so its params can't be edited. Saving keeps them:
        <code>{{ JSON.stringify(step.params) }}</code>
      </p>
    </template>

    <div
      v-else-if="step.kind === 'wait'"
      class="field wide"
    >
      <div class="label-row">
        <label :for="`${prefix}-for`">Duration</label>
        <button
          type="button"
          class="secondary mode"
          :class="{ on: step.forSource !== null }"
          :aria-pressed="step.forSource !== null"
          aria-label="Duration as an expression"
          :title="step.forSource === null ? 'Follow state' : 'Use a duration'"
          @click="toggleWaitExpr"
        >
          ƒx
        </button>
      </div>
      <template v-if="step.forSource === null">
        <input
          :id="`${prefix}-for`"
          v-model="step.for"
          placeholder="1s"
          spellcheck="false"
          autocomplete="off"
        >
        <small
          v-if="step.for.trim() !== '' && !isDuration(step.for.trim())"
          class="error"
        >Write it like 500ms, 2s or 1m30s.</small>
        <small
          v-else
          class="hint"
        >Like 500ms, 2s or 1m30s.</small>
      </template>
      <template v-else>
        <SourceInput
          v-model="step.forSource"
          label="Duration"
          :forms="['expr', 'ref', 'rules', 'map']"
          :problems="at('for')"
          :known="known"
          :all="ctx.all"
          fallback
        />
        <small class="hint">A duration like "2s", or milliseconds.</small>
      </template>
    </div>

    <div
      v-else-if="step.kind === 'waitUntil'"
      class="field wide"
    >
      <label>Until</label>
      <ExprInput
        v-model="step.until"
        label="Until"
        placeholder="vh.outputs[1].source == 3"
        :problems="at('until')"
        :known="known"
        :all="ctx.all"
      />
      <small class="hint">Done as soon as this is true: straight away, or when what it reads changes.</small>
    </div>

    <div
      v-else-if="step.kind === 'set'"
      class="row set"
    >
      <div class="field">
        <label :for="`${prefix}-path`">Set</label>
        <div class="row path">
          <select
            v-model="setRoot"
            aria-label="Local, variable or state"
          >
            <option value="local">
              local
            </option>
            <option value="vars">
              vars
            </option>
            <option
              v-if="ctx.state !== undefined || setRoot === 'state'"
              value="state"
            >
              state
            </option>
          </select>
          <span>.</span>
          <input
            :id="`${prefix}-path`"
            v-model="setName"
            :placeholder="setRoot === 'state' ? 'path' : 'name'"
            :list="setRoot === 'state' ? `${prefix}-state` : undefined"
            spellcheck="false"
            autocomplete="off"
          >
          <datalist
            v-if="setRoot === 'state'"
            :id="`${prefix}-state`"
          >
            <option
              v-for="p in ctx.state ?? []"
              :key="p"
              :value="p"
            />
          </datalist>
        </div>
        <small class="hint">{{ setHints[setRoot] }}</small>
        <small
          v-for="(p, i) in at('path')"
          :key="i"
          class="error"
        >{{ p.message }}</small>
      </div>
      <div class="field wide">
        <label>To</label>
        <ExprInput
          v-model="step.value"
          label="Value"
          placeholder="steps.route1.result"
          :problems="at('value')"
          :known="known"
          :all="ctx.all"
        />
      </div>
    </div>

    <div
      v-else-if="step.kind === 'call'"
      class="call"
    >
      <div class="row">
        <div
          v-if="typeof step.flow === 'object'"
          class="field"
        >
          <span class="label">Flow</span>
          <span>The flow in param <code>{{ step.flow.param }}</code></span>
          <small class="hint">The template's instances say which flow (composition §1.2).</small>
        </div>
        <div
          v-else
          class="field"
        >
          <label :for="`${prefix}-flow`">Flow</label>
          <select
            :id="`${prefix}-flow`"
            :value="step.flow"
            @change="pickCallee(($event.target as HTMLSelectElement).value)"
          >
            <option
              v-if="!callable.some((f) => f.id === step.flow)"
              :value="step.flow"
            >
              {{ callee?.name ?? (step.flow || "Pick a flow") }}
            </option>
            <option
              v-for="f in callable"
              :key="f.id"
              :value="f.id"
            >
              {{ f.name }}
            </option>
          </select>
          <small class="hint">Flows with a call trigger.</small>
        </div>
        <label class="check"><input
          type="checkbox"
          :checked="step.wait !== false"
          @change="step.wait = ($event.target as HTMLInputElement).checked ? null : false"
        > Wait for it, and take its outputs</label>
      </div>
      <div
        v-for="input in calleeInputs"
        :key="input.name"
        class="field wide"
      >
        <label class="check">
          <input
            type="checkbox"
            :checked="input.name in step.inputs"
            :disabled="input.def?.required === true && input.def?.default === undefined && input.name in step.inputs"
            @change="setGiven(input.name, ($event.target as HTMLInputElement).checked)"
          >
          <code>{{ input.name }}</code>
          <span
            v-if="!input.known"
            class="error"
          >not an input of this flow</span>
          <span
            v-else-if="input.def?.required === true && input.def?.default === undefined"
            class="muted"
          >required</span>
          <span
            v-else-if="input.def?.default !== undefined"
            class="muted"
          >has a default</span>
        </label>
        <SourceInput
          v-if="input.name in step.inputs"
          v-model="step.inputs[input.name]!"
          :label="`Input ${input.name}`"
          :expect="expectOf(input.def?.type)"
          :problems="at('inputs', input.name)"
          :known="known"
          :all="ctx.all"
        />
      </div>
      <small
        v-for="(p, j) in [...at('flow'), ...at('inputs').filter((p) => p.path.length === path.length + 1)]"
        :key="j"
        :class="p.warning ? 'warn' : 'error'"
      >{{ p.message }}</small>
      <small class="hint">Its result is <code>steps.{{ step.id }}.result</code>: the flow's outputs, or <code>{run}</code> if it doesn't wait.</small>
    </div>

    <div
      v-else-if="step.kind === 'stop'"
      class="stop"
    >
      <div class="field">
        <label :for="`${prefix}-status`">End the run as</label>
        <select
          :id="`${prefix}-status`"
          :value="step.status ?? 'ok'"
          @change="step.status = ($event.target as HTMLSelectElement).value === 'failed' ? 'failed' : null"
        >
          <option value="ok">
            Done
          </option>
          <option value="failed">
            Failed
          </option>
        </select>
      </div>
      <div
        v-if="step.status === 'failed'"
        class="field wide"
      >
        <label>Message</label>
        <ExprInput
          v-model="step.error"
          label="Message"
          placeholder="'camera offline'"
          :problems="at('error')"
          :known="known"
          :all="ctx.all"
        />
      </div>
      <div
        v-for="name in [...new Set([...outputNames, ...Object.keys(step.outputs)])]"
        :key="name"
        class="field wide"
      >
        <label class="check">
          <input
            type="checkbox"
            :checked="name in step.outputs"
            @change="setOutput(name, ($event.target as HTMLInputElement).checked)"
          >
          Output <code>{{ name }}</code>
          <span
            v-if="!(name in ctx.outputs)"
            class="error"
          >not one of the flow's outputs</span>
        </label>
        <SourceInput
          v-if="name in step.outputs"
          v-model="step.outputs[name]!"
          :label="`Output ${name}`"
          :expect="expectOf(ctx.outputs[name]?.type)"
          :problems="at('outputs', name)"
          :known="known"
          :all="ctx.all"
        />
      </div>
      <small
        v-if="outputNames.length === 0 && Object.keys(step.outputs).length === 0"
        class="hint"
      >Declare outputs under Inputs and outputs to hand values back to a caller.</small>
    </div>

    <div
      v-else-if="step.kind === 'branch'"
      class="branch"
    >
      <div
        v-for="(arm, a) in step.arms"
        :key="arm.key"
        class="arm"
        :data-arm="a"
      >
        <div class="row arm-head">
          <strong>{{ a === 0 ? "If" : "Else if" }}</strong>
          <ExprInput
            v-model="arm.when"
            :label="`Arm ${a + 1} condition`"
            placeholder="vars.mode == 'live'"
            :problems="at('arms', a, 'when')"
            :known="known"
            :all="ctx.all"
          />
          <button
            type="button"
            class="secondary icon"
            :aria-label="`Remove arm ${a + 1}`"
            title="Remove"
            @click="removeArm(a)"
          >
            ×
          </button>
        </div>
        <StepList
          v-model="arm.steps"
          :path="[...path, 'arms', a, 'steps']"
          :problems="problems"
          :local-errors="localErrors"
          :ctx="ctx"
          @reshape="(p) => emit('reshape', p)"
        />
      </div>
      <div
        v-if="step.otherwise !== null"
        class="arm"
      >
        <div class="row arm-head">
          <strong>Else</strong>
          <span class="spacer" />
          <button
            type="button"
            class="secondary icon"
            aria-label="Remove else"
            title="Remove"
            @click="toggleElse"
          >
            ×
          </button>
        </div>
        <StepList
          v-model="step.otherwise"
          :path="[...path, 'else']"
          :problems="problems"
          :local-errors="localErrors"
          :ctx="ctx"
          @reshape="(p) => emit('reshape', p)"
        />
      </div>
      <div class="row">
        <button
          type="button"
          class="secondary"
          @click="addArm"
        >
          Add else if
        </button>
        <button
          v-if="step.otherwise === null"
          type="button"
          class="secondary"
          @click="toggleElse"
        >
          Add else
        </button>
      </div>
    </div>

    <details class="advanced">
      <summary class="muted">
        ID, timeout and errors
      </summary>
      <div class="row">
        <div class="field">
          <label :for="`${prefix}-id`">Step ID</label>
          <input
            :id="`${prefix}-id`"
            v-model="step.id"
            spellcheck="false"
            autocomplete="off"
          >
          <small class="hint">Read later as <code>steps.{{ step.id || "…" }}</code>.</small>
        </div>
        <div class="field">
          <label :for="`${prefix}-timeout`">Timeout</label>
          <input
            :id="`${prefix}-timeout`"
            v-model="step.timeout"
            placeholder="None"
            spellcheck="false"
            autocomplete="off"
          >
          <small
            v-if="step.timeout.trim() !== '' && !isDuration(step.timeout.trim())"
            class="error"
          >Write it like 500ms, 2s or 1m30s.</small>
        </div>
        <div class="field">
          <label :for="`${prefix}-onerror`">On error</label>
          <select
            :id="`${prefix}-onerror`"
            v-model="step.onError"
          >
            <option value="fail">
              Fail the run
            </option>
            <option value="continue">
              Continue
            </option>
          </select>
        </div>
      </div>
    </details>

    <ul
      v-if="ownProblems.length > 0"
      class="problems"
    >
      <li
        v-for="(p, i) in ownProblems"
        :key="i"
        :class="p.warning ? 'warn' : 'error'"
      >
        {{ p.message }}
      </li>
    </ul>
  </li>
</template>

<style scoped>
.step {
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 0.75rem;
  background: var(--bg);
}

.step.disabled {
  opacity: 0.65;
}

.step.current {
  border-color: var(--accent);
  box-shadow: 0 0 0 1px var(--accent);
}

.step.block {
  background: var(--panel);
}

.step-head {
  margin-bottom: 0.5rem;
}

.step-no {
  font-weight: 600;
  min-width: 1.25rem;
}

.step-name {
  flex: 1;
  min-width: 10rem;
  max-width: 24rem;
}

.spacer {
  flex: 1;
}

button.icon {
  padding: 0.15rem 0.55rem;
}

.field.wide {
  max-width: 40rem;
  flex: 1;
}

.label-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 0.5rem;
}

button.mode {
  padding: 0 0.4rem;
  font-size: 0.85em;
  font-style: italic;
}

button.mode.on {
  background: var(--accent);
  color: #fff;
}

.set {
  align-items: start;
}

.path {
  gap: 0.25rem;
  flex-wrap: nowrap;
}

.path input {
  min-width: 6rem;
}

.branch {
  display: grid;
  gap: 0.5rem;
  margin-bottom: 0.5rem;
}

.arm {
  border-left: 3px solid var(--border);
  padding-left: 0.75rem;
}

.arm-head {
  align-items: start;
  margin-bottom: 0.5rem;
}

.arm-head strong {
  padding-top: 0.3rem;
  min-width: 3.5rem;
}

.advanced summary {
  cursor: pointer;
  margin-bottom: 0.5rem;
}
</style>
