<script setup lang="ts">
import { computed } from "vue";
import {
  constraintOf,
  likedSchema,
  likeOf,
  offersChoices,
  literalBinding,
  paramKindNames,
  paramKindOf,
  paramKindsFor,
  withConstraint,
  withLike,
  withParamKind,
  type Constraint,
  type ParamDef,
  type ParamKind,
  type TemplateKind,
} from "../compose/model";
import { problemsAt, type ShownProblem } from "../flows/model";
import { formOf, literal, literalText, parseLiteral, type Json, type Source } from "../sources/model";
import { useCatalogStore } from "../stores/catalog";
import { useComposeStore } from "../stores/compose";
import { useFlowsStore } from "../stores/flows";
import { useSurfacesStore } from "../stores/surfaces";
import ParamChoice from "./ParamChoice.vue";

/**
 * A template's params (composition spec §1): each a name, what it holds, a
 * default and whether an instance has to bind it. A connection param can
 * be constrained to a plugin or a custom connection template (composition spec
 * §6.5); a component's can hold a component, a flow's a flow (§1.2). One
 * like an action's param copies that param's schema and choices (§1).
 */
const props = defineProps<{ kind: TemplateKind; problems: ShownProblem[]; selfId?: string }>();
const params = defineModel<Record<string, ParamDef>>({ required: true });

const catalog = useCatalogStore();
const compose = useComposeStore();
const surfaces = useSurfacesStore();
const flows = useFlowsStore();

const kinds = computed(() => paramKindsFor(props.kind));
const names = computed(() => Object.keys(params.value));
const plugins = computed(() => catalog.plugins.filter((p) => p.manifest !== null && !p.builtIn));
const components = computed(() => surfaces.components.filter((c) => c.id !== props.selfId && c.template === undefined));
const callable = computed(() => flows.flows.filter((f) => f.id !== props.selfId && f.triggers.some((t) => t.kind === "call")));

function put(name: string, def: ParamDef) {
  params.value = { ...params.value, [name]: def };
}

function rename(from: string, to: string) {
  const name = to.trim();
  if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name) || name === from || name in params.value) return;
  params.value = Object.fromEntries(Object.entries(params.value).map(([k, v]) => [k === from ? name : k, v]));
}

function add() {
  let n = names.value.length + 1;
  while (`param${n}` in params.value) n++;
  put(`param${n}`, { type: "string" });
}

function remove(name: string) {
  const next = { ...params.value };
  delete next[name];
  params.value = next;
}

/** `plugin:<id>`, `template:<id>` or `` for any connection. */
const constraintKey = (c: Constraint) => (c === null ? "" : "plugin" in c ? `plugin:${c.plugin}` : `template:${c.template}`);
function setConstraint(name: string, key: string) {
  const [how, id] = [key.slice(0, key.indexOf(":")), key.slice(key.indexOf(":") + 1)];
  const c: Constraint = key === "" ? null : how === "plugin" ? { plugin: id } : { template: id };
  put(name, withConstraint(params.value[name]!, c));
}

const defaultIsLiteral = (def: ParamDef) => def.default === undefined || formOf(def.default as Source) === "literal";
const defaultText = (def: ParamDef) => literalText(literalBinding(def.default as Source | undefined));
/** A default given as a value; empty clears it. */
function setDefault(name: string, value: Json | undefined) {
  const def = { ...params.value[name]! };
  if (value === undefined || value === "") delete def.default;
  else def.default = literal(value);
  put(name, def);
}

function setRequired(name: string, on: boolean) {
  const def = { ...params.value[name]! };
  if (on) def.required = true;
  else delete def.required;
  put(name, def);
}

// ---- Like an action's param ----

const connections = computed(() => catalog.connections.filter((c) => !c.builtIn));
/** `<action>/<param>` for every param of every action of a connection's plugin. */
function actionParams(connId: string): { key: string; name: string }[] {
  const conn = catalog.connections.find((c) => c.id === connId);
  const manifest = conn === undefined ? null : catalog.manifest(conn.plugin);
  return (manifest?.actions ?? []).flatMap((a) =>
    Object.entries(a.params.properties ?? {}).map(([param, schema]) => ({
      key: `${a.id}/${param}`,
      name: `${a.name}: ${schema.title ?? param}`,
    })),
  );
}
function setLike(name: string, connId: string, key: string) {
  const [action, param] = key === "" ? ["", ""] : [key.slice(0, key.indexOf("/")), key.slice(key.indexOf("/") + 1)];
  const conn = catalog.connections.find((c) => c.id === connId);
  const like = { conn: connId, action, param };
  put(name, withLike(params.value[name]!, like, conn === undefined ? undefined : likedSchema(like, catalog.manifest(conn.plugin))));
}
const likeKey = (def: ParamDef) => {
  const l = likeOf(def);
  return l === null || l.action === "" ? "" : `${l.action}/${l.param}`;
};

const at = (name: string) => problemsAt(props.problems, ["params", name]);
</script>

