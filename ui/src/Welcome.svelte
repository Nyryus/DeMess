<script lang="ts">
  import { IconAlbum, IconAlbumOpen } from "./icons";
  import { store } from "./store.svelte";
  import UpdateNotice from "./UpdateNotice.svelte";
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
    <button class="primary" onclick={openFolder} disabled={!!store.task}><IconAlbumOpen />Scegli cartella</button>
    {#if store.recent.length}
      <h2>Aperte di recente</h2>
      <ul>
        {#each store.recent as r (r)}
          <li><button class="plain" title={r} onclick={() => store.open(r)} disabled={!!store.task}><IconAlbum /><span class="clip">{r}</span></button></li>
        {/each}
      </ul>
    {/if}
    <UpdateNotice />
  </div>
</div>

<style>
  .welcome { height: 100%; display: grid; place-items: center; padding: 32px; }
  .welcome > div { width: min(440px, 100%); display: grid; justify-items: start; gap: 14px; }
  h2 { font-size: 14px; font-weight: 600; margin-top: 18px; }
  ul { list-style: none; margin: -8px 0 0 -12px; padding: 0; width: 100%; }
  li button { width: 100%; justify-content: flex-start; }
</style>
