<script setup lang="ts">
import { computed, ref, shallowRef, watch } from "vue";
import { api, ApiError } from "../api";
import type { ShownProblem } from "../flows/model";
import { useLiveState } from "../live/useLiveState";
import { hrefOf, navigate } from "../nav";
import { blankVariable, type CellFields, type CellProblem, type Variable } from "../variables/model";
import CellPanel from "./CellPanel.vue";

/**
 * One variable (dataflow spec §6): writable, or a cell (§5) computed from a
 * source or accumulated by a reducer, with sinks that keep other things in
 * step with it (§7). Its cell is edited in the panel a helper's is.
 */
const props = defineProps<{ id: string; variables: readonly Variable[]; problem?: CellProblem }>();
const emit = defineEmits<{ saved: [] }>();

const stored = computed(() => props.variables.find((v) => v.id === props.id));
const isNew = computed(() => props.id === "new");

// Shallow, as its sources nest deeply: changed by replacing it (`patch`).
const draft = shallowRef<Variable | null>(null);
const problems = shallowRef<ShownProblem[]>([]);
const note = shallowRef<{ tone: "bad" | "muted"; text: string } | null>(null);

watch(
  [() => props.id, () => stored.value !== undefined],
  () => {
    draft.value = isNew.value ? blankVariable() : stored.value === undefined ? null : { ...stored.value };
    problems.value = [];
    note.value = null;
  },
  { immediate: true },
);

function patch(fields: Partial<Variable>) {
  if (draft.value !== null) draft.value = { ...draft.value, ...fields };
}

/** What its panel edits: its cell, or its type and initial value. */
const cell = computed({
  get: (): CellFields => ({ value: draft.value?.value, to: draft.value?.to, schema: draft.value?.schema, initial: draft.value?.initial }),
  set: (c: CellFields) => patch({ value: c.value, to: c.to, schema: c.schema, initial: c.initial }),
});
const panel = ref<InstanceType<typeof CellPanel> | null>(null);

// ---- Live value, saving ----

const live = useLiveState(() => (draft.value?.slug ? `vars.${draft.value.slug}` : ""));
const liveValue = computed(() => (live.leaf.value === undefined ? "—" : JSON.stringify(live.leaf.value.value)));

const canSave = computed(() => !(panel.value?.anyBad ?? false));

async function save() {
  const d = draft.value;
  if (d === null) return;
  note.value = null;
  problems.value = [];
  try {
    const body = { ...d, name: d.name.trim() };
    const saved = isNew.value ? await api.createVariable(body) : await api.updateVariable(body);
    problems.value = saved.warnings.map((w) => ({ ...w, warning: true }));
    note.value = { tone: "muted", text: "Saved." };
    emit("saved");
    if (isNew.value) navigate({ tab: "variables", variable: saved.variable.id });
    else draft.value = { ...saved.variable };
  } catch (e) {
    const found = e instanceof ApiError ? e.problems : null;
    if (found !== null) {
      problems.value = [
        ...found.errors.map((p) => ({ ...p, warning: false })),
        ...found.warnings.map((p) => ({ ...p, warning: true })),
      ];
      note.value = { tone: "bad", text: "Not saved: see the problems below." };
    } else {
      note.value = { tone: "bad", text: e instanceof Error ? e.message : String(e) };
    }
  }
}

async function remove() {
  const d = draft.value;
  if (d === null || isNew.value) return;
  if (!confirm(`Delete the variable "${d.name}"? Its value at vars.${d.slug} goes too.`)) return;
  try {
    await api.deleteVariable(d.id);
    emit("saved");
    navigate({ tab: "variables" });
  } catch (e) {
    note.value = { tone: "bad", text: e instanceof Error ? e.message : String(e) };
  }
}

const valueProblems = computed(() => problems.value.filter((p) => p.path[0] === "value"));
const otherProblems = computed(() => problems.value.filter((p) => p.path[0] !== "value"));
</script>

<template>
  <p>
    <a :href="hrefOf({ tab: 'variables' })">← Variables</a>
  </p>
  <p
    v-if="draft === null"
    class="muted panel"
  >
    No such variable.
  </p>
  <form
    v-else
    class="panel"
    novalidate
    @submit.prevent="save"
  >
    <div class="row title">
      <h2>{{ isNew ? "New variable" : draft.name }}</h2>
      <span
        v-if="!isNew"
        class="muted"
      >
        <code>vars.{{ draft.slug }}</code> = <code data-testid="live-value">{{ liveValue }}</code>
        <span
          v-if="problem"
          class="error"
        > {{ problem.code }}: {{ problem.message }}</span>
      </span>
    </div>
    <div class="row">
      <div class="field">
        <label for="var-name">Name</label>
        <input
          id="var-name"
          :value="draft.name"
          autocomplete="off"
          @input="patch({ name: ($event.target as HTMLInputElement).value })"
        >
      </div>
      <div class="field">
        <label for="var-slug">Path name</label>
        <input
          id="var-slug"
          :value="draft.slug"
          autocomplete="off"
          placeholder="from the name"
          @input="patch({ slug: ($event.target as HTMLInputElement).value })"
        >
        <small class="hint">Read as <code>vars.{{ draft.slug || "…" }}</code>. Renaming keeps its value.</small>
      </div>
      <div class="field">
        <label>
          <input
            type="checkbox"
            :checked="draft.persist ?? false"
            @change="patch({ persist: ($event.target as HTMLInputElement).checked || undefined })"
          >
          Keep across a restart
        </label>
      </div>
    </div>

    <CellPanel
      ref="panel"
      v-model="cell"
      id-prefix="var"
      writable
      :blank-reducer="{ use: 'toggle', on: { from: '' } }"
      :problems="valueProblems"
    />

    <ul
      v-if="otherProblems.length > 0"
      class="problems"
    >
      <li
        v-for="(p, i) in otherProblems"
        :key="i"
        :class="p.warning ? 'muted' : 'error'"
      >
        <code>{{ p.path.join(".") }}</code>: {{ p.message }}
      </li>
    </ul>
    <div class="row">
      <button
        type="submit"
        :disabled="!canSave"
      >
        Save
      </button>
      <button
        v-if="!isNew"
        type="button"
        class="secondary danger"
        @click="remove"
      >
        Delete
      </button>
      <span
        v-if="note"
        :class="note.tone === 'bad' ? 'error' : 'muted'"
        role="status"
      >{{ note.text }}</span>
    </div>
  </form>
</template>

<style scoped>
.title {
  justify-content: space-between;
  margin-bottom: 0.75rem;
}

.title h2 {
  margin: 0;
}

button.danger {
  border-color: var(--bad);
  color: var(--bad);
}
</style>
