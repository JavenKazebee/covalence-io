<script setup lang="ts">
import { computed, ref, watch, type Ref } from "vue";
import { api, ApiError } from "../api";
import { entityHref } from "../compose/links";
import { homeOf, usesOf, type ParamDef } from "../compose/model";
import {
  actionParamNames,
  compositeFromDraft,
  compositeToDraft,
  freshId,
  newActionDraft,
  newCompositeDraft,
  newEventDraft,
  newStateLeaf,
  type ActionDraft,
  type CompositeDraft,
} from "../composites/model";
import { problemsAt, type ShownProblem } from "../flows/model";
import { hrefOf, navigate } from "../nav";
import { newSource } from "../sources/model";
import { useCatalogStore } from "../stores/catalog";
import { useComposeStore } from "../stores/compose";
import { useFlowsStore } from "../stores/flows";
import { useSurfacesStore } from "../stores/surfaces";
import EventSourceInput from "./EventSourceInput.vue";
import ExprInput from "./ExprInput.vue";
import InstancePanel from "./InstancePanel.vue";
import OwnedFlows from "./OwnedFlows.vue";
import ParamDefsEditor from "./ParamDefsEditor.vue";
import SourceInput from "./SourceInput.vue";

/**
 * A composite connection (composition spec §6): an instance of a template,
 * with its params bound, or a template or plain composite with params, a
 * state tree of sources, actions that forward or run an owned flow, events
 * it re-emits, and the flows it owns.
 */
const props = defineProps<{ id: string }>();

const compose = useComposeStore();
const catalog = useCatalogStore();
const flows = useFlowsStore();
const surfaces = useSurfacesStore();

const isNew = computed(() => props.id === "new" || props.id === "new-instance");
const stored = computed(() => (isNew.value ? undefined : compose.composite(props.id)));
const instance = computed(() => (isNew.value ? props.id === "new-instance" : stored.value?.template !== undefined));
// Deeply reactive, so the event-source editor can edit events in place.
const draft = ref(null) as Ref<CompositeDraft | null>;
const problems = ref<ShownProblem[]>([]);
const localErrors = ref<Record<string, string>>({});
const saveError = ref<string | null>(null);
const savedNote = ref<string | null>(null);

watch(
  () => [props.id, compose.loaded, stored.value !== undefined] as const,
  ([id], previous) => {
    if (previous !== undefined && previous[0] === id && draft.value !== null) return;
    if (!previous?.[0]?.startsWith("new")) {
      problems.value = [];
      savedNote.value = null;
    }
    localErrors.value = {};
    saveError.value = null;
    draft.value = isNew.value ? newCompositeDraft() : stored.value === undefined ? null : compositeToDraft(stored.value);
  },
  { immediate: true },
);

const at = (...path: (string | number)[]) => problemsAt(problems.value, path);
const templates = computed(() =>
  compose.templates
    .filter((t) => t.id !== props.id)
    .map((t) => ({ id: t.id, name: t.name, params: t.params as Record<string, ParamDef> | undefined })),
);
const home = computed(() => (draft.value === null || isNew.value ? "" : homeOf("composite", { alias: stored.value?.alias })));
const uses = computed(() =>
  isNew.value || instance.value
    ? []
    : usesOf(props.id, { flows: [...flows.flows, ...flows.instances], components: surfaces.components, composites: compose.composites }),
);
const ownedFlows = computed(() => flows.flows.filter((f) => f.owner === props.id));

// ---- Actions ----

