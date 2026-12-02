<script setup lang="ts">
import { computed, ref, watch, type Ref } from "vue";
import { api, ApiError } from "../api";
import { homeOf } from "../compose/model";
import type { FlowInstance, ShownProblem } from "../flows/model";
import { hrefOf, navigate } from "../nav";
import { useFlowsStore } from "../stores/flows";
import InstancePanel from "./InstancePanel.vue";

/**
 * An instance of a flow template (composition spec §9): its own name,
 * slug and `enabled`, its template's params bound, and optionally one flow
 * per item. Its triggers and steps are the template's.
 */
const props = defineProps<{ id: string }>();

const flows = useFlowsStore();
const isNew = computed(() => props.id === "new-instance");
const stored = computed(() => flows.instances.find((i) => i.id === props.id));
const draft = ref(null) as Ref<FlowInstance | null>;
const problems = ref<ShownProblem[]>([]);
const saveError = ref<string | null>(null);
const savedNote = ref<string | null>(null);

watch(
  () => [props.id, flows.loaded, stored.value !== undefined] as const,
  ([id], previous) => {
    if (previous !== undefined && previous[0] === id && draft.value !== null) return;
    if (previous?.[0] !== "new-instance") {
      problems.value = [];
      savedNote.value = null;
    }
    saveError.value = null;
    if (isNew.value) {
      draft.value = { id: "", name: "", slug: "", enabled: true, template: flows.instanceOf ?? "", params: {} };
      flows.instanceOf = null;
    } else draft.value = stored.value === undefined ? null : JSON.parse(JSON.stringify(stored.value));
  },
  { immediate: true },
);

const templates = computed(() => flows.templates.map((f) => ({ id: f.id, name: f.name, params: f.params })));
const params = computed({
  get: () => draft.value?.params ?? {},
  set: (p) => {
    if (draft.value !== null) draft.value.params = p;
  },
});
const at = (field: string) => problems.value.filter((p) => p.path[0] === field);

async function save() {
  const d = draft.value;
  if (d === null) return;
  saveError.value = null;
  savedNote.value = null;
  const out: FlowInstance = { ...d, name: d.name.trim(), slug: d.slug.trim() };
  if (out.forEach === undefined) delete out.forEach;
  try {
    const saved = await flows.saveInstance(out);
    problems.value = saved.warnings.map((p) => ({ ...p, warning: true }));
    savedNote.value = saved.warnings.length > 0 ? "Saved, with warnings." : "Saved.";
    draft.value = JSON.parse(JSON.stringify(saved.flow)) as FlowInstance;
    if (isNew.value) navigate({ tab: "flows", flow: saved.flow.id });
  } catch (e) {
    const found = e instanceof ApiError ? e.problems : null;
    if (found !== null) {
      problems.value = [
        ...found.errors.map((p) => ({ ...p, warning: false })),
        ...found.warnings.map((p) => ({ ...p, warning: true })),
      ];
      saveError.value = `Not saved: ${found.errors.map((p) => p.message).join(" ")}`;
    } else saveError.value = e instanceof Error ? e.message : String(e);
  }
}

async function remove() {
  const d = draft.value;
  if (d === null || d.id === "" || !confirm(`Delete "${d.name}"? Its active runs are cancelled.`)) return;
  try {
    await flows.remove(d.id);
    navigate({ tab: "flows" });
  } catch (e) {
    saveError.value = e instanceof Error ? e.message : String(e);
  }
}

async function detach() {
  const d = draft.value;
  if (d === null) return;
  const each = d.forEach !== undefined ? " Each item becomes a flow of its own, and they won't follow the list any more." : "";
  if (!confirm(`Detach "${d.name}"? It gets a copy of its template's steps and won't follow the template.${each}`)) return;
  try {
    const out = await api.detachFlow(d.id);
    await flows.refresh();
    navigate({ tab: "flows", flow: out.flows[0]?.id ?? "" });
  } catch (e) {
    saveError.value = e instanceof Error ? e.message : String(e);
  }
}
</script>

<template>
  <p>
    <a :href="hrefOf({ tab: 'flows' })">← All flows</a>
  </p>
  <p
    v-if="draft === null"
    class="muted panel"
  >
    {{ flows.loaded ? "No such flow." : "Loading…" }}
  </p>
  <form
    v-else
    novalidate
    class="instance-editor"
    @submit.prevent="save"
  >
    <section class="panel">
      <h2>{{ isNew ? "New flow instance" : draft.name || "Flow instance" }}</h2>
      <div class="row">
        <div class="field">
          <label for="instance-name">Name<span class="required">*</span></label>
          <input
            id="instance-name"
            v-model="draft.name"
            autocomplete="off"
          >
          <small
            v-for="(p, i) in at('name')"
            :key="i"
            class="error"
          >{{ p.message }}</small>
        </div>
        <div class="field">
          <label for="instance-slug">Slug</label>
          <input
            id="instance-slug"
            v-model="draft.slug"
            class="mono"
            placeholder="From the name"
            spellcheck="false"
          >
          <small class="hint">Its params and status are at <code>flow.{{ draft.slug || "…" }}</code>.</small>
        </div>
        <label class="field enabled"><span><input
          v-model="draft.enabled"
          type="checkbox"
        > Enabled</span></label>
      </div>
    </section>
    <section class="panel">
      <h3>Instance</h3>
      <InstancePanel
        v-model:template="draft.template"
        v-model:params="params"
        v-model:each="draft.forEach"
        kind="flow"
        :templates="templates"
        :home="isNew ? '' : homeOf('flow', stored ?? {})"
        :problems="problems"
        :saved="!isNew"
        :self-id="draft.id"
        @detach="detach"
      />
    </section>
    <div class="row panel">
      <button type="submit">
        {{ isNew ? "Create" : "Save" }}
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
</template>

<style scoped>
.instance-editor {
  display: grid;
  gap: 1rem;
}
.row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}
button.danger {
  border-color: var(--bad);
  color: var(--bad);
}
</style>