<template>
  <div class="params">
    <p class="muted">
      Where its instances may differ. Its body reads them as <code>params.&lt;name&gt;</code>; a required one with no
      default makes it a template that's only used through instances.
    </p>
    <ul>
      <li
        v-for="name in names"
        :key="name"
        class="row"
        :data-param="name"
      >
        <input
          :value="name"
          :aria-label="`Param ${name} name`"
          class="mono name"
          spellcheck="false"
          @change="rename(name, ($event.target as HTMLInputElement).value)"
        >
        <select
          :value="paramKindOf(params[name]!)"
          :aria-label="`Param ${name} holds`"
          @change="put(name, withParamKind(params[name]!, ($event.target as HTMLSelectElement).value as ParamKind))"
        >
          <option
            v-for="k in kinds"
            :key="k"
            :value="k"
          >
            {{ paramKindNames[k] }}
          </option>
        </select>
        <select
          v-if="paramKindOf(params[name]!) === 'target'"
          :value="constraintKey(constraintOf(params[name]!))"
          :aria-label="`Param ${name} constraint`"
          @change="setConstraint(name, ($event.target as HTMLSelectElement).value)"
        >
          <option value="">
            Any connection
          </option>
          <optgroup
            v-if="plugins.length > 0"
            label="Of a plugin"
          >
            <option
              v-for="p in plugins"
              :key="p.id"
              :value="`plugin:${p.id}`"
            >
              {{ p.manifest?.name ?? p.id }}
            </option>
          </optgroup>
          <optgroup
            v-if="compose.templates.length > 0"
            label="An instance of"
          >
            <option
              v-for="t in compose.templates"
              :key="t.id"
              :value="`template:${t.id}`"
            >
              {{ t.name }}
            </option>
          </optgroup>
        </select>
        <template v-else-if="paramKindOf(params[name]!) === 'like'">
          <select
            :value="likeOf(params[name]!)?.conn ?? ''"
            :aria-label="`Param ${name} connection`"
            @change="setLike(name, ($event.target as HTMLSelectElement).value, '')"
          >
            <option
              value=""
              disabled
            >
              Pick a connection
            </option>
            <option
              v-for="c in connections"
              :key="c.id"
              :value="c.id"
            >
              {{ c.alias }}
            </option>
          </select>
          <select
            :value="likeKey(params[name]!)"
            :aria-label="`Param ${name} like`"
            :disabled="(likeOf(params[name]!)?.conn ?? '') === ''"
            @change="setLike(name, likeOf(params[name]!)!.conn, ($event.target as HTMLSelectElement).value)"
          >
            <option
              value=""
              disabled
            >
              Pick an action's param
            </option>
            <option
              v-for="p in actionParams(likeOf(params[name]!)?.conn ?? '')"
              :key="p.key"
              :value="p.key"
            >
              {{ p.name }}
            </option>
          </select>
          <ParamChoice
            v-if="offersChoices(params[name]!) && defaultIsLiteral(params[name]!)"
            :model-value="literalBinding(params[name]!.default as Source | undefined)"
            :def="params[name]!"
            :label="`Param ${name} default`"
            empty="No default"
            @update:model-value="setDefault(name, $event)"
          />
          <input
            v-else-if="likeKey(params[name]!) !== '' && defaultIsLiteral(params[name]!)"
            :value="defaultText(params[name]!)"
            :aria-label="`Param ${name} default`"
            class="mono"
            placeholder="No default"
            spellcheck="false"
            @change="setDefault(name, parseLiteral(($event.target as HTMLInputElement).value))"
          >
        </template>
        <select
          v-else-if="paramKindOf(params[name]!) === 'component'"
          :value="literalBinding(params[name]!.default as Source | undefined) ?? ''"
          :aria-label="`Param ${name} default`"
          @change="setDefault(name, ($event.target as HTMLSelectElement).value)"
        >
          <option value="">
            No default
          </option>
          <option
            v-for="c in components"
            :key="c.id"
            :value="c.id"
          >
            {{ c.name }}
          </option>
        </select>
        <select
          v-else-if="paramKindOf(params[name]!) === 'flow'"
          :value="literalBinding(params[name]!.default as Source | undefined) ?? ''"
          :aria-label="`Param ${name} default`"
          @change="setDefault(name, ($event.target as HTMLSelectElement).value)"
        >
          <option value="">
            No default
          </option>
          <option
            v-for="f in callable"
            :key="f.id"
            :value="f.id"
          >
            {{ f.name }}
          </option>
        </select>
        <template v-else>
          <input
            v-if="defaultIsLiteral(params[name]!)"
            :value="defaultText(params[name]!)"
            :aria-label="`Param ${name} default`"
            class="mono"
            placeholder="No default"
            spellcheck="false"
            @change="setDefault(name, parseLiteral(($event.target as HTMLInputElement).value))"
          >
          <span
            v-else
            class="muted"
          >Default follows state</span>
        </template>
        <label class="check">
          <input
            type="checkbox"
            :checked="params[name]!.required === true"
            @change="setRequired(name, ($event.target as HTMLInputElement).checked)"
          >
          Required
        </label>
        <button
          type="button"
          class="secondary icon"
          :aria-label="`Remove param ${name}`"
          title="Remove"
          @click="remove(name)"
        >
          ×
        </button>
        <ul
          v-if="at(name).length > 0"
          class="problems"
        >
          <li
            v-for="(p, j) in at(name)"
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
      @click="add"
    >
      Add param
    </button>
  </div>
</template>

<style scoped>
ul {
  list-style: none;
  margin: 0 0 8px;
  padding: 0;
  display: grid;
  gap: 6px;
}
.row {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
}
.name {
  width: 10em;
}
.check {
  display: inline-flex;
  gap: 4px;
  align-items: center;
}
.problems {
  flex-basis: 100%;
}
</style>
