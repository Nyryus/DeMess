<script lang="ts">
  import { store } from "./store.svelte";
  let { openFolder }: { openFolder: () => void } = $props();
</script>

<div class="welcome">
  <div>
    <img src="/icon.svg" alt="" width="72" height="72" />
    <h1>Apri la cartella delle tue foto</h1>
    <p class="dim">
      Ogni sottocartella diventa un album, così com'è. DeMess legge soltanto: nomi e struttura cambiano solo quando lo
      chiedi tu.
    </p>
    <button class="primary" onclick={openFolder} disabled={!!store.task}>Scegli cartella</button>
    {#if store.recent.length}
      <h2>Aperte di recente</h2>
      <ul>
        {#each store.recent as r (r)}
          <li><button class="plain clip" title={r} onclick={() => store.open(r)} disabled={!!store.task}>{r}</button></li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

<style>
  .welcome { height: 100%; display: grid; place-items: center; padding: 32px; }
  .welcome > div { width: min(440px, 100%); display: grid; justify-items: start; gap: 14px; }
  h2 { font-size: 14px; font-weight: 600; margin-top: 18px; }
  ul { list-style: none; margin: -8px 0 0 -12px; padding: 0; width: 100%; }
  li button { width: 100%; text-align: left; }
</style>
