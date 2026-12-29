<script lang="ts">
  import { api } from "./api";
  import { fmtNum, fmtSize } from "./format";
  import { IconDone, IconStop, IconUndo, IconWarning, IconX } from "./icons";
  import { store } from "./store.svelte";

  /** A sinistra quando a destra ci sono altri comandi. */
  let { left = false }: { left?: boolean } = $props();

  const phases: Record<string, string> = {
    walk: "Cerco le foto",
    read: "Leggo date e luoghi",
    duplicates: "Controllo le copie",
    prints: "Imparo a riconoscere le tue foto",
    twins: "Cerco le foto già presenti",
    group: "Preparo le proposte",
    copy: "Copio e verifico",
    move: "Sposto",
    compare: "Confronto le foto",
    quality: "Cerco la più riuscita",
    retouch: "Salvo le foto ritoccate",
    trash: "Sposto nel Cestino",
    convert: "Converto e verifico",
    undo: "Annullo",
    download: "Scarico la nuova versione",
  };
  const p = $derived(store.progress);
  const amount = $derived(p?.phase === "download" ? fmtSize : fmtNum);
  let stopping = $state(false);
  $effect(() => {
    if (!store.task) stopping = false;
  });
</script>

<div class={["stack", { left, raised: store.view === "plan" || store.view === "unmess" }]} aria-live="polite">
  {#if store.toast}
    <div class={["card", { error: store.toast.error }]}>
      <div class="line">
        {#if store.toast.error}<IconWarning />{:else}<IconDone />{/if}
        <span class="text">{store.toast.text}</span>
        {#if store.toast.undo != null}
          <button class="link" onclick={() => { const b = store.toast!.undo!; store.toast = null; store.undo(b); }}><IconUndo />Annulla</button>
        {/if}
        <button class="plain" aria-label="Chiudi" onclick={() => (store.toast = null)}><IconX /></button>
      </div>
      {#if store.toast.details?.length}
        <details>
          <summary>Dettagli</summary>
          <ul>{#each store.toast.details.slice(0, 200) as d}<li>{d}</li>{/each}</ul>
        </details>
      {/if}
    </div>
  {/if}
  {#if store.task}
    <div class="card" role="status">
      <div class="line">
        <span class="text">{p ? (phases[p.phase] ?? store.task) : store.task}</span>
        {#if p && (p.total || p.done)}
          <span class="num dim">{amount(p.done)}{p.total ? ` di ${amount(p.total)}` : ""}</span>
        {/if}
        <button class="plain" disabled={stopping} onclick={() => { stopping = true; api.cancel(); }}>
          <IconStop />{stopping ? "Mi fermo" : "Interrompi"}
        </button>
      </div>
      <progress max={p?.total || 1} value={p?.total ? p.done : undefined}></progress>
    </div>
  {:else if store.thumbs}
    <div class="mini dim num">Miniature: {fmtNum(store.thumbs.done)} di {fmtNum(store.thumbs.total)}</div>
  {/if}
</div>

<style>
  .stack { position: fixed; right: 16px; bottom: 16px; width: min(420px, calc(100vw - 32px)); display: grid; gap: 8px; z-index: 40; justify-items: end; pointer-events: none; }
  .left { right: auto; left: 16px; justify-items: start; }
  /* Sopra la barra di conferma, mai sul suo pulsante. */
  .raised { bottom: 76px; }
  .card { pointer-events: auto; width: 100%; background: var(--raised); border: 1px solid var(--line); border-radius: 8px; padding: 10px 8px 10px 14px; box-shadow: 0 8px 28px #0006; }
  .error { border-color: var(--bad); }
  .line { display: flex; align-items: center; gap: 12px; }
  .line > :global(.lucide) { color: var(--ok); }
  .error .line > :global(.lucide) { color: var(--bad); }
  .text { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  progress { width: calc(100% - 6px); height: 4px; accent-color: var(--accent); margin-top: 8px; }
  details { margin-top: 4px; }
  ul { margin: 6px 0 0; padding-left: 18px; max-height: 180px; overflow: auto; overflow-wrap: anywhere; font-size: 13px; }
  .mini { background: var(--panel); border: 1px solid var(--line); border-radius: 6px; padding: 4px 10px; font-size: 13px; }
</style>
