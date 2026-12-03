<script setup lang="ts">
import { computed } from "vue";
import { connOf, constraintOf, expectOf, literalBinding, offersChoices, paramKindOf, type ParamDef } from "../compose/model";
import type { ShownProblem } from "../flows/model";
import { formOf, literal, literalText, newSource, type Json, type Source } from "../sources/model";
import { useCatalogStore } from "../stores/catalog";
import { useFlowsStore } from "../stores/flows";
import { useSurfacesStore } from "../stores/surfaces";
import ParamChoice from "./ParamChoice.vue";
import SourceInput from "./SourceInput.vue";

/**
 * One param's binding on an instance or a child (composition spec §1): a
 * source in the placer's scope, or nothing for the default. A connection
 * param picks a connection its constraint accepts, or follows state; a
 * component or flow param picks one by ID, which is always a literal
 * (composition spec §1.2). One like an action's param picks from that
 * param's choices, as the action's own form does (§1).
 */
const props = defineProps<{ name: string; def: ParamDef; problems: ShownProblem[]; selfId?: string }>();
const model = defineModel<Source | undefined>({ required: true });

const catalog = useCatalogStore();
const surfaces = useSurfacesStore();
const flows = useFlowsStore();

const kind = computed(() => paramKindOf(props.def));
const constraint = computed(() => constraintOf(props.def));
const connections = computed(() =>
  catalog.connections.filter((c) => {
    if (c.builtIn) return false;
    const k = constraint.value;
    if (k === null) return true;
    return "plugin" in k ? c.plugin === k.plugin : c.template === k.template;
  }),
);
/** A connection param bound to a fixed connection, or not bound at all, shows the picker. */
const picking = computed(() => model.value === undefined || connOf(model.value) !== undefined);
const required = computed(() => props.def.required === true && props.def.default === undefined);
const defaultText = computed(() => {
  const d = props.def.default as Source | undefined;
  if (d === undefined) return null;
  const v = literalBinding(d);
  if (v === undefined) return "follows state";
  if (kind.value === "component" && typeof v === "string") return surfaces.componentName(v);
  if (kind.value === "flow" && typeof v === "string") return flows.name(v);
  return literalText(v);
});

function pickConn(id: string) {
  model.value = id === "" ? undefined : { conn: id };
}
/** A param with choices shows them while it's unbound or a literal; otherwise it follows state. */
const choosing = computed(() => offersChoices(props.def) && (model.value === undefined || formOf(model.value) === "literal"));
function pickChoice(value: Json | undefined) {
  model.value = value === undefined ? undefined : literal(value);
}
function pickId(id: string) {
  model.value = id === "" ? undefined : id;
}
</script>

<template>
  <div
    class="binding"
    :data-param="name"
  >
    <div class="row">
      <strong class="mono">{{ name }}</strong>
      <span
        v-if="required"
        class="required"
        title="Required"
      >*</span>
      <template v-if="kind === 'target'">
        <select
          v-if="picking"
          :value="connOf(model) ?? ''"
          :aria-label="`Param ${name}`"
          @change="pickConn(($event.target as HTMLSelectElement).value)"
        >
          <option value="">
            {{ defaultText === null ? "Not set" : `Default (${defaultText})` }}
          </option>
          <option
            v-for="c in connections"
            :key="c.id"
            :value="c.id"
          >
            {{ c.alias }}
          </option>
        </select>
        <button
          type="button"
          class="secondary"
          @click="model = picking ? newSource('ref') : undefined"
        >
          {{ picking ? "Follow state" : "Pick a connection" }}
        </button>
      </template>
      <select
        v-else-if="kind === 'component'"
        :value="literalBinding(model) ?? ''"
        :aria-label="`Param ${name}`"
        @change="pickId(($event.target as HTMLSelectElement).value)"
      >
        <option value="">
          {{ defaultText === null ? "Not set" : `Default (${defaultText})` }}
        </option>
        <option
          v-for="c in surfaces.components.filter((c) => c.id !== selfId)"
          :key="c.id"
          :value="c.id"
        >
          {{ c.name }}
        </option>
      </select>
      <select
        v-else-if="kind === 'flow'"
        :value="literalBinding(model) ?? ''"
        :aria-label="`Param ${name}`"
        @change="pickId(($event.target as HTMLSelectElement).value)"
      >
        <option value="">
          {{ defaultText === null ? "Not set" : `Default (${defaultText})` }}
        </option>
        <option
          v-for="f in flows.flows.filter((f) => f.id !== selfId && f.triggers.some((t) => t.kind === 'call'))"
          :key="f.id"
          :value="f.id"
        >
          {{ f.name }}
        </option>
      </select>
      <template v-else-if="offersChoices(def)">
        <ParamChoice
          v-if="choosing"
          :model-value="literalBinding(model)"
          :def="def"
          :label="`Param ${name}`"
          :empty="defaultText === null ? 'Not set' : `Default (${defaultText})`"
          @update:model-value="pickChoice"
        />
        <button
          type="button"
          class="secondary"
          @click="model = choosing ? newSource('expr') : undefined"
        >
          {{ choosing ? "Follow state" : "Pick one" }}
        </button>
      </template>
      <template v-else-if="model === undefined">
        <span class="muted">{{ defaultText === null ? "Not set" : `Default: ${defaultText}` }}</span>
        <button
          type="button"
          class="secondary"
          :aria-label="`Bind ${name}`"
          @click="model = newSource('literal', expectOf(def))"
        >
          Set
        </button>
      </template>
      <button
        v-else
        type="button"
        class="secondary icon"
        :aria-label="`Clear ${name}`"
        :title="defaultText === null ? 'Clear' : 'Use the default'"
        @click="model = undefined"
      >
        ×
      </button>
    </div>
    <SourceInput
      v-if="model !== undefined && ((kind === 'target' && !picking) || (offersChoices(def) && !choosing) || (kind !== 'target' && kind !== 'component' && kind !== 'flow' && !offersChoices(def)))"
      v-model="model"
      :label="`Param ${name}`"
      :expect="expectOf(def)"
      top
    />
    <small
      v-if="model !== undefined && kind !== 'target' && formOf(model) !== 'literal' && (kind === 'component' || kind === 'flow')"
      class="error"
    >A {{ kind }} is chosen by name, not from state.</small>
    <ul
      v-if="problems.length > 0"
      class="problems"
    >
      <li
        v-for="(p, j) in problems"
        :key="j"
        :class="p.warning ? 'warn' : 'error'"
      >
        {{ p.message }}
      </li>
    </ul>
  </div>
</template>

<style scoped>
.binding {
  display: grid;
  gap: 4px;
}
.row {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
}
</style>
