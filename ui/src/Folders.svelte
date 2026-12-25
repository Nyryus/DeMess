<script lang="ts">
  import { drag } from "./drag.svelte";
  import { count } from "./format";
  import { IconAlbum } from "./icons";
  import type { Subfolder } from "./store.svelte";
  import { store } from "./store.svelte";
  import Thumb from "./Thumb.svelte";

  /** Le cartelle contenute in quella aperta. Si aprono con un clic e ricevono foto e altre cartelle. */
  let { folders }: { folders: Subfolder[] } = $props();

  const inside = (f: Subfolder) =>
    [f.folders && count(f.folders, "cartella", "cartelle"), f.items && count(f.items, "elemento", "elementi")].filter(Boolean).join(", ") || "Vuota";
</script>

<ul aria-label="Cartelle">
  {#each folders as f (f.path)}
    <li>
      <button
        class={["folder", { target: drag.target === f.path, taken: drag.folder === f.path }]}
        data-album={f.path}
        title={f.path}
        onpointerdown={(e) => { if (!store.task) drag.pressFolder(e, f.path, (into) => store.moveAlbum(f.path, into)); }}
        onclick={() => store.select(f.path)}
      >
        <span class="cover">
          {#if f.cover}
            {#key f.cover.hash}<Thumb origin="lib" id={f.cover.id} hash={f.cover.hash} name={f.cover.name} meta={f.cover.meta} />{/key}
          {:else}
            <IconAlbum />
          {/if}
        </span>
        <span class="text">
          <span class="name"><IconAlbum /><span class="clip">{f.name}</span></span>
          <span class="dim num clip">{inside(f)}</span>
        </span>
      </button>
    </li>
  {/each}
</ul>

<style>
  ul { list-style: none; margin: 0; padding: 16px 20px 4px; display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 8px; }
  li { min-width: 0; }
  .folder { display: flex; align-items: center; gap: 12px; width: 100%; padding: 6px; text-align: left; background: var(--panel); }
  .cover { position: relative; flex: none; width: 56px; height: 56px; border-radius: 4px; overflow: hidden; display: grid; place-items: center; background: var(--raised); color: var(--dim); }
  .cover > :global(.lucide) { width: 24px; height: 24px; }
  .text { display: grid; min-width: 0; }
  .name { display: flex; align-items: center; gap: 6px; font-weight: 600; min-width: 0; }
  .name > :global(.lucide) { color: var(--dim); }
  .text > .dim { font-size: 13px; }
  .taken { opacity: 0.4; }
  .target { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 30%, var(--panel)); box-shadow: inset 0 0 0 1px var(--accent); }
</style>
