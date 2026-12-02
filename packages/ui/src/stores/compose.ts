import { defineStore } from "pinia";
import { computed, ref, shallowRef } from "vue";
import { api } from "../api";
import type { Composite, SavedComposite } from "../composites/model";
import type { ProjectTransform } from "../transforms/model";
import { useCatalogStore } from "./catalog";

/**
 * Composites (composition spec §6) and the project's transforms (dataflow
 * spec §4.4) over HTTP. Neither is on the WebSocket, so this refreshes
 * after its own saves. A composite is also a connection, so saving one
 * refreshes the catalog too.
 */
export const useComposeStore = defineStore("compose", () => {
  // Replaced whole on each load; shallow, as sources nest deeply.
  const composites = shallowRef<Composite[]>([]);
  const transforms = shallowRef<ProjectTransform[]>([]);
  const loaded = ref(false);
  const error = ref<string | null>(null);
  const catalog = useCatalogStore();

  async function refresh() {
    try {
      const [c, t] = await Promise.all([api.composites(), api.transforms()]);
      composites.value = c.sort((a, b) => a.name.localeCompare(b.name));
      transforms.value = t.sort((a, b) => a.name.localeCompare(b.name));
      error.value = null;
    } catch (e) {
      error.value = e instanceof Error ? e.message : String(e);
    } finally {
      loaded.value = true;
    }
  }

  /** Creates it when it has no ID, else replaces it. Throws `ApiError` 422 with problems. */
  async function saveComposite(c: Composite): Promise<SavedComposite> {
    const saved = await api.saveComposite(c);
    await Promise.all([refresh(), catalog.refresh()]);
    return saved;
  }

  async function removeComposite(id: string) {
    try {
      await api.deleteComposite(id);
    } finally {
      await Promise.all([refresh(), catalog.refresh()]);
    }
  }

  async function saveTransform(t: ProjectTransform) {
    const saved = await api.saveTransform(t);
    await refresh();
    return saved;
  }

  async function removeTransform(id: string) {
    try {
      await api.deleteTransform(id);
    } finally {
      await refresh();
    }
  }

  const byId = computed(() => new Map(composites.value.map((c) => [c.id, c])));

  return {
    composites,
    transforms,
    loaded,
    error,
    refresh,
    saveComposite,
    removeComposite,
    saveTransform,
    removeTransform,
    composite: (id: string) => byId.value.get(id),
    /** Composites with params: the project's contracts (composition spec §6.5). */
    templates: computed(() => composites.value.filter((c) => c.template === undefined && c.params !== undefined && Object.keys(c.params).length > 0)),
    compositeName: (id: string) => byId.value.get(id)?.name ?? id,
    transform: (id: string) => transforms.value.find((t) => t.id === id),
  };
});
