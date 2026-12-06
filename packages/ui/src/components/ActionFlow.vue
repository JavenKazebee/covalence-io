<script setup lang="ts">
import { computed, ref, watch, type Ref } from "vue";
import { ApiError, type JsonSchema } from "../api";
import { fitPassOn, isPassOn, newPassOnDraft } from "../custom-connections/model";
import { fromDraft, paramsSchemaFrom, toDraft, type FlowDraft, type ShownProblem, type StepContext } from "../flows/model";
import { hrefOf } from "../nav";
import { useCatalogStore } from "../stores/catalog";
import { useFlowsStore } from "../stores/flows";
import StepEditor from "./StepEditor.vue";

/**
 * What one of a custom connection's actions does (composition spec §6.2): it runs a
 * flow the custom connection owns. One that passes the action on is edited here as
 * one action, as a key's press is (§7.2); one that does more is picked here
 * and edited in the flow editor.
 */
const props = defineProps<{
  /** Empty until the custom connection is saved: a flow needs its owner. */
  customConnection: string;
  customConnectionName: string;
  action: string;
  /** The action's params and result schemas, as the custom connection editor has them. */
  params: string;
  result: string;
  /** Its flow's ID; empty for none yet. */
  flow: string;
  /** The custom connection's params, which the step can read as `params.<name>`. */
  paramNames: string[];
}>();
/** A flow was made or picked for it. */
const emit = defineEmits<{ chosen: [flow: string] }>();

const catalog = useCatalogStore();
const flows = useFlowsStore();

const schemaOf = paramsSchemaFrom(
  (connId) => {
    const conn = catalog.connections.find((c) => c.id === connId);
    return conn === undefined ? null : catalog.manifest(conn.plugin);
  },
  (plugin) => catalog.manifest(plugin),
);

const owned = computed(() => flows.flows.filter((f) => f.owner === props.customConnection));
const current = computed(() => owned.value.find((f) => f.id === props.flow));
const inPlace = computed(() => current.value === undefined || isPassOn(current.value, props.customConnection));

// Deeply reactive, but typed without unwrapping: sources nest too deeply for `UnwrapRef`.
const draft = ref(null) as Ref<FlowDraft | null>;
const problems = ref<ShownProblem[]>([]);
const localErrors = ref(new Map<number, Record<string, string>>());
const saving = ref(false);
const note = ref<string | null>(null);
const error = ref<string | null>(null);

function reset() {
  const f = current.value;
  draft.value =
    props.customConnection === "" ? null : f === undefined ? newPassOnDraft(props.customConnection, `${props.customConnectionName} ${props.action}`) : inPlace.value ? toDraft(f, schemaOf) : null;
  problems.value = [];
  localErrors.value = new Map();
}
watch(() => [props.customConnection, props.flow, current.value?.id, flows.loaded, catalog.loaded] as const, reset, { immediate: true });

const step = computed(() => draft.value?.body[0]);
const ctx = computed<StepContext>(() => ({
  body: draft.value?.body ?? [],
  all: new Set((draft.value?.body ?? []).map((s) => s.id)),
  position: [],
  outputs: {},
}));
const ready = computed(() => step.value !== undefined && (step.value.conn !== "" || step.value.targetSource !== null) && step.value.action !== "");

const schema = (text: string): JsonSchema | undefined => {
  if (text.trim() === "") return undefined;
  try {
    return JSON.parse(text) as JsonSchema;
  } catch {
    return undefined;
  }
};

async function save() {
  const d = draft.value;
  if (d === null) return;
  error.value = null;
  note.value = null;
  const fitted = fitPassOn(d, schema(props.params), schema(props.result));
  const result = fromDraft(fitted, schemaOf);
  localErrors.value = result.ok ? new Map() : result.errors;
  if (!result.ok) {
    error.value = "Fix the highlighted params first.";
    return;
  }
  saving.value = true;
  try {
    const saved = await flows.save(result.flow);
    problems.value = saved.warnings.map((p) => ({ ...p, warning: true }));
    note.value = saved.warnings.length > 0 ? "Saved, with warnings." : "Saved.";
    draft.value = toDraft(saved.flow, schemaOf);
    if (saved.flow.id !== props.flow) emit("chosen", saved.flow.id);
  } catch (e) {
    const found = e instanceof ApiError ? e.problems : null;
    if (found !== null) {
      problems.value = [
        ...found.errors.map((p) => ({ ...p, warning: false })),
        ...found.warnings.map((p) => ({ ...p, warning: true })),
      ];
      error.value = `Not saved: ${found.errors.map((p) => p.message).join(" ")}`;
    } else {
      error.value = e instanceof Error ? e.message : String(e);
    }
  } finally {
    saving.value = false;
  }
}

/** Picks another of its flows, or a new one-action flow (""). */
function pick(id: string) {
  if (id === "") {
    draft.value = newPassOnDraft(props.customConnection, `${props.customConnectionName} ${props.action}`);
    return;
  }
  emit("chosen", id);
}
</script>

<template>
  <section
    class="action-flow"
    :data-testid="`action-flow-${action}`"
  >
    <p
      v-if="customConnection === ''"
      class="muted"
    >
      Save the custom connection first, then say what this action does.
    </p>
    <template v-else>
      <div class="row">
        <label :for="`action-flow-${action}`">Does</label>
        <select
          :id="`action-flow-${action}`"
          :value="current !== undefined && !inPlace ? current.id : ''"
          @change="pick(($event.target as HTMLSelectElement).value)"
        >
          <option value="">
            One action{{ current !== undefined && inPlace ? `: ${current.name}` : "" }}
          </option>
          <option
            v-for="f in owned.filter((f) => !isPassOn(f, customConnection))"
            :key="f.id"
            :value="f.id"
          >
            Runs {{ f.name }}
          </option>
        </select>
      </div>
      <p
        v-if="!inPlace && current !== undefined"
        class="muted"
      >
        Runs <a :href="hrefOf({ tab: 'flows', flow: current.id })">{{ current.name }}</a>, which does more than one
        action, so it's edited in the flow editor. Its steps read the action's params as <code>input</code>.
      </p>
      <template v-else-if="draft !== null && step !== undefined">
        <ul class="steps">
          <StepEditor
            v-model="draft.body[0]!"
            :index="0"
            :count="1"
            :path="['body', 0]"
            :problems="problems"
            :local-errors="localErrors"
            :ctx="ctx"
            :param-names="paramNames"
            solo
          />
        </ul>
        <small class="hint">Its params can read the action's as <code>input.&lt;name&gt;</code>.</small>
        <div class="row">
          <button
            type="button"
            :disabled="saving || !ready"
            @click="save"
          >
            {{ saving ? "Saving…" : current === undefined ? "Save this action" : "Save" }}
          </button>
          <button
            v-if="current !== undefined"
            type="button"
            class="secondary"
            @click="reset"
          >
            Revert
          </button>
          <a
            v-if="current !== undefined"
            :href="hrefOf({ tab: 'flows', flow: current.id })"
          >More steps, conditions…</a>
        </div>
        <span
          v-if="error"
          class="error"
          role="alert"
        >{{ error }}</span>
        <span
          v-else-if="note"
          class="muted"
          role="status"
        >{{ note }}</span>
      </template>
    </template>
  </section>
</template>

<style scoped>
.action-flow {
  display: grid;
  gap: 8px;
  margin: 0.5rem 0;
}
.steps {
  list-style: none;
  margin: 0;
  padding: 0;
}
.row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}
</style>
