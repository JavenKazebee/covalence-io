<script setup lang="ts">
import { computed, onMounted } from "vue";
import CustomConnectionEditor from "../components/CustomConnectionEditor.vue";
import { isAbstract } from "../compose/model";
import type { CustomConnection } from "../custom-connections/model";
import { useLiveState } from "../live/useLiveState";
import { hrefOf } from "../nav";
import { useCatalogStore } from "../stores/catalog";
import { useComposeStore } from "../stores/compose";
import { useFlowsStore } from "../stores/flows";
import { useSurfacesStore } from "../stores/surfaces";

/** Custom connections (composition spec §6): templates, instances and plain ones. */
defineProps<{ customConnection?: string }>();

const compose = useComposeStore();
const catalog = useCatalogStore();
const flows = useFlowsStore();
const surfaces = useSurfacesStore();
onMounted(() => void Promise.all([compose.refresh(), catalog.refresh(), flows.refresh(), surfaces.refresh()]));

const live = useLiveState("sys.connections");
const connected = (id: string) => live.leaves.value.find((l) => l.path === `sys.connections.${id}.connected`)?.value;

function what(c: CustomConnection): string {
  if (c.template !== undefined) return `Instance of ${compose.customConnectionName(c.template)}${c.forEach ? ", one per item" : ""}`;
  const params = c.params as Record<string, never> | undefined;
  if (params === undefined || Object.keys(params).length === 0) return "CustomConnection";
  return isAbstract(params) ? "Template, used through instances" : "Template";
}
const rows = computed(() => compose.customConnections.map((c) => ({ c, what: what(c), on: connected(c.id) })));
</script>

<template>
  <CustomConnectionEditor
    v-if="customConnection !== undefined"
    :id="customConnection"
  />
  <section
    v-else
    class="panel"
  >
    <div class="row list-head">
      <h2>Custom connections</h2>
      <span class="spacer" />
      <a
        class="button"
        :href="hrefOf({ tab: 'custom-connections', customConnection: 'new' })"
      >New custom connection</a>
      <a
        class="button secondary"
        :href="hrefOf({ tab: 'custom-connections', customConnection: 'new-instance' })"
      >New instance</a>
    </div>
    <p class="muted">
      A custom connection is a connection built from others: "Camera A" out of a PTZ head, a switcher's tally and a recorder. A
      template with params is a kind of thing; each instance binds its own devices.
    </p>
    <p
      v-if="compose.error"
      class="error"
    >
      {{ compose.error }}
    </p>
    <p
      v-else-if="compose.loaded && compose.customConnections.length === 0"
      class="muted"
    >
      No custom connections yet.
    </p>
    <table
      v-else
      data-testid="custom-connections"
    >
      <thead>
        <tr>
          <th>Name</th>
          <th>Alias</th>
          <th>What</th>
          <th>Connected</th>
        </tr>
      </thead>
      <tbody>
        <tr
          v-for="{ c, what: w, on } in rows"
          :key="c.id"
          :data-custom-connection="c.alias"
        >
          <td>
            <a :href="hrefOf({ tab: 'custom-connections', customConnection: c.id })">{{ c.name }}</a>
          </td>
          <td class="mono">
            {{ c.alias }}
          </td>
          <td class="muted">
            {{ w }}
          </td>
          <td>
            <span
              v-if="on !== undefined"
              class="badge"
              :class="on ? 'good' : 'muted'"
            >{{ on ? "yes" : "no" }}</span>
          </td>
        </tr>
      </tbody>
    </table>
  </section>
</template>

<style scoped>
.list-head {
  margin-bottom: 0.75rem;
  gap: 8px;
}
.list-head h2 {
  margin: 0;
}
.spacer {
  flex: 1;
}
a.button {
  padding: 0.4rem 0.9rem;
  border-radius: 6px;
  background: var(--accent);
  color: #fff;
  text-decoration: none;
}
a.button.secondary {
  background: transparent;
  color: var(--accent);
  border: 1px solid var(--accent);
}
</style>
