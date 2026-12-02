<script setup lang="ts">
import { computed } from "vue";
import { describeTrigger, newFlowDraft, type Trigger } from "../flows/model";
import { hrefOf, navigate } from "../nav";
import { useCatalogStore } from "../stores/catalog";
import { useFlowsStore } from "../stores/flows";
import { useSurfacesStore } from "../stores/surfaces";

/**
 * The flows a component or composite owns (composition spec §2): they run
 * per instance with its `params`, and go with it. A new one starts owned,
 * with a trigger on the owner: a control's press, or a composite's action.
 */
const props = defineProps<{ owner: string; ownerName: string; kind: "component" | "composite"; firstControl?: string }>();

const flows = useFlowsStore();
const catalog = useCatalogStore();
const surfaces = useSurfacesStore();
const owned = computed(() => flows.flows.filter((f) => f.owner === props.owner));

function create() {
  const draft = newFlowDraft();
  draft.owner = props.owner;
  draft.name = `${props.ownerName} flow`;
  const trigger: Trigger =
    props.kind === "composite"
      ? { kind: "action" }
      : { kind: "event", from: { controls: props.firstControl ?? "key" }, event: "press" };
  draft.triggers = [trigger];
  flows.prefill = draft;
  navigate({ tab: "flows", flow: "new" });
}
</script>

<template>
  <div class="owned">
    <p class="muted">
      They run once per instance, with its <code>params</code>, and are deleted with it.
      <template v-if="kind === 'component'">
        Their triggers name its controls: <code>from: {controls}</code>.
      </template>
      <template v-else>
        One with an action trigger can carry out one of its actions.
      </template>
    </p>
    <ul v-if="owned.length > 0">
      <li
        v-for="f in owned"
        :key="f.id"
        :data-flow="f.slug"
      >
        <a :href="hrefOf({ tab: 'flows', flow: f.id })">{{ f.name }}</a>
        <span class="muted">
          · {{ f.triggers.map((t) => describeTrigger(t, catalog.alias, surfaces.componentName)).join(", ") || "no triggers" }}
          {{ f.enabled ? "" : "· disabled" }}
        </span>
      </li>
    </ul>
    <p
      v-else
      class="muted"
    >
      It owns no flows yet.
    </p>
    <button
      type="button"
      class="secondary"
      :disabled="owner === ''"
      :title="owner === '' ? 'Save it first' : ''"
      @click="create"
    >
      New owned flow
    </button>
  </div>
</template>

<style scoped>
ul {
  margin: 0 0 8px;
  padding-left: 1.2em;
}
</style>
