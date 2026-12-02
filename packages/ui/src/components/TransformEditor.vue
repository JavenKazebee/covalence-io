<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, watch } from "vue";
import { api, ApiError } from "../api";
import type { ShownProblem } from "../flows/model";
import { hrefOf, navigate } from "../nav";
import type { Json } from "../sources/model";
import { useComposeStore } from "../stores/compose";
import {
  benchSteps,
  NEW_TRANSFORM,
  newRow,
  shown,
  type BenchResult,
  type BenchRow,
  type ProjectTransform,
} from "../transforms/model";

/**
 * One of the project's transforms (dataflow spec §4.4): a `defineTransform`
 * module the core runs as `project/<slug>`, and a test bench that feeds it
 * a sequence of steps and shows each state, value and event, without
 * saving it (`POST /transforms/test`).
 */
const props = defineProps<{ id: string }>();

const compose = useComposeStore();
const isNew = computed(() => props.id === "new");
const stored = computed(() => (isNew.value ? undefined : compose.transform(props.id)));
const draft = ref<ProjectTransform | null>(null);
const problems = ref<ShownProblem[]>([]);
const saveError = ref<string | null>(null);
const savedNote = ref<string | null>(null);

watch(
  () => [props.id, compose.loaded, stored.value !== undefined] as const,
  ([id], previous) => {
    if (previous !== undefined && previous[0] === id && draft.value !== null) return;
    saveError.value = null;
    if (previous?.[0] !== "new") {
      savedNote.value = null;
      problems.value = [];
    }
    draft.value = isNew.value
      ? { id: "", name: "", slug: "", source: NEW_TRANSFORM }
      : stored.value === undefined
        ? null
        : { ...stored.value };
  },
  { immediate: true },
);

async function save() {
  const d = draft.value;
  if (d === null) return;
  saveError.value = null;
  savedNote.value = null;
  try {
    const saved = await compose.saveTransform({ ...d, name: d.name.trim(), slug: d.slug.trim() });
    draft.value = { ...saved.transform };
    problems.value = saved.warnings.map((p) => ({ ...p, warning: true }));
    savedNote.value = `Saved. Use it as project/${saved.transform.slug}.`;
    if (isNew.value) navigate({ tab: "transforms", transform: saved.transform.id });
  } catch (e) {
    const found = e instanceof ApiError ? e.problems : null;
    if (found !== null) {
      problems.value = found.errors.map((p) => ({ ...p, warning: false }));
      saveError.value = "Not saved.";
    } else saveError.value = e instanceof Error ? e.message : String(e);
  }
}

async function remove() {
  const d = draft.value;
  if (d === null || d.id === "" || !confirm(`Delete the transform "${d.name}"?`)) return;
  try {
    await compose.removeTransform(d.id);
    navigate({ tab: "transforms" });
  } catch (e) {
    saveError.value = e instanceof Error ? e.message : String(e);
  }
}

const at = (field: string) => problems.value.filter((p) => p.path[0] === field);

// ---- The test bench ----

const options = ref("{}");
const rows = ref<BenchRow[]>([newRow("press"), newRow("press"), newRow("press")]);
const result = shallowRef<BenchResult | null>(null);
const benchError = ref<string | null>(null);
const running = ref(false);

const optionsParsed = computed<{ ok: true; value: Record<string, Json> } | { ok: false; error: string }>(() => {
  const t = options.value.trim();
  if (t === "") return { ok: true, value: {} };
  try {
    const v = JSON.parse(t) as unknown;
    if (typeof v !== "object" || v === null || Array.isArray(v)) return { ok: false, error: "Options are an object." };
    return { ok: true, value: v as Record<string, Json> };
  } catch (e) {
    return { ok: false, error: e instanceof Error ? e.message : String(e) };
  }
});

async function run() {
  const d = draft.value;
  const o = optionsParsed.value;
  if (d === null || !o.ok) return;
  running.value = true;
  try {
    result.value = await api.testTransform(d.source, o.value, benchSteps(rows.value));
    benchError.value = null;
  } catch (e) {
    benchError.value = e instanceof Error ? e.message : String(e);
  } finally {
    running.value = false;
  }
}

