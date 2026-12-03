<script setup lang="ts">
import { computed, ref, watch, type Ref } from "vue";
import { ApiError } from "../../api";
import { likedSchema, withLike, type ParamDef } from "../../compose/model";
import {
  fromDraft,
  isPressAction,
  newPressDraft,
  paramsSchemaFrom,
  pressedBy,
  toDraft,
  type FlowDraft,
  type ShownProblem,
  type StepContext,
} from "../../flows/model";
import { hrefOf } from "../../nav";
import { useCatalogStore } from "../../stores/catalog";
import { useFlowsStore } from "../../stores/flows";
import type { Component } from "../../surfaces/model";
import StepEditor from "../StepEditor.vue";

/**
 * What a key does when it's pressed, edited on the key (composition spec §7.2):
 * one action, saved as a flow the component owns, so each copy of the
 * component runs it with its own params (composition spec §2). A press flow
 * with more than that is edited in the flow editor, and linked from here.
 */
const props = defineProps<{ component: Component; control: string; label?: string }>();
const emit = defineEmits<{ addParam: [name: string, def: ParamDef]; saved: [] }>();

const catalog = useCatalogStore();
const flows = useFlowsStore();

const schemaOf = paramsSchemaFrom(
  (connId) => {
    const conn = catalog.connections.find((c) => c.id === connId);
    return conn === undefined ? null : catalog.manifest(conn.plugin);
  },
  (plugin) => catalog.manifest(plugin),
);

/** The flow a press of this key starts, if there is one. */
const pressFlow = computed(() => flows.flows.find((f) => pressedBy(f, props.component.id, props.control)));
const inPlace = computed(() => pressFlow.value === undefined || isPressAction(pressFlow.value, props.component.id, props.control));

const name = () => {
  const single = props.component.controls.length === 1;
  const label = props.label?.trim();
  return `${props.component.name}${single ? "" : ` ${props.control}`}${label ? ` (${label})` : ""} pressed`;
};

// Deeply reactive, but typed without unwrapping: sources nest too deeply for `UnwrapRef`.
const draft = ref(null) as Ref<FlowDraft | null>;
const problems = ref<ShownProblem[]>([]);
const localErrors = ref(new Map<number, Record<string, string>>());
const saving = ref(false);
const note = ref<string | null>(null);
const error = ref<string | null>(null);

function reset() {
  const f = pressFlow.value;
  draft.value = f === undefined ? newPressDraft(props.component.id, name(), props.control) : inPlace.value ? toDraft(f, schemaOf) : null;
  problems.value = [];
  localErrors.value = new Map();
}
// Once the flows and manifests are in; a save brings back the stored flow.
watch(() => [pressFlow.value?.id, flows.loaded, catalog.loaded] as const, reset, { immediate: true });

const step = computed(() => draft.value?.body[0]);
const ctx = computed<StepContext>(() => ({
  body: draft.value?.body ?? [],
  all: new Set((draft.value?.body ?? []).map((s) => s.id)),
  position: [],
  outputs: {},
}));
const paramNames = computed(() => Object.keys(props.component.params ?? {}));
const ready = computed(() => step.value !== undefined && step.value.conn !== "" && step.value.action !== "");

/**
 * "New param like this": a param of the component like the action's param
 * (composition spec §1), which the field then follows. A param of that name
 * that's already like it is reused.
 */
function newParam(key: string) {
  const s = step.value;
  if (s === undefined) return;
  const like = { conn: s.conn, action: s.action, param: key };
  const conn = catalog.connections.find((c) => c.id === s.conn);
  const def = withLike({}, like, conn === undefined ? undefined : likedSchema(like, catalog.manifest(conn.plugin)));
  const params = (props.component.params ?? {}) as Record<string, ParamDef>;
  const same = (d: ParamDef | undefined) => JSON.stringify(d?.["x-like" as keyof ParamDef]) === JSON.stringify(like);
  let paramName = key;
  for (let n = 2; paramName in params && !same(params[paramName]); n++) paramName = `${key}${n}`;
  if (!(paramName in params)) emit("addParam", paramName, { ...def, required: true });
  s.sources[key] = { expr: `params.${paramName}` };
}

async function save() {
  const d = draft.value;
  if (d === null) return;
  error.value = null;
  note.value = null;
  const result = fromDraft(d, schemaOf);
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
    emit("saved");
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

async function remove() {
  const f = pressFlow.value;
  if (f === undefined || !confirm(`Stop ${props.control} doing anything when pressed? This deletes the flow "${f.name}".`)) return;
  try {
    await flows.remove(f.id);
    note.value = "Removed.";
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  }
}
</script>

<template>
  <section
    class="press"
    data-testid="when-pressed"
  >
    <h4>When pressed</h4>
    <p
      v-if="!inPlace && pressFlow !== undefined"
      class="muted"
    >
      Runs <a :href="hrefOf({ tab: 'flows', flow: pressFlow.id })">{{ pressFlow.name }}</a>, which does more than one
      action, so it's edited in the flow editor.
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
          @new-param="newParam"
        />
      </ul>
      <div class="row">
        <button
          type="button"
          :disabled="saving || !ready"
          @click="save"
        >
          {{ saving ? "Saving…" : "Save" }}
        </button>
        <button
          v-if="pressFlow !== undefined"
          type="button"
          class="secondary"
          @click="reset"
        >
          Revert
        </button>
        <a
          v-if="pressFlow !== undefined"
          :href="hrefOf({ tab: 'flows', flow: pressFlow.id })"
        >More steps, conditions…</a>
        <span class="spacer" />
        <button
          v-if="pressFlow !== undefined"
          type="button"
          class="secondary danger"
          @click="remove"
        >
          Remove
        </button>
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
  </section>
</template>

<style scoped>
.press {
  display: grid;
  gap: 8px;
  margin: 0.75rem 0;
}
h4 {
  margin: 0;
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
.spacer {
  flex: 1;
}
button.danger {
  border-color: var(--bad);
  color: var(--bad);
}
</style>
