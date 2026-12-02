<script setup lang="ts">
import { onMounted } from "vue";
import TransformEditor from "../components/TransformEditor.vue";
import { hrefOf } from "../nav";
import { useComposeStore } from "../stores/compose";

/** The project's transforms (dataflow spec §4.4), each used as `project/<slug>`. */
defineProps<{ transform?: string }>();

const compose = useComposeStore();
onMounted(() => void compose.refresh());
</script>

<template>
  <TransformEditor
    v-if="transform !== undefined"
    :id="transform"
  />
  <section
    v-else
    class="panel"
  >
    <div class="row list-head">
      <h2>Transforms</h2>
      <span class="spacer" />
      <a
        class="button"
        :href="hrefOf({ tab: 'transforms', transform: 'new' })"
      >New transform</a>
    </div>
    <p class="muted">
      A transform is a small reducer, like the built-in <code>toggle</code> and <code>counter</code>, that helpers and
      variables use by name. The core runs it in its sandbox.
    </p>
    <p
      v-if="compose.error"
      class="error"
    >
      {{ compose.error }}
    </p>
    <p
      v-else-if="compose.loaded && compose.transforms.length === 0"
      class="muted"
    >
      No transforms yet.
    </p>
    <table
      v-else
      data-testid="transforms"
    >
      <thead>
        <tr>
          <th>Name</th>
          <th>Used as</th>
        </tr>
      </thead>
      <tbody>
        <tr
          v-for="t in compose.transforms"
          :key="t.id"
        >
          <td>
            <a :href="hrefOf({ tab: 'transforms', transform: t.id })">{{ t.name }}</a>
          </td>
          <td class="mono">
            project/{{ t.slug }}
          </td>
        </tr>
      </tbody>
    </table>
  </section>
</template>

<style scoped>
.list-head {
  margin-bottom: 0.75rem;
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
</style>