// Runs again as the module, options or steps change, after a pause in typing.
let timer: ReturnType<typeof setTimeout> | undefined;
watch(
  [() => draft.value?.source, options, rows],
  () => {
    clearTimeout(timer);
    timer = setTimeout(() => void run(), 500);
  },
  { deep: true, immediate: true },
);
onBeforeUnmount(() => clearTimeout(timer));

const eventNames = computed(() => {
  const d = result.value?.definition;
  return [...new Set([...(d?.steps.on ?? []).filter((n) => n !== "*"), "press", "release"])];
});
/** Each option with its default, to start the options from. */
function fillDefaults() {
  const d = result.value?.definition;
  if (d === null || d === undefined) return;
  const out: Record<string, Json> = {};
  for (const [k, schema] of Object.entries(d.options)) {
    const s = schema as { default?: Json } | null;
    if (s !== null && typeof s === "object" && "default" in s) out[k] = s.default!;
  }
  options.value = JSON.stringify(out, null, 2);
}
const failedAt = computed(() => result.value?.error?.at);
</script>

<template>
  <p>
    <a :href="hrefOf({ tab: 'transforms' })">← All transforms</a>
  </p>
  <p
    v-if="draft === null"
    class="muted panel"
  >
    {{ compose.loaded ? "No such transform." : "Loading…" }}
  </p>
  <form
    v-else
    novalidate
    class="transform-editor"
    @submit.prevent="save"
  >
    <section class="panel">
      <h2>{{ isNew ? "New transform" : draft.name || "Transform" }}</h2>
      <div class="row">
        <div class="field">
          <label for="transform-name">Name<span class="required">*</span></label>
          <input
            id="transform-name"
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
          <label for="transform-slug">Slug</label>
          <input
            id="transform-slug"
            v-model="draft.slug"
            class="mono"
            placeholder="From the name"
            spellcheck="false"
            autocomplete="off"
          >
          <small class="hint">A helper or variable uses it as <code>project/{{ draft.slug || "…" }}</code>.</small>
          <small
            v-for="(p, i) in at('slug')"
            :key="i"
            class="error"
          >{{ p.message }}</small>
        </div>
      </div>
      <label for="transform-source">Module</label>
      <textarea
        id="transform-source"
        v-model="draft.source"
        class="mono source"
        rows="18"
        spellcheck="false"
      />
      <small class="hint">A reducer: <code>init</code> and <code>step</code> are pure functions, given <code>now</code>, never a
        clock.</small>
      <small
        v-for="(p, i) in at('source')"
        :key="i"
        class="error"
      >{{ p.message }}</small>
      <div class="row">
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
    </section>

    <section
      class="panel"
      data-testid="bench"
    >
      <div class="row">
        <h3>Test bench</h3>
        <span class="spacer" />
        <span
          v-if="running"
          class="muted"
        >Running…</span>
        <button
          type="button"
          class="secondary"
          @click="run"
        >
          Run
        </button>
      </div>
      <p class="muted">
        Feed it steps and see what it gives after each, as a cell would. It runs the module as written, saved or not.
      </p>
      <p
        v-if="result?.definition"
        class="muted"
      >
        <code>{{ result.definition.id }}@{{ result.definition.version }}</code> · a {{ result.definition.kind }}
        <template v-if="result.definition.steps.on">
          · stepped by {{ result.definition.steps.on.join(", ") }}
        </template>
        <template v-if="Object.keys(result.definition.events).length > 0">
          · emits {{ Object.keys(result.definition.events).join(", ") }}
        </template>
      </p>
      <p
        v-if="benchError"
        class="error"
      >
        {{ benchError }}
      </p>
      <p
        v-if="failedAt === 'source'"
        class="error"
        role="alert"
      >
        It doesn't load: {{ result?.error?.message }}
      </p>
      <div class="field">
        <div class="row">
          <label for="bench-options">Options</label>
          <button
            type="button"
            class="secondary"
            :disabled="!result?.definition"
            @click="fillDefaults"
          >
            Fill in the defaults
          </button>
        </div>
        <textarea
          id="bench-options"
          v-model="options"
          class="mono"
          rows="3"
          spellcheck="false"
        />
        <small
          v-if="!optionsParsed.ok"
          class="error"
        >{{ optionsParsed.error }}</small>
      </div>
      <datalist id="bench-events">
        <option
          v-for="n in eventNames"
          :key="n"
          :value="n"
        />
      </datalist>
      <table class="bench">
        <thead>
          <tr>
            <th>Step</th>
            <th>Event</th>
            <th>Payload</th>
            <th>Input</th>
            <th>Now (ms)</th>
            <th>State</th>
            <th>Value</th>
            <th>Events</th>
            <th />
          </tr>
        </thead>
        <tbody>
          <tr data-step="init">
            <td>init</td>
            <td
              colspan="4"
              class="muted"
            >
              With the options
            </td>
            <template v-if="result && result.trace[0]">
              <td class="mono">
                {{ shown(result.trace[0].state) }}
              </td>
              <td class="mono">
                {{ shown(result.trace[0].value) }}
              </td>
              <td />
            </template>
            <td
              v-else-if="failedAt === 'init'"
              colspan="3"
              class="error"
            >
              {{ result?.error?.message }}
            </td>
            <td
              v-else
              colspan="3"
            />
            <td />
          </tr>
          <tr
            v-for="(row, i) in rows"
            :key="row.key"
            :data-step="i"
          >
            <td>{{ i + 1 }}</td>
            <td>
              <input
                v-model="row.event"
                list="bench-events"
                class="mono"
                :aria-label="`Step ${i + 1} event`"
                placeholder="None"
                spellcheck="false"
              >
            </td>
            <td>
              <input
                v-model="row.payload"
                class="mono"
                :aria-label="`Step ${i + 1} payload`"
                spellcheck="false"
              >
            </td>
            <td>
              <input
                v-model="row.input"
                class="mono"
                :aria-label="`Step ${i + 1} input`"
                spellcheck="false"
              >
            </td>
            <td>
              <input
                v-model="row.now"
                class="mono now"
                :aria-label="`Step ${i + 1} time`"
                placeholder="+10"
              >
            </td>
            <template v-if="result && result.trace[i + 1]">
              <td class="mono">
                {{ shown(result.trace[i + 1]!.state) }}
              </td>
              <td class="mono">
                {{ shown(result.trace[i + 1]!.value) }}
              </td>
              <td class="mono">
                {{ result.trace[i + 1]!.events.map((e) => e.payload === undefined ? e.name : `${e.name} ${JSON.stringify(e.payload)}`).join(", ") }}
                <span
                  v-if="result.trace[i + 1]!.wakeAt !== undefined"
                  class="muted"
                >wakes at {{ result.trace[i + 1]!.wakeAt }}</span>
              </td>
            </template>
            <td
              v-else-if="failedAt === i"
              colspan="3"
              class="error"
            >
              {{ result?.error?.message }}
            </td>
            <td
              v-else
              colspan="3"
            />
            <td>
              <button
                type="button"
                class="secondary icon"
                :aria-label="`Remove step ${i + 1}`"
                @click="rows.splice(i, 1)"
              >
                ×
              </button>
            </td>
          </tr>
        </tbody>
      </table>
      <button
        type="button"
        class="secondary"
        @click="rows.push(newRow(rows[rows.length - 1]?.event ?? ''))"
      >
        Add step
      </button>
    </section>
  </form>
</template>

<style scoped>
.transform-editor {
  display: grid;
  gap: 1rem;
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
textarea {
  width: 100%;
}
.bench input {
  width: 8em;
}
.bench input.now {
  width: 5em;
}
button.danger {
  border-color: var(--bad);
  color: var(--bad);
}
</style>
