<script setup lang="ts">
import { computed } from "vue";
import { entityHref } from "../compose/links";
import {
  forEachMode,
  isAbstract,
  keyText,
  liveItems,
  targetsPick,
  usesOf,
  type ForEach,
  type ForEachMode,
  type ParamDef,
  type TemplateKind,
} from "../compose/model";
import { problemsAt, type ShownProblem } from "../flows/model";
import { useLiveState } from "../live/useLiveState";
import { newSource, type Json, type Source } from "../sources/model";
import { useCatalogStore } from "../stores/catalog";
import { useComposeStore } from "../stores/compose";
import { useFlowsStore } from "../stores/flows";
import { useSurfacesStore } from "../stores/surfaces";
import ParamBindingInput from "./ParamBindingInput.vue";
import SourceInput from "./SourceInput.vue";

/**
 * One panel for an instance of any kind (composition spec §1): the
 * template it uses, its params' bindings, `forEach` and its live items
 * (§4), Detach (§5), and where else the template is used.
 */
const props = withDefaults(
  defineProps<{
    kind: TemplateKind;
    /** The templates it may use. */
    templates: { id: string; name: string; params?: Record<string, ParamDef> }[];
    /** Its home in the state tree, where its items are; empty before it's saved. */
    home: string;
    problems: ShownProblem[];
    /** Whether it can be detached: it's saved. */
    saved: boolean;
    /** Whether it can have `forEach`. */
    forEach?: boolean;
    selfId?: string;
    /** Its fields' IDs' prefix, where a page has more than one. */
    fieldId?: string;
  }>(),
  { forEach: true, selfId: undefined, fieldId: undefined },
);
const template = defineModel<string>("template", { required: true });
const params = defineModel<Record<string, Source>>("params", { required: true });
const each = defineModel<ForEach | undefined>("each", { required: true });
const emit = defineEmits<{ detach: [] }>();

const catalog = useCatalogStore();
const compose = useComposeStore();
const flows = useFlowsStore();
const surfaces = useSurfacesStore();

const chosen = computed(() => props.templates.find((t) => t.id === template.value));
const defs = computed(() => Object.entries(chosen.value?.params ?? {}));
/** Bindings of params the template no longer has. */
const strays = computed(() => Object.keys(params.value).filter((n) => !(n in (chosen.value?.params ?? {}))));

function bind(name: string, source: Source | undefined) {
  const next = { ...params.value };
  if (source === undefined) delete next[name];
  else next[name] = source;
  params.value = next;
}

// ---- forEach ----

const mode = computed(() => forEachMode(each.value));
function setMode(m: ForEachMode) {
  const key = each.value?.key;
  const base: ForEach | undefined =
    m === "none"
      ? undefined
      : m === "items"
        ? { items: newSource("ref") }
        : { targets: (plugins.value[0] === undefined ? {} : { plugin: plugins.value[0].id }) as Record<string, Json> };
  each.value = base === undefined ? undefined : key === undefined ? base : { ...base, key };
}
const items = computed<Source>({
  get: () => (each.value !== undefined && "items" in each.value ? each.value.items : null),
  set: (s) => {
    if (each.value !== undefined) each.value = { ...each.value, items: s } as ForEach;
  },
});
const pick = computed(() => targetsPick(each.value));
const pickKey = computed(() => (pick.value === null ? "" : "plugin" in pick.value ? `plugin:${pick.value.plugin}` : `template:${pick.value.template}`));
function setPick(key: string) {
  const i = key.indexOf(":");
  const [how, id] = [key.slice(0, i), key.slice(i + 1)];
  const targets: Record<string, Json> = how === "plugin" ? { plugin: id } : { template: id };
  each.value = { ...(each.value?.key === undefined ? {} : { key: each.value.key }), targets } as ForEach;
}
function setKey(text: string) {
  if (each.value === undefined) return;
  const next = { ...each.value } as ForEach;
  if (text.trim() === "") delete next.key;
  else next.key = text.trim();
  each.value = next;
}
const plugins = computed(() => catalog.plugins.filter((p) => p.manifest !== null && !p.builtIn));
/**
 * A custom connection's list never picks instances of its own template, which
 * would grow an item each time it listed one (composition spec §6.4).
 */
const pickTemplates = computed(() => (props.kind === "customConnection" ? compose.templates.filter((t) => t.id !== template.value) : compose.templates));
const fieldId = computed(() => props.fieldId ?? props.kind);

const live = useLiveState(() => (props.home === "" || mode.value === "none" ? "" : `${props.home}.items`));
const liveKeys = computed(() => liveItems(live.leaves.value.map((l) => l.path), props.home));

// ---- Uses ----

const uses = computed(() =>
  template.value === ""
    ? []
    : usesOf(template.value, {
      flows: [...flows.flows, ...flows.instances],
      components: surfaces.components,
      customConnections: compose.customConnections,
    }).filter((u) => u.id !== props.selfId),
);
const at = (...path: (string | number)[]) => problemsAt(props.problems, path);
</script>

