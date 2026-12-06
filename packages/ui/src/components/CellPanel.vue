<script setup lang="ts">
import { computed, shallowRef, watch } from "vue";
import type { ShownProblem } from "../flows/model";
import type { Json, Source } from "../sources/model";
import {
  kindNames,
  kindOf,
  omit,
  reducerOptions,
  reducers,
  reducerSource,
  schemaTypes,
  valueOfKind,
  type CellFields,
  type CellKind,
  type Kind,
  type ReducerName,
  type SchemaType,
  type Sink,
} from "../variables/model";
import SinksEditor from "./SinksEditor.vue";
import SourceInput from "./SourceInput.vue";

/**
 * A declared value's own fields (dataflow spec §5): its value, computed from a
 * source or accumulated by a reducer, and the sinks it sends it to. A
 * variable, a helper and a custom connection's state leaf are edited here
 * alike. A variable and a state leaf can also be writable, with no `value`,
 * which `writable` offers, with a type and an initial value.
 */
const props = withDefaults(
  defineProps<{
    modelValue: CellFields;
    idPrefix: string;
    /** Offer "set by flows", with no `value`, and a type and an initial value. */
    writable?: boolean;
    /** A new reducer: a helper's steps on its control, a variable's names its events. */
    blankReducer: Source;
    /** What the options steer towards, for the hint. */
    optionsHint?: string;
    /** The server's problems under `value`. */
    problems?: ShownProblem[];
  }>(),
  { writable: false, optionsHint: "on, input, follow…", problems: () => [] },
);
const emit = defineEmits<{ "update:modelValue": [CellFields] }>();

function update(fields: Partial<CellFields>) {
  const next: CellFields = { ...props.modelValue, ...fields };
  for (const k of ["value", "to", "schema", "initial"] as const) if (next[k] === undefined) delete next[k];
  emit("update:modelValue", next);
}

const kinds = computed(() => (Object.keys(kindNames) as Kind[]).filter((k) => props.writable || k !== "writable"));
const kind = computed<Kind>({
  get: () => kindOf(props.modelValue),
  set: (k) => {
    if (k === "writable") update({ value: undefined, to: undefined });
    else update({ value: valueOfKind(props.modelValue.value, k as CellKind, props.blankReducer), initial: undefined });
  },
});

const computedValue = computed<Source>({
  get: () => props.modelValue.value ?? { expr: "" },
  set: (value) => update({ value }),
});

/** The reducer's `use`: a built-in, or a project's or plugin's transform as it's named. */
const use = computed(() => {
  const v = props.modelValue.value;
  return typeof v === "object" && v !== null && !Array.isArray(v) && "use" in v ? String(v.use) : "toggle";
});
const uses = computed<readonly string[]>(() => {
  const name = use.value.split("@")[0]!;
  return (reducers as readonly string[]).includes(name) ? reducers : [...reducers, use.value];
});
function setUse(name: string) {
  const options = reducerOptions(props.modelValue.value);
  update({ value: reducerSource(name as ReducerName, options) });
}

// The options as JSON text: what was typed, and whether it parses.
const optionsText = shallowRef("");
const bad = shallowRef(false);
watch(
  () => props.modelValue.value,
  (v) => {
    if (bad.value) return;
    const o = reducerOptions(v);
    optionsText.value = Object.keys(o).length === 0 ? "" : JSON.stringify(o, null, 2);
  },
  { immediate: true },
);
function editOptions(text: string) {
  optionsText.value = text;
  let parsed: Record<string, Json>;
  try {
    const v = text.trim() === "" ? {} : (JSON.parse(text) as Json);
    if (typeof v !== "object" || v === null || Array.isArray(v)) throw new Error("not an object");
    parsed = v;
  } catch {
    bad.value = true;
    return;
  }
  bad.value = false;
  update({ value: { ...parsed, use: use.value } as Source });
}
// ---- Type and initial value, for what can be writable ----

const type = computed<SchemaType>({
  get: () => props.modelValue.schema?.type ?? "any",
  set: (t) => {
    const rest = omit(props.modelValue.schema ?? {}, ["type"]);
    update({ schema: t === "any" ? (Object.keys(rest).length > 0 ? rest : undefined) : { ...rest, type: t } });
  },
});

