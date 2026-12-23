<script lang="ts">
  import { api, type HistoryEntry } from "./api";
  import { fmtMoment } from "./format";
  import { IconUndo } from "./icons";
  import { store } from "./store.svelte";

  let entries = $state.raw<HistoryEntry[] | null>(null);
  const load = async () => (entries = await api.history());
  load();
  async function undo(id: number) {
    await store.undo(id);
    await load();
  }
</script>

<section>
  <h1>Cronologia</h1>
  <p class="dim">Tutto quello che DeMess ha cambiato in questa cartella. Annullare riporta i file dov'erano.</p>
  {#if entries?.length === 0}
    <p class="empty">Ancora nessuna modifica: finora DeMess ha solo letto.</p>
  {:else if entries}
    <ul>
      {#each entries as e (e.id)}
        <li class={{ undone: e.undone }}>
          <div>
            <div>{e.label}</div>
            <div class="dim">{fmtMoment(e.at)}</div>
          </div>
          {#if e.undone}
            <span class="dim">Annullata</span>
          {:else}
            <button onclick={() => undo(e.id)} disabled={!!store.task}><IconUndo />Annulla</button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  section { height: 100%; overflow: auto; padding: 20px 24px; display: grid; align-content: start; gap: 6px; }
  ul { list-style: none; margin: 14px 0 0; padding: 0; max-width: 760px; }
  li { display: flex; justify-content: space-between; align-items: center; gap: 16px; padding: 12px 0; border-top: 1px solid var(--line); overflow-wrap: anywhere; }
  .undone > div > div:first-child { text-decoration: line-through; color: var(--dim); }
  .empty { margin-top: 24px; }
</style>