<template>
  <div class="instance">
    <div class="row">
      <div class="field">
        <label :for="`${fieldId}-template`">Instance of</label>
        <select
          :id="`${fieldId}-template`"
          v-model="template"
        >
          <option
            value=""
            disabled
          >
            Pick a template
          </option>
          <option
            v-for="t in templates"
            :key="t.id"
            :value="t.id"
          >
            {{ t.name }}{{ isAbstract(t.params) ? "" : " (usable by itself too)" }}
          </option>
        </select>
        <small
          v-for="(p, i) in at('template')"
          :key="i"
          :class="p.warning ? 'warn' : 'error'"
        >{{ p.message }}</small>
      </div>
      <a
        v-if="template !== ''"
        :href="entityHref(kind, template)"
      >Open the template</a>
      <span class="spacer" />
      <button
        v-if="saved"
        type="button"
        class="secondary"
        title="Make it a plain entity with its template's body copied in. It won't follow the template any more."
        @click="emit('detach')"
      >
        Detach…
      </button>
    </div>

    <h4>Params</h4>
    <p
      v-if="defs.length === 0"
      class="muted"
    >
      {{ chosen === undefined ? "Pick a template to bind its params." : "Its template has no params." }}
    </p>
    <div class="bindings">
      <ParamBindingInput
        v-for="[name, def] in defs"
        :key="`${template}/${name}`"
        :name="name"
        :def="def"
        :model-value="params[name]"
        :problems="at('params', name)"
        :self-id="selfId"
        @update:model-value="bind(name, $event)"
      />
    </div>
    <p
      v-if="strays.length > 0"
      class="warn"
    >
      Bound but not in the template: {{ strays.join(", ") }}.
      <button
        type="button"
        class="secondary"
        @click="strays.forEach((n) => bind(n, undefined))"
      >
        Drop them
      </button>
    </p>

    <template v-if="props.forEach">
      <h4>One per item</h4>
      <div class="row">
        <select
          :value="mode"
          aria-label="Instances"
          @change="setMode(($event.target as HTMLSelectElement).value as ForEachMode)"
        >
          <option value="none">
            One instance
          </option>
          <option value="items">
            One per item of a list
          </option>
          <option value="targets">
            One per connection
          </option>
        </select>
        <select
          v-if="mode === 'targets'"
          :value="pickKey"
          aria-label="Connections"
          @change="setPick(($event.target as HTMLSelectElement).value)"
        >
          <option
            v-if="pick === null"
            value=""
            disabled
          >
            Pick which
          </option>
          <optgroup label="Every connection of">
            <option
              v-for="p in plugins"
              :key="p.id"
              :value="`plugin:${p.id}`"
            >
              {{ p.manifest?.name ?? p.id }}
            </option>
          </optgroup>
          <optgroup
            v-if="pickTemplates.length > 0"
            label="Every instance of"
          >
            <option
              v-for="t in pickTemplates"
              :key="t.id"
              :value="`template:${t.id}`"
            >
              {{ t.name }}
            </option>
          </optgroup>
        </select>
        <div
          v-if="mode !== 'none'"
          class="field"
        >
          <input
            :value="each?.key ?? ''"
            aria-label="Item key"
            class="mono"
            placeholder="Key: the item itself"
            spellcheck="false"
            @change="setKey(($event.target as HTMLInputElement).value)"
          >
        </div>
      </div>
      <SourceInput
        v-if="mode === 'items'"
        v-model="items"
        label="Items"
        top
        :problems="at('forEach', 'items')"
      />
      <p
        v-if="mode !== 'none'"
        class="muted"
      >
        <code>item</code>, <code>index</code> and <code>key</code> are in scope while its params are bound, so bind one to
        <code>item</code>. A connection item is <code>{conn}</code>.
      </p>
      <small
        v-for="(p, i) in at('forEach').filter((p) => p.path[1] !== 'items')"
        :key="i"
        :class="p.warning ? 'warn' : 'error'"
      >{{ p.message }}</small>
      <p
        v-if="mode !== 'none' && home !== ''"
        data-testid="live-items"
      >
        <span class="muted">Items now:</span>
        <template v-if="liveKeys.length > 0">
          <span
            v-for="k in liveKeys"
            :key="k"
            class="badge"
          >{{ keyText(k) }}</span>
        </template>
        <span
          v-else
          class="muted"
        > none</span>
      </p>
    </template>

    <template v-if="uses.length > 0">
      <h4>Its template is also used by</h4>
      <ul class="uses">
        <li
          v-for="(u, i) in uses"
          :key="i"
        >
          <a :href="entityHref(u.kind, u.id)">{{ u.text }}</a>
        </li>
      </ul>
    </template>
  </div>
</template>

<style scoped>
.instance {
  display: grid;
  gap: 8px;
}
.row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: flex-end;
}
.spacer {
  flex: 1;
}
.bindings {
  display: grid;
  gap: 10px;
}
.uses {
  margin: 0;
  padding-left: 1.2em;
}
h4 {
  margin: 8px 0 0;
}
.badge {
  margin-left: 4px;
}
</style>
