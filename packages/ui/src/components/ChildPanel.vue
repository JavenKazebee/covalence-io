<script setup lang="ts">
import { computed } from "vue";
import type { ParamDef } from "../compose/model";
import { problemsAt, type ShownProblem } from "../flows/model";
import { hrefOf } from "../nav";
import type { Source } from "../sources/model";
import { useSurfacesStore } from "../stores/surfaces";
import type { Child, Component } from "../surfaces/model";
import ParamBindingInput from "./ParamBindingInput.vue";

/**
 * A child on the selected key (composition spec §8): the component it's
 * made of, which of the container's controls its controls take, and its
 * params, bound in the container's scope.
 */
const props = defineProps<{ container: Component; slug: string; problems: ShownProblem[]; readonly: boolean }>();
const child = defineModel<Child>({ required: true });
const emit = defineEmits<{ save: []; remove: []; detach: [] }>();

const surfaces = useSurfacesStore();
const template = computed(() => (typeof child.value.template === "string" ? surfaces.component(child.value.template) : undefined));
const heldBy = computed(() => (typeof child.value.template === "string" ? null : child.value.template.param));
/** Its params' definitions: the template's, or, for one a param holds, none known ahead. */
const defs = computed(() => Object.entries((template.value?.template === undefined ? template.value?.params : undefined) ?? {}) as [string, ParamDef][]);
const at = (...path: (string | number)[]) => problemsAt(props.problems, ["children", props.slug, ...path]);

function bind(name: string, source: Source | undefined) {
  const params = { ...(child.value.params ?? {}) } as Record<string, unknown>;
  if (source === undefined) delete params[name];
  else params[name] = source;
  child.value = { ...child.value, params };
}

const paramOf = (name: string) => child.value.params?.[name] as Source | undefined;

function map(its: string, mine: string) {
  child.value = { ...child.value, controls: { ...(child.value.controls ?? {}), [its]: mine } };
}

function setTemplate(id: string) {
  const t = surfaces.component(id);
  if (t === undefined) return;
  // Its controls take the same keys, as far as there are as many.
  const mine = Object.values(child.value.controls ?? {});
  const controls = Object.fromEntries(t.controls.map((c, i) => [c.id, mine[i] ?? mine[0] ?? ""]));
  child.value = { ...child.value, template: id, controls, params: {} };
}
const others = computed(() => surfaces.components.filter((c) => c.id !== props.container.id && c.show === undefined));
</script>

<template>
  <div
    class="child"
    :data-child="slug"
  >
    <div class="row">
      <h4>Child <code>{{ slug }}</code></h4>
      <span class="spacer" />
      <template v-if="!readonly">
        <button
          type="button"
          class="secondary"
          :disabled="heldBy !== null"
          :title="heldBy !== null ? 'A param chooses it: change the param instead' : 'Make a copy of its component that only this child uses'"
          @click="emit('detach')"
        >
          Detach…
        </button>
        <button
          type="button"
          class="secondary danger"
          @click="emit('remove')"
        >
          Remove
        </button>
      </template>
    </div>
    <p v-if="heldBy !== null">
      Made of whichever component its container's <code>{{ heldBy }}</code> param holds.
    </p>
    <div
      v-else
      class="row"
    >
      <label :for="`child-${slug}-template`">Made of</label>
      <select
        :id="`child-${slug}-template`"
        :value="child.template"
        :disabled="readonly"
        @change="setTemplate(($event.target as HTMLSelectElement).value)"
      >
        <option
          v-for="c in others"
          :key="c.id"
          :value="c.id"
        >
          {{ c.name }}
        </option>
      </select>
      <a
        v-if="template !== undefined"
        :href="hrefOf({ tab: 'surfaces', component: template.id })"
      >Open {{ template.name }}</a>
    </div>
    <p
      v-if="child.forEach !== undefined"
      class="muted"
    >
      One per item of a list, on {{ Array.isArray(child.over) ? (child.over as string[]).join(", ") : "its controls" }}{{ child.overflow === "scroll" ? ", scrolled" : "" }}.
      <code>item</code> is in scope in its params.
    </p>
    <table
      v-else-if="template !== undefined"
      class="mapping"
    >
      <thead>
        <tr>
          <th>Its control</th>
          <th>Takes</th>
        </tr>
      </thead>
      <tbody>
        <tr
          v-for="c in template.controls"
          :key="c.id"
        >
          <td class="mono">
            {{ c.id }}
          </td>
          <td>
            <select
              :value="child.controls?.[c.id] ?? ''"
              :aria-label="`${slug} ${c.id} takes`"
              :disabled="readonly"
              @change="map(c.id, ($event.target as HTMLSelectElement).value)"
            >
              <option
                value=""
                disabled
              >
                None
              </option>
              <option
                v-for="k in container.controls"
                :key="k.id"
                :value="k.id"
              >
                {{ k.id }}
              </option>
            </select>
          </td>
        </tr>
      </tbody>
    </table>
    <template v-if="defs.length > 0">
      <h4>Params</h4>
      <p class="muted">
        Bound here, where <code>params</code> is {{ container.name }}'s.
      </p>
      <ParamBindingInput
        v-for="[name, def] in defs"
        :key="name"
        :name="name"
        :def="def"
        :model-value="paramOf(name)"
        :problems="at('params', name)"
        :self-id="container.id"
        @update:model-value="readonly ? undefined : bind(name, $event)"
      />
    </template>
    <ul
      v-if="at().filter((p) => p.path[2] !== 'params').length > 0"
      class="problems"
    >
      <li
        v-for="(p, i) in at().filter((p) => p.path[2] !== 'params')"
        :key="i"
        :class="p.warning ? 'warn' : 'error'"
      >
        {{ p.message }}
      </li>
    </ul>
    <button
      v-if="!readonly"
      type="button"
      @click="emit('save')"
    >
      Save
    </button>
  </div>
</template>

<style scoped>
.child {
  display: grid;
  gap: 8px;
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
h4 {
  margin: 0;
}
button.danger {
  border-color: var(--bad);
  color: var(--bad);
}
</style>