const initialText = shallowRef("");
const initialBad = shallowRef(false);
watch(
  () => props.modelValue.initial,
  (v) => {
    if (!initialBad.value) initialText.value = v === undefined ? "" : JSON.stringify(v);
  },
  { immediate: true },
);
function editInitial(text: string) {
  initialText.value = text;
  if (text.trim() === "") {
    initialBad.value = false;
    update({ initial: undefined });
    return;
  }
  try {
    const parsed = JSON.parse(text) as Json;
    initialBad.value = false;
    update({ initial: parsed });
  } catch {
    initialBad.value = true;
  }
}

/** Whether the options or the initial value don't parse, so what holds the cell shouldn't be saved. */
const anyBad = computed(() => bad.value || initialBad.value);
defineExpose({ anyBad });

const sinks = computed<Sink[]>({
  get: () => props.modelValue.to ?? [],
  set: (to) => update({ to: to.length === 0 ? undefined : to }),
});
</script>

<template>
  <fieldset class="kind">
    <legend>Its value</legend>
    <label
      v-for="k in kinds"
      :key="k"
    >
      <input
        v-model="kind"
        type="radio"
        :name="`${idPrefix}-kind`"
        :value="k"
      >
      {{ kindNames[k] }}
    </label>
  </fieldset>

  <div
    v-if="writable"
    class="row"
  >
    <div class="field">
      <label :for="`${idPrefix}-type`">Type</label>
      <select
        :id="`${idPrefix}-type`"
        v-model="type"
      >
        <option
          v-for="t in schemaTypes"
          :key="t"
          :value="t"
        >
          {{ t }}
        </option>
      </select>
    </div>
    <div
      v-if="kind === 'writable'"
      class="field grow"
    >
      <label :for="`${idPrefix}-initial`">Initial value (JSON)</label>
      <input
        :id="`${idPrefix}-initial`"
        :value="initialText"
        autocomplete="off"
        placeholder="none"
        :aria-invalid="initialBad"
        @input="editInitial(($event.target as HTMLInputElement).value)"
      >
      <small
        v-if="initialBad"
        class="error"
      >Not JSON: <code>false</code>, <code>0</code>, <code>"text"</code>…</small>
      <small
        v-else
        class="hint"
      >Its value when the show loads, until a flow sets it.</small>
    </div>
  </div>
  <SourceInput
    v-if="kind === 'computed'"
    v-model="computedValue"
    label="Computed from"
    :problems="problems"
    top
  />
  <div
    v-else-if="kind === 'accumulated'"
    class="row"
  >
    <div class="field">
      <label :for="`${idPrefix}-reducer`">Reducer</label>
      <select
        :id="`${idPrefix}-reducer`"
        :value="uses.includes(use) ? use : use.split('@')[0]"
        @change="setUse(($event.target as HTMLSelectElement).value)"
      >
        <option
          v-for="r in uses"
          :key="r"
          :value="r"
        >
          {{ r }}
        </option>
      </select>
    </div>
    <div class="field grow">
      <label :for="`${idPrefix}-options`">Options (JSON): <code>{{ optionsHint }}</code></label>
      <textarea
        :id="`${idPrefix}-options`"
        rows="4"
        :value="optionsText"
        :aria-invalid="bad"
        @input="editOptions(($event.target as HTMLTextAreaElement).value)"
      />
      <small
        v-if="bad"
        class="error"
      >Not a JSON object.</small>
      <small
        v-for="(p, i) in problems"
        :key="i"
        :class="p.warning ? 'hint' : 'error'"
      >{{ p.message }}</small>
    </div>
  </div>

  <section
    v-if="kind !== 'writable'"
    class="sinks"
  >
    <h4>Sends its value to</h4>
    <SinksEditor
      v-model="sinks"
      :id-prefix="`${idPrefix}-sink`"
    />
  </section>
</template>

<style scoped>
.kind {
  display: flex;
  flex-wrap: wrap;
  gap: 1rem;
  border: none;
  padding: 0;
  margin: 0.75rem 0;
}

.grow {
  flex: 1;
}

.grow textarea {
  width: 100%;
  font-family: var(--mono, monospace);
}

.sinks {
  margin: 0.75rem 0;
}

h4 {
  margin: 0.5rem 0 0.25rem;
}
</style>
