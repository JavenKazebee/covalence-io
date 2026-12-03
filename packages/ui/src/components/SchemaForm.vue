<script setup lang="ts">
import type { Manifest } from "../api";
import type { Field } from "../forms/schema";
import type { Source } from "../sources/model";
import ChoiceSelect from "./ChoiceSelect.vue";
import DeviceSelect from "./DeviceSelect.vue";
import SourceInput from "./SourceInput.vue";

/**
 * Inputs for a flat JSON Schema object (`forms/schema.ts`). Values stay as
 * input text until `parseValues` turns them into JSON. With `sources`, each
 * field can follow state instead (dataflow §1): an expression to start
 * with, or a path or a transform.
 */
const props = defineProps<{
  fields: Field[];
  errors?: Record<string, string>;
  /** Fills `x-choices` fields from this connection's live state. */
  alias?: string;
  manifest?: Manifest | null;
  /** The plugin whose devices `format: "device"` fields offer. */
  plugin?: string;
  /** Keeps input IDs unique when there are several forms. */
  idPrefix: string;
  /** For expression fields: the steps finished before this one, and all of them. */
  known?: ReadonlySet<string> | null;
  all?: ReadonlySet<string>;
  /** Params a field can follow, as `params.<name>`; with it, a field can also make a new param like itself. */
  paramNames?: string[];
}>();
const emit = defineEmits<{ newParam: [key: string] }>();
const values = defineModel<Record<string, string | boolean>>({ required: true });
/** Fields that follow state, by key; absent when the form doesn't offer them. */
const sources = defineModel<Record<string, Source> | undefined>("sources", { default: undefined });

function labelField(from: string): string | undefined {
  const entry = props.manifest?.state[from];
  return entry !== undefined && "collection" in entry ? entry.collection.label : undefined;
}

const inputId = (field: Field) => `${props.idPrefix}-${field.key}`;
const isExpr = (field: Field) => sources.value !== undefined && field.key in sources.value;

/** The forms a field that follows state is offered: anything but a plain value, which the input is. */
const stateForms = ["expr", "ref", "format", "template", "rules", "map", "compare", "all", "any", "not"] as const;

// ---- From a param (composition spec §1) ----

const NEW = "\u0000new";
/** The param a field follows, when its source is exactly `params.<name>`. */
function paramOf(field: Field): string {
  const source = sources.value?.[field.key];
  const expr = typeof source === "object" && source !== null && "expr" in source ? source.expr : undefined;
  const m = typeof expr === "string" ? /^params\.([A-Za-z_][A-Za-z0-9_]*)$/.exec(expr) : null;
  return m !== null && props.paramNames?.includes(m[1]!) ? m[1]! : "";
}
function pickParam(field: Field, choice: string) {
  const map = sources.value;
  if (map === undefined) return;
  if (choice === NEW) emit("newParam", field.key);
  else if (choice === "") delete map[field.key];
  else map[field.key] = { expr: `params.${choice}` };
}

/** Switches a field between its input and an expression, carrying the value across. */
function toggle(field: Field) {
  const map = sources.value;
  if (map === undefined) return;
  if (field.key in map) {
    delete map[field.key];
    return;
  }
  const v = values.value[field.key];
  map[field.key] = {
    expr: v === undefined || v === "" ? "" : field.kind === "text" || field.kind === "enum" ? JSON.stringify(v) : String(v),
  };
}
</script>

<template>
  <div
    v-for="field in fields"
    :key="field.key"
    class="field"
  >
    <div class="label-row">
      <label :for="inputId(field)">
        {{ field.label }}<span
          v-if="field.required"
          class="required"
          title="Required"
        >*</span>
      </label>
      <select
        v-if="sources !== undefined && paramNames !== undefined"
        class="from-param"
        :value="paramOf(field)"
        :aria-label="`${field.label} from a param`"
        @change="pickParam(field, ($event.target as HTMLSelectElement).value); ($event.target as HTMLSelectElement).value = paramOf(field)"
      >
        <option value="">
          {{ isExpr(field) && paramOf(field) === "" ? "From state" : "Fixed" }}
        </option>
        <option
          v-for="p in paramNames"
          :key="p"
          :value="p"
        >
          From param {{ p }}
        </option>
        <option :value="NEW">
          New param like this…
        </option>
      </select>
      <button
        v-if="sources !== undefined"
        type="button"
        class="secondary mode"
        :class="{ on: isExpr(field) }"
        :aria-pressed="isExpr(field)"
        :aria-label="`${field.label} as an expression`"
        :title="isExpr(field) ? 'Use a value' : 'Use an expression'"
        @click="toggle(field)"
      >
        ƒx
      </button>
    </div>
    <small
      v-if="paramOf(field) !== ''"
      class="hint"
    >Each copy's own <code>params.{{ paramOf(field) }}</code>.</small>
    <SourceInput
      v-else-if="isExpr(field)"
      v-model="sources![field.key]!"
      :label="field.label"
      :forms="stateForms"
      :known="known ?? null"
      :all="all"
      fallback
    />
    <input
      v-else-if="field.kind === 'boolean'"
      :id="inputId(field)"
      v-model="values[field.key]"
      type="checkbox"
    >
    <select
      v-else-if="field.kind === 'enum'"
      :id="inputId(field)"
      v-model="values[field.key]"
    >
      <option
        v-if="!field.required"
        value=""
      />
      <option
        v-for="option in field.schema.enum"
        :key="String(option)"
        :value="String(option)"
      >
        {{ option }}
      </option>
    </select>
    <ChoiceSelect
      v-else-if="field.kind === 'choices' && alias !== undefined && field.from !== undefined"
      :id="inputId(field)"
      v-model="values[field.key]!"
      :path="`${alias}.${field.from}`"
      :label-field="labelField(field.from)"
    />
    <DeviceSelect
      v-else-if="field.kind === 'device' && plugin !== undefined"
      :id="inputId(field)"
      v-model="values[field.key]!"
      :plugin="plugin"
    />
    <input
      v-else
      :id="inputId(field)"
      v-model="values[field.key]"
      :inputmode="field.kind === 'text' ? 'text' : 'numeric'"
      :placeholder="field.schema.default === undefined ? '' : String(field.schema.default)"
      spellcheck="false"
      autocomplete="off"
    >
    <small
      v-if="field.schema.description"
      class="hint"
    >{{ field.schema.description }}</small>
    <small
      v-if="errors?.[field.key]"
      class="error"
    >{{ errors[field.key] }}</small>
  </div>
</template>

<style scoped>
.from-param {
  margin-left: auto;
  font-size: 0.85em;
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
</style>
