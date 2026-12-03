<script setup lang="ts">
import { computed } from "vue";
import { choicesPathOf, likeOf, type ParamDef } from "../compose/model";
import { collectionChoices } from "../forms/schema";
import { useLiveState } from "../live/useLiveState";
import type { Json } from "../sources/model";
import { useCatalogStore } from "../stores/catalog";

/**
 * A value for a param that's like an action's param (composition spec §1),
 * picked the way the action's own form offers it: from the connection's live
 * collection (`x-choices`) or the schema's `enum`. Empty is no value. Only
 * for a def that `offersChoices`.
 */
const props = defineProps<{ def: ParamDef; label: string; empty: string }>();
const model = defineModel<Json | undefined>({ required: true });

const catalog = useCatalogStore();

const path = computed(() => choicesPathOf(props.def, catalog.alias));
const labelField = computed(() => {
  const like = likeOf(props.def);
  const from = props.def["x-choices"]?.from;
  const conn = catalog.connections.find((c) => c.id === like?.conn);
  const entry = conn === undefined || from === undefined ? undefined : catalog.manifest(conn.plugin)?.state[from];
  return entry !== undefined && "collection" in entry ? entry.collection.label : undefined;
});
const { leaves } = useLiveState(() => path.value ?? "");

const numeric = computed(() => props.def.type === "integer" || props.def.type === "number");
const choices = computed<{ value: string; label: string }[]>(() => {
  if (path.value !== null) {
    return collectionChoices(path.value, leaves.value, labelField.value).map((c) => ({ value: String(c.key), label: c.label }));
  }
  return (props.def.enum ?? []).map((v) => ({ value: String(v), label: String(v) }));
});

const selected = computed({
  get: () => (model.value === undefined || model.value === null ? "" : String(model.value)),
  set: (text: string) => {
    if (text === "") model.value = undefined;
    else model.value = numeric.value && Number.isFinite(Number(text)) ? Number(text) : text;
  },
});
</script>

<template>
  <select
    v-model="selected"
    :aria-label="label"
  >
    <option value="">
      {{ path !== null && choices.length === 0 ? `Nothing in ${path} yet` : empty }}
    </option>
    <option
      v-if="selected !== '' && !choices.some((c) => c.value === selected)"
      :value="selected"
    >
      {{ selected }}
    </option>
    <option
      v-for="c in choices"
      :key="c.value"
      :value="c.value"
    >
      {{ c.label }}
    </option>
  </select>
</template>
