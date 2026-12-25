<script lang="ts">
  import { drag } from "./drag.svelte";
  import { albumTitle, count, fmtNum } from "./format";
  import { IconMove } from "./icons";
  import Thumb from "./Thumb.svelte";

  const n = $derived(drag.photos.length);
  const p = $derived(drag.lead);
  /** Vicino al bordo destro la scritta passa dall'altro lato del puntatore. */
  let wide = $state(0);
  const flip = $derived(drag.x + 390 > wide);
</script>

<svelte:window bind:innerWidth={wide} />

{#if p}
  <div class={["ghost", { flip }]} style:transform={`translate(${drag.x + (flip ? -8 : 14)}px, ${drag.y + 10}px)${flip ? " translateX(-100%)" : ""}`}>
    <div class={["pic", { many: n > 1 }]}>
      <Thumb origin="lib" id={p.id} hash={p.hash} name={p.name} meta={p.meta} />
      {#if n > 1}<span class="n num">{fmtNum(n)}</span>{/if}
    </div>
    <span class={["label", { ready: drag.target !== null }]} role="status">
      {#if drag.target !== null}
        <IconMove /><span class="clip">Sposta in «{albumTitle(drag.target)}»</span>
      {:else if drag.over !== null}
        {n === 1 ? "È già in questo album" : "Sono già in questo album"}
      {:else}
        {count(n, "elemento", "elementi")}: scegli un album a sinistra
      {/if}
    </span>
  </div>
{/if}

<style>
  .ghost { position: fixed; left: 0; top: 0; z-index: 60; pointer-events: none; display: flex; align-items: end; gap: 8px; }
  .flip { flex-direction: row-reverse; gap: 14px; }
  .pic { position: relative; flex: none; width: 72px; height: 72px; border-radius: 4px; background: var(--panel); box-shadow: 0 6px 20px #0008; }
  .pic > :global(img) { border-radius: 4px; }
  .many { box-shadow: 4px 4px 0 -1px var(--raised), 4px 4px 0 0 var(--dim), 0 6px 20px #0008; }
  .n { position: absolute; right: -8px; top: -8px; min-width: 24px; padding: 2px 7px; border-radius: 12px; text-align: center; font-size: 13px; font-weight: 600; background: var(--accent); color: var(--on-accent); }
  .label { display: flex; align-items: center; gap: 6px; max-width: 280px; padding: 4px 10px; border-radius: var(--radius); font-size: 13px; background: var(--raised); border: 1px solid var(--line); box-shadow: 0 4px 14px #0006; white-space: nowrap; }
  .ready { background: var(--accent); border-color: var(--accent); color: var(--on-accent); font-weight: 600; }
</style>
