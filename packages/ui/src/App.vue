<script setup lang="ts">
import { onMounted, watch } from "vue";
import HostStatus from "./components/HostStatus.vue";
import { hrefOf, tabs, useRoute, type Tab } from "./nav";
import { useCatalogStore } from "./stores/catalog";
import { useFlowsStore } from "./stores/flows";
import { useLiveStore } from "./stores/live";
import ActionsView from "./views/ActionsView.vue";
import CustomConnectionsView from "./views/CustomConnectionsView.vue";
import ConnectionsView from "./views/ConnectionsView.vue";
import FlowsView from "./views/FlowsView.vue";
import JournalView from "./views/JournalView.vue";
import StateView from "./views/StateView.vue";
import SurfacesView from "./views/SurfacesView.vue";
import TransformsView from "./views/TransformsView.vue";
import VariablesView from "./views/VariablesView.vue";
import { useSurfacesStore } from "./stores/surfaces";
import { useComposeStore } from "./stores/compose";
import { useLiveClient } from "./live/useLiveState";

const route = useRoute();
const live = useLiveStore();
const catalog = useCatalogStore();
const flows = useFlowsStore();
const surfaces = useSurfacesStore();
const compose = useComposeStore();

const titles: Record<Tab, string> = {
  connections: "Connections",
  "custom-connections": "Custom connections",
  state: "State",
  actions: "Actions",
  surfaces: "Surfaces",
  variables: "Variables",
  transforms: "Transforms",
  flows: "Flows",
  journal: "Journal",
};

// The header shows host status from the start, before any screen subscribes.
useLiveClient();
// Flow, surface, component and custom connection names are for the journal and other tabs too.
onMounted(() => void Promise.all([catalog.refresh(), flows.refresh(), surfaces.refresh(), compose.refresh()]));
// Manifests appear once the host has loaded the plugins.
watch(
  () => live.host?.phase === "ready" && live.host.generation,
  (ready) => {
    if (ready !== false) void catalog.refresh();
  },
);
</script>

<template>
  <header class="app-header">
    <h1>Covalence IO</h1>
    <nav aria-label="Screens">
      <a
        v-for="tab in tabs"
        :key="tab"
        :href="hrefOf({ tab })"
        :aria-current="route.tab === tab ? 'page' : undefined"
      >{{ titles[tab] }}</a>
    </nav>
    <HostStatus />
  </header>
  <main>
    <ConnectionsView
      v-if="route.tab === 'connections'"
      :traffic-of="route.conn"
    />
    <CustomConnectionsView
      v-else-if="route.tab === 'custom-connections'"
      :custom-connection="route.customConnection"
    />
    <TransformsView
      v-else-if="route.tab === 'transforms'"
      :transform="route.transform"
    />
    <StateView
      v-else-if="route.tab === 'state'"
      :path="route.path"
    />
    <ActionsView v-else-if="route.tab === 'actions'" />
    <SurfacesView
      v-else-if="route.tab === 'surfaces'"
      :surface="route.surface"
      :component="route.component"
      :control="route.control"
    />
    <VariablesView
      v-else-if="route.tab === 'variables'"
      :variable="route.variable"
    />
    <FlowsView
      v-else-if="route.tab === 'flows'"
      :flow="route.flow"
    />
    <JournalView
      v-else
      :seq="route.seq"
    />
  </main>
</template>
