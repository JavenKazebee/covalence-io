<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from "vue";
import { api } from "../../api";
import { helperPath, type Helper } from "../../bindings/model";
import { useLiveState } from "../../live/useLiveState";
import type { Source } from "../../sources/model";
import type { Component } from "../../surfaces/model";
import { omit, type CellProblem, type Sink } from "../../variables/model";
import CellPanel from "../CellPanel.vue";

/**
 * A control's helpers (bindings spec §5): cells on the control, each with a
 * live readout. Each cell is edited in the panel a variable's is.
 */
const props = defineProps<{ component: Component; control: string; binding: string }>();
const helpers = defineModel<Record<string, Helper> | undefined>({ required: true });

const entries = computed(() => Object.entries(helpers.value ?? {}));
function set(next: Record<string, Helper>) {
  helpers.value = Object.keys(next).length === 0 ? undefined : next;
}
function replace(key: string, helper: Helper, newKey = key) {
  const next: Record<string, Helper> = {};
  for (const [k, h] of entries.value) {
    if (k === key) next[newKey] = helper;
    else next[k] = h;
  }
  set(next);
}
function add() {
  const taken = new Set(Object.keys(helpers.value ?? {}));
  let key = "toggle";
  for (let n = 2; taken.has(key); n++) key = `toggle${n}`;
  set({ ...(helpers.value ?? {}), [key]: { value: { use: "toggle" } } });
}
function remove(key: string) {
  set(Object.fromEntries(entries.value.filter(([k]) => k !== key)));
}
function rename(key: string, helper: Helper, next: string) {
  const name = next.trim();
  if (name === "" || name === key || (helpers.value ?? {})[name] !== undefined) return;
  replace(key, helper, name);
}

/** A helper's cell changed in its panel: its scope stays. */
function setCell(key: string, h: Helper, cell: { value?: Source; to?: Sink[] }) {
  if (cell.value === undefined) return;
  replace(key, { ...omit(h, ["value", "to"]), value: cell.value, ...(cell.to ? { to: cell.to } : {}) });
}
const panels = ref<InstanceType<typeof CellPanel>[]>([]);
/** Whether a helper's options don't parse, so the binding shouldn't be saved. */
const anyBad = computed(() => panels.value.some((p) => p.anyBad));
defineExpose({ anyBad });

// ---- Live values ----

const componentLive = useLiveState(() => `component.${props.component.slug}.controls.${props.control}`);
const surfaceLive = useLiveState("surface");
function valuesOf(key: string, h: Helper): { where: string; value: string }[] {
  if (h.scope !== "surface") {
    const path = helperPath(props.component.slug, props.control, key, h);
    const leaf = componentLive.leaves.value.find((l) => l.path === path);
    return [{ where: path, value: leaf === undefined ? "no value yet" : JSON.stringify(leaf.value) }];
  }
  const suffix = `.controls.${props.control}.helpers.${key}`;
  return surfaceLive.leaves.value
    .filter((l) => l.path.endsWith(suffix))
    .map((l) => ({ where: l.path, value: JSON.stringify(l.value) }));
}

const problems = ref<CellProblem[]>([]);
async function loadProblems() {
  try {
    problems.value = await api.cellProblems();
  } catch {
    // Kept as they were; the next try may work.
  }
}
void loadProblems();
const timer = setInterval(loadProblems, 5000);
onBeforeUnmount(() => clearInterval(timer));
/** A helper's cell is `helper:<component>/<binding>/<key>`, `@<surface>` for one per surface. */
const problemOf = (key: string) => {
  const cell = `helper:${props.component.id}/${props.binding}/${key}`;
  return problems.value.find((p) => p.cell === cell || p.cell.startsWith(`${cell}@`));
};

</script>

<template>
  <fieldset class="helpers">
    <legend>Helpers</legend>
    <p
      v-if="entries.length === 0"
      class="muted"
    >
      None. A helper is a value on this control: a latch, a position or a selection made from its input, or one
      computed from other state. Its value is state bindings and flows can read, and it can send it on.
    </p>
    <div
      v-for="[key, h] in entries"
      :key="key"
      class="helper"
      :data-helper="key"
    >
      <div class="row">
        <div class="field">
          <label :for="`helper-${key}-name`">Name</label>
          <input
            :id="`helper-${key}-name`"
            :value="key"
            autocomplete="off"
            @change="rename(key, h, ($event.target as HTMLInputElement).value)"
          >
        </div>
        <div class="field">
          <label :for="`helper-${key}-scope`">One value</label>
          <select
            :id="`helper-${key}-scope`"
            :value="h.scope ?? 'component'"
            @change="
              replace(
                key,
                ($event.target as HTMLSelectElement).value === 'surface'
                  ? { ...h, scope: 'surface' }
                  : (omit(h, ['scope']) as Helper),
              )
            "
          >
            <option value="component">
              for the page
            </option>
            <option value="surface">
              per surface
            </option>
          </select>
        </div>
        <button
          type="button"
          class="secondary"
          @click="remove(key)"
        >
          Remove
        </button>
      </div>
      <p
        class="readout"
        data-testid="helper-value"
      >
        <template
          v-for="v in valuesOf(key, h)"
          :key="v.where"
        >
          <code>{{ v.where }}</code> = <code>{{ v.value }}</code><br>
        </template>
        <span
          v-if="valuesOf(key, h).length === 0"
          class="muted"
        >No surface has shown this yet.</span>
        <span
          v-if="problemOf(key)"
          class="error"
        >{{ problemOf(key)!.code }}: {{ problemOf(key)!.message }}</span>
      </p>
      <CellPanel
        ref="panels"
        :model-value="h"
        :id-prefix="`helper-${key}`"
        :blank-reducer="{ use: 'toggle' }"
        options-hint="max, items, follow… (on and input default to this control)"
        @update:model-value="setCell(key, h, $event)"
      />
    </div>
    <button
      type="button"
      class="secondary"
      @click="add"
    >
      Add a helper
    </button>
  </fieldset>
</template>

<style scoped>
.helpers {
  border: 1px solid var(--border, #d8d9de);
  border-radius: 8px;
  padding: 0.75rem;
  margin: 0.75rem 0;
}

.helper {
  border-bottom: 1px solid var(--border, #d8d9de);
  padding-bottom: 0.75rem;
  margin-bottom: 0.75rem;
}

.readout {
  font-size: 0.9em;
}
</style>
