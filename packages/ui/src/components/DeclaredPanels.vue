<script setup lang="ts">
import { computed, ref } from "vue";
import {
  freshId,
  newActionDraft,
  newEventDraft,
  newStateLeaf,
  type ActionDraft,
  type DeclaredDraft,
} from "../custom-connections/model";
import { problemsAt, type ShownProblem } from "../flows/model";
import ActionFlow from "./ActionFlow.vue";
import CellPanel from "./CellPanel.vue";
import EventSourceInput from "./EventSourceInput.vue";
import ExprInput from "./ExprInput.vue";
import SourceInput from "./SourceInput.vue";

/**
 * What a custom connection or a component declares (composition spec
 * §6.1–§6.3, §7.5), edited the same way for both: state by dotted path,
 * each value in the panel a variable's is, actions that each run a flow it
 * owns, and events it re-emits.
 */
const props = withDefaults(
  defineProps<{
    /** Its ID; empty until it's saved, as a flow needs its owner. */
    owner: string;
    ownerName: string;
    /** "custom connection" or "component", in the hints. */
    what: string;
    /** Its home as text, where its state and events are: `camA`, `component.cameras`. */
    home: string;
    paramNames: string[];
    problems: ShownProblem[];
    /** Problems found before sending, by field: `state/<key>`, `actions/<key>/params`. */
    localErrors: Record<string, string>;
    /** A component's events may come from its own controls. */
    controls?: boolean;
  }>(),
  { controls: false },
);
const declared = defineModel<DeclaredDraft>({ required: true });
/** A flow was made or picked for an action: the owner names it, and is saved. */
const emit = defineEmits<{ chosen: [action: ActionDraft, flow: string] }>();

const at = (...path: (string | number)[]) => problemsAt(props.problems, path);
const home = computed(() => props.home || "…");

function addLeaf() {
  declared.value.state.push(newStateLeaf(freshId("value", declared.value.state.map((l) => l.path))));
}
function addAction() {
  declared.value.actions.push(newActionDraft(freshId("action", declared.value.actions.map((a) => a.id))));
}
function addEvent() {
  declared.value.events.push(newEventDraft(freshId("event", declared.value.events.map((e) => e.id))));
}

const statePanels = ref<InstanceType<typeof CellPanel>[]>([]);
/** Whether a state value's options or initial value don't parse. */
const anyBad = computed(() => statePanels.value.some((p) => p.anyBad));
defineExpose({ anyBad });
</script>

<template>
  <section class="panel">
    <h3>State</h3>
    <p class="muted">
      At <code>{{ home }}.&lt;path&gt;</code>{{ what === "component" ? ", for each copy" : "" }}.
      Each value is computed, with <code>params</code> and <code>state</code> in scope
      (<code>target(params.camera).tally.program</code>), or set by the flows it owns, with
      <code>set</code> on <code>state.&lt;path&gt;</code>.
    </p>
    <ul class="list">
      <li
        v-for="(leaf, i) in declared.state"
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
            @click="declared.state.splice(i, 1)"
          >
            ×
          </button>
          <small
            v-if="localErrors[`state/${leaf.key}`]"
            class="error"
          >{{ localErrors[`state/${leaf.key}`] }}</small>
        </div>
        <CellPanel
          ref="statePanels"
          v-model="leaf.cell"
          :id-prefix="`state-${leaf.key}`"
          writable
          :blank-reducer="{ use: 'toggle', on: { from: '' } }"
          :problems="at('state', leaf.path, 'value')"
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
    <slot name="state" />
  </section>

  <section class="panel">
    <h3>Actions</h3>
    <p class="muted">
      Each runs a flow the {{ what }} owns{{ what === "component" ? ", for the copy it's on" : "" }}: one
      action passed on, edited here, or a flow with more steps. Its steps read the action's params as
      <code>input</code>.
    </p>
    <ul class="list">
      <li
        v-for="(a, i) in declared.actions"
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
          <button
            type="button"
            class="secondary icon"
            :aria-label="`Remove action ${a.id}`"
            @click="declared.actions.splice(i, 1)"
          >
            ×
          </button>
        </div>
        <ActionFlow
          :custom-connection="owner"
          :custom-connection-name="ownerName"
          :action="a.id"
          :params="a.params"
          :result="a.result"
          :flow="a.flow"
          :param-names="paramNames"
          @chosen="emit('chosen', a, $event)"
        />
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
      Re-emitted at <code>{{ home }}:&lt;id&gt;</code> from events it hears{{ controls ? ", its own keys included" : "" }}, with <code>params</code> in scope, so <code>{target: {expr: "params.switcher"}}</code> hears its own
      switcher.
    </p>
    <ul class="list">
      <li
        v-for="(e, i) in declared.events"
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
            @click="declared.events.splice(i, 1)"
          >
            ×
          </button>
        </div>
        <div class="row">
          <span class="muted">from</span>
          <EventSourceInput
            v-model="e.trigger"
            :index="i"
            :owner="controls ? owner : undefined"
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
</template>

<style scoped>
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
</style>