const plugins = computed(() => catalog.plugins.filter((p) => p.manifest !== null && !p.builtIn));
const constraintKey = (a: ActionDraft) => {
  const c = a.forward.constraint;
  return c === undefined ? "" : "plugin" in c ? `plugin:${c.plugin}` : `template:${c.template}`;
};
function setConstraint(a: ActionDraft, key: string) {
  const i = key.indexOf(":");
  if (key === "") delete a.forward.constraint;
  else a.forward.constraint = key.slice(0, i) === "plugin" ? { plugin: key.slice(i + 1) } : { template: key.slice(i + 1) };
}
/** The actions a forward's target can have, by its constraint, with their param names. */
function targetActions(a: ActionDraft): { id: string; params: string[] }[] {
  const c = a.forward.constraint;
  if (c === undefined) return [];
  if ("plugin" in c) {
    return (catalog.manifest(c.plugin)?.actions ?? []).map((m) => ({ id: m.id, params: Object.keys(m.params.properties ?? {}) }));
  }
  const t = compose.composite(c.template);
  return Object.entries(t?.actions ?? {}).map(([id, x]) => ({ id, params: actionParamNames(x) }));
}
function forwardParams(a: ActionDraft): string[] {
  const known = targetActions(a).find((x) => x.id === a.forward.action)?.params ?? [];
  return [...new Set([...known, ...Object.keys(a.forward.params ?? {})])];
}
function setForwardParam(a: ActionDraft, name: string, on: boolean) {
  const params = { ...(a.forward.params ?? {}) };
  if (on) params[name] = { expr: `input.${name}` };
  else delete params[name];
  a.forward.params = params;
}
function addForwardParam(a: ActionDraft) {
  const name = prompt("Param name")?.trim();
  if (name) setForwardParam(a, name, true);
}

function addAction() {
  draft.value?.actions.push(newActionDraft(freshId("action", draft.value.actions.map((a) => a.id))));
}
function addEvent() {
  draft.value?.events.push(newEventDraft(freshId("event", draft.value.events.map((e) => e.id))));
}
function addLeaf() {
  draft.value?.state.push(newStateLeaf(freshId("value", draft.value.state.map((l) => l.path))));
}

// ---- Saving ----

async function save() {
  const d = draft.value;
  if (d === null) return;
  saveError.value = null;
  savedNote.value = null;
  const result = compositeFromDraft(d, instance.value);
  localErrors.value = result.ok ? {} : result.errors;
  if (!result.ok) {
    saveError.value = "Fix the highlighted fields first.";
    return;
  }
  try {
    const saved = await compose.saveComposite(result.composite);
    problems.value = saved.warnings.map((p) => ({ ...p, warning: true }));
    savedNote.value = saved.warnings.length > 0 ? "Saved, with warnings." : "Saved.";
    draft.value = compositeToDraft(saved.composite);
    if (isNew.value) navigate({ tab: "composites", composite: saved.composite.id });
  } catch (e) {
    const found = e instanceof ApiError ? e.problems : null;
    if (found !== null) {
      problems.value = [
        ...found.errors.map((p) => ({ ...p, warning: false })),
        ...found.warnings.map((p) => ({ ...p, warning: true })),
      ];
      saveError.value = `Not saved: ${found.errors.map((p) => p.message).join(" ")}`;
    } else {
      saveError.value = e instanceof Error ? e.message : String(e);
    }
  }
}

async function remove() {
  const d = draft.value;
  if (d === null || d.id === "") return;
  const n = ownedFlows.value.length;
  const also = n === 0 ? "" : ` The ${n} ${n === 1 ? "flow" : "flows"} it owns go too.`;
  if (!confirm(`Delete the composite "${d.name}"?${also}`)) return;
  try {
    await compose.removeComposite(d.id);
    navigate({ tab: "composites" });
  } catch (e) {
    saveError.value = e instanceof Error ? e.message : String(e);
  }
}

async function detach() {
  const d = draft.value;
  if (d === null) return;
  const each = d.forEach !== undefined ? " Each item becomes a composite of its own, and they won't follow the list any more." : "";
  if (!confirm(`Detach "${d.name}" from its template? It gets a copy of the template's body and won't follow it.${each}`)) return;
  try {
    const out = await api.detachComposite(d.id);
    await Promise.all([compose.refresh(), catalog.refresh(), flows.refresh()]);
    const first = out.composites[0];
    if (first !== undefined && first.id !== d.id) navigate({ tab: "composites", composite: first.id });
    else if (first !== undefined) draft.value = compositeToDraft(first);
    savedNote.value = `Detached into ${out.composites.length} ${out.composites.length === 1 ? "composite" : "composites"}.`;
  } catch (e) {
    saveError.value = e instanceof Error ? e.message : String(e);
  }
}
</script>

