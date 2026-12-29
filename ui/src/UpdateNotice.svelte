<script lang="ts">
  import { IconUpdate } from "./icons";
  import { store } from "./store.svelte";

  /** Non si aggiorna a metà di una proposta o di un confronto: si perderebbero. */
  let { locked = false }: { locked?: boolean } = $props();
</script>

{#if store.update}
  <div class="notice" role="status">
    <span>È uscita la versione {store.update}</span>
    <button class="primary" disabled={!!store.task || locked} title="DeMess si chiude, si aggiorna e si riapre" onclick={() => store.installUpdate()}>
      <IconUpdate />Aggiorna
    </button>
  </div>
{/if}

<style>
  .notice { display: flex; align-items: center; justify-content: space-between; gap: 10px; width: 100%; padding: 8px 8px 8px 12px; background: var(--raised); border: 1px solid var(--line); border-radius: var(--radius); }
</style>