<template>
  <p>
    <a :href="hrefOf({ tab: 'composites' })">← All composites</a>
  </p>
  <p
    v-if="draft === null"
    class="muted panel"
  >
    {{ compose.loaded ? "No such composite." : "Loading…" }}
  </p>
  <form
    v-else
    novalidate
    class="composite-editor"
    @submit.prevent="save"
  >
    <section class="panel">
      <h2>{{ isNew ? (instance ? "New composite instance" : "New composite") : draft.name || "Composite" }}</h2>
      <p class="muted">
        A connection made of others: its state, actions and events are what you give it, so a page or a flow can treat
        "Camera A" as one thing.
      </p>
      <div class="row">
        <div class="field">
          <label for="composite-name">Name<span class="required">*</span></label>
          <input
            id="composite-name"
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
          <label for="composite-alias">Alias<span class="required">*</span></label>
          <input
            id="composite-alias"
            v-model="draft.alias"
            class="mono"
            spellcheck="false"
            autocomplete="off"
          >
          <small class="hint">Its state is at <code>{{ draft.alias || "…" }}.&lt;path&gt;</code>.</small>
          <small
            v-for="(p, i) in at('alias')"
            :key="i"
            class="error"
          >{{ p.message }}</small>
        </div>
        <label class="field enabled"><span><input
          v-model="draft.enabled"
          type="checkbox"
        > Enabled</span></label>
      </div>
    </section>

    <section
      v-if="instance"
      class="panel"
    >
      <h3>Instance</h3>
      <InstancePanel
        v-model:template="draft.template"
        v-model:params="draft.bindings"
        v-model:each="draft.forEach"
        kind="composite"
        :templates="templates"
        :home="home"
        :problems="problems"
        :saved="!isNew"
        :self-id="draft.id"
        @detach="detach"
      />
    </section>

    <template v-else>
      <section class="panel">
        <h3>Params</h3>
        <ParamDefsEditor
          v-model="draft.params"
          kind="composite"
          :problems="problems"
          :self-id="draft.id"
        />
      </section>

      <section class="panel">
        <h3>State</h3>
        <p class="muted">
          Each value is a source, read with <code>params</code> in scope:
          <code>target(params.switcher).program == params.input</code>.
        </p>
        <ul class="list">
          <li
            v-for="(leaf, i) in draft.state"
            :key="leaf.key"
            class="leaf"
          >
            <div class="row">
              <input
                v-model="leaf.path"
                class="mono"
                :aria-label="`State ${i + 1} path`"
                placeholder="tally.program"
                spellcheck="false"
              >
              <button
                type="button"
                class="secondary icon"
                :aria-label="`Remove state ${leaf.path}`"
                @click="draft.state.splice(i, 1)"
              >
                ×
              </button>
              <small
                v-if="localErrors[`state/${leaf.key}`]"
                class="error"
              >{{ localErrors[`state/${leaf.key}`] }}</small>
            </div>
            <SourceInput
              v-model="leaf.source"
              :label="`State ${leaf.path}`"
              :problems="at('state', ...leaf.path.split('.'))"
              top
            />
          </li>
        </ul>
        <button
          type="button"
          class="secondary"
          @click="addLeaf"
        >
          Add a value
        </button>
        <h4>Connected</h4>
        <p
          v-if="draft.connected === null"
          class="muted"
        >
          When every connection param that's bound is connected.
          <button
            type="button"
            class="secondary"
            @click="draft.connected = newSource('expr')"
          >
            Set a condition
          </button>
        </p>
        <div
          v-else
          class="row"
        >
          <SourceInput
            v-model="draft.connected"
            label="Connected"
            expect="boolean"
            :problems="at('connected')"
            top
          />
          <button
            type="button"
            class="secondary icon"
            aria-label="Use the default"
            @click="draft.connected = null"
          >
            ×
          </button>
        </div>
      </section>

      <section class="panel">
        <h3>Actions</h3>
        <p class="muted">
          Each passes one action on to a connection, or runs a flow it owns. Steps read the action's params as
          <code>input</code>.
        </p>
        <ul class="list">
          <li
            v-for="(a, i) in draft.actions"
            :key="a.key"
            class="action"
            :data-action="a.id"
          >
            <div class="row">
              <input
                v-model="a.id"
                class="mono"
                :aria-label="`Action ${i + 1} ID`"
                spellcheck="false"
              >
              <input
                v-model="a.name"
                :aria-label="`Action ${a.id} name`"
                placeholder="Name"
              >
              <select
                v-model="a.how"
                :aria-label="`Action ${a.id} does`"
              >
                <option value="forward">
                  Forwards to a connection
                </option>
                <option value="flow">
                  Runs an owned flow
                </option>
              </select>
              <button
                type="button"
                class="secondary icon"
                :aria-label="`Remove action ${a.id}`"
                @click="draft.actions.splice(i, 1)"
              >
                ×
              </button>
            </div>
            <template v-if="a.how === 'forward'">
              <SourceInput
                v-model="a.forward.target"
                :label="`Action ${a.id} target`"
                :problems="at('actions', a.id, 'forward', 'target')"
                top
              />
              <div class="row">
                <select
                  :value="constraintKey(a)"
                  :aria-label="`Action ${a.id} target is`"
                  @change="setConstraint(a, ($event.target as HTMLSelectElement).value)"
                >
                  <option value="">
                    Any connection
                  </option>
                  <optgroup label="Of a plugin">
                    <option
                      v-for="p in plugins"
                      :key="p.id"
                      :value="`plugin:${p.id}`"
                    >
                      {{ p.manifest?.name ?? p.id }}
                    </option>
                  </optgroup>
                  <optgroup
                    v-if="templates.length > 0"
                    label="An instance of"
                  >
                    <option
                      v-for="t in templates"
                      :key="t.id"
                      :value="`template:${t.id}`"
                    >
                      {{ t.name }}
                    </option>
                  </optgroup>
                </select>
                <input
                  v-model="a.forward.action"
                  class="mono"
                  :list="`actions-${a.key}`"
                  :aria-label="`Action ${a.id} forwards`"
                  placeholder="Its action"
                  spellcheck="false"
                >
                <datalist :id="`actions-${a.key}`">
                  <option
                    v-for="x in targetActions(a)"
                    :key="x.id"
                    :value="x.id"
                  />
                </datalist>
              </div>
              <div
                v-for="name in forwardParams(a)"
                :key="name"
                class="row"
              >
                <template v-if="a.forward.params?.[name] !== undefined">
                  <span class="mono">{{ name }}</span>
                  <SourceInput
                    v-model="a.forward.params[name]!"
                    :label="`${a.id} ${name}`"
                    :problems="at('actions', a.id, 'forward', 'params', name)"
                    top
                  />
                  <button
                    type="button"
                    class="secondary icon"
                    :aria-label="`Remove ${a.id} ${name}`"
                    @click="setForwardParam(a, name, false)"
                  >
                    ×
                  </button>
                </template>
                <button
                  v-else
                  type="button"
                  class="secondary"
                  @click="setForwardParam(a, name, true)"
                >
                  Set {{ name }}
                </button>
              </div>
              <button
                type="button"
                class="secondary"
                @click="addForwardParam(a)"
              >
                Add a param
              </button>
            </template>
            <div
              v-else
              class="row"
            >
              <select
                v-model="a.flow"
                :aria-label="`Action ${a.id} flow`"
              >
                <option
                  value=""
                  disabled
                >
                  {{ ownedFlows.length === 0 ? "It owns no flows yet" : "Pick an owned flow" }}
                </option>
                <option
                  v-for="f in ownedFlows"
                  :key="f.id"
                  :value="f.id"
                >
                  {{ f.name }}
                </option>
              </select>
              <small class="hint">The flow needs an action trigger, inputs for the action's params and outputs for its result.</small>
            </div>
            <details>
              <summary>Params and result schemas</summary>
              <label :for="`params-${a.key}`">Params (JSON Schema)</label>
              <textarea
                :id="`params-${a.key}`"
                v-model="a.params"
                class="mono"
                rows="4"
                spellcheck="false"
              />
              <small
                v-if="localErrors[`actions/${a.key}/params`]"
                class="error"
              >{{ localErrors[`actions/${a.key}/params`] }}</small>
              <label :for="`result-${a.key}`">Result (JSON Schema, optional)</label>
              <textarea
                :id="`result-${a.key}`"
                v-model="a.result"
                class="mono"
                rows="3"
                spellcheck="false"
              />
              <small
                v-if="localErrors[`actions/${a.key}/result`]"
                class="error"
              >{{ localErrors[`actions/${a.key}/result`] }}</small>
            </details>
            <ul
              v-if="at('actions', a.id).length > 0"
              class="problems"
            >
              <li
                v-for="(p, j) in at('actions', a.id)"
                :key="j"
                :class="p.warning ? 'warn' : 'error'"
              >
                {{ p.message }}
              </li>
            </ul>
          </li>
        </ul>
        <button
          type="button"
          class="secondary"
          @click="addAction"
        >
          Add action
        </button>
      </section>

      <section class="panel">
        <h3>Events</h3>
        <p class="muted">
          Re-emitted at <code>{{ draft.alias || "…" }}:&lt;id&gt;</code> from events it hears, with <code>params</code>
          in scope, so <code>{target: {expr: "params.switcher"}}</code> hears its own switcher.
        </p>
        <ul class="list">
          <li
            v-for="(e, i) in draft.events"
            :key="e.key"
            :data-event="e.id"
          >
            <div class="row">
              <input
                v-model="e.id"
                class="mono"
                :aria-label="`Event ${i + 1} ID`"
                spellcheck="false"
              >
              <input
                v-model="e.name"
                :aria-label="`Event ${e.id} name`"
                placeholder="Name"
              >
              <button
                type="button"
                class="secondary icon"
                :aria-label="`Remove event ${e.id}`"
                @click="draft.events.splice(i, 1)"
              >
                ×
              </button>
            </div>
            <div class="row">
              <span class="muted">from</span>
              <EventSourceInput
                v-model="e.trigger"
                :index="i"
                :problems="at('events', e.id)"
              />
            </div>
            <div class="row">
              <span class="muted">only if</span>
              <ExprInput
                :model-value="e.trigger.filter ?? ''"
                :label="`Event ${e.id} filter`"
                placeholder="Always"
                :problems="at('events', e.id, 'filter')"
                @update:model-value="e.trigger.filter = $event"
              />
            </div>
            <SourceInput
              v-if="e.payload !== null"
              v-model="e.payload"
              :label="`Event ${e.id} payload`"
              :problems="at('events', e.id, 'payload')"
              top
            />
            <button
              type="button"
              class="secondary"
              @click="e.payload = e.payload === null ? { expr: 'trigger.payload' } : null"
            >
              {{ e.payload === null ? "Set its payload" : "Pass the payload on as it is" }}
            </button>
          </li>
        </ul>
        <button
          type="button"
          class="secondary"
          @click="addEvent"
        >
          Add event
        </button>
      </section>

      <section class="panel">
        <h3>Owned flows</h3>
        <OwnedFlows
          :owner="draft.id"
          :owner-name="draft.name"
          kind="composite"
        />
      </section>

      <section
        v-if="!isNew"
        class="panel"
      >
        <h3>Where it's used</h3>
        <ul
          v-if="uses.length > 0"
          class="uses"
        >
          <li
            v-for="(u, i) in uses"
            :key="i"
          >
            <a :href="entityHref(u.kind, u.id)">{{ u.text }}</a>
          </li>
        </ul>
        <p
          v-else
          class="muted"
        >
          No instances, and nothing is constrained to it.
        </p>
        <a
          class="button secondary"
          :href="hrefOf({ tab: 'composites', composite: 'new-instance' })"
        >New instance</a>
      </section>
    </template>

    <ul
      v-if="problems.filter((p) => ['', 'template', 'enabled', 'forEach'].includes(String(p.path[0] ?? ''))).length > 0"
      class="problems panel"
    >
      <li
        v-for="(p, i) in problems.filter((p) => ['', 'template', 'enabled', 'forEach'].includes(String(p.path[0] ?? '')))"
        :key="i"
        :class="p.warning ? 'warn' : 'error'"
      >
        {{ p.message }}
      </li>
    </ul>
    <div class="row panel actions-bar">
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
.composite-editor {
  display: grid;
  gap: 1rem;
}
.row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}
.list {
  list-style: none;
  margin: 0 0 8px;
  padding: 0;
  display: grid;
  gap: 12px;
}
.list > li {
  display: grid;
  gap: 6px;
  padding-bottom: 10px;
  border-bottom: 1px solid var(--border, #2a2b30);
}
textarea {
  width: 100%;
}
.uses {
  padding-left: 1.2em;
}
a.button {
  display: inline-block;
  padding: 0.3rem 0.8rem;
  border-radius: 6px;
  border: 1px solid var(--accent);
  text-decoration: none;
}
button.danger {
  border-color: var(--bad);
  color: var(--bad);
}
</style>
