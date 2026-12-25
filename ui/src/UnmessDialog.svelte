<script module lang="ts">
  import { albumTitle, count } from "./format";

  export const minutes = [1, 5, 10, 30, 60, 180];
  export const fmtWindow = (m: number) => (m < 60 ? count(m, "minuto", "minuti") : count(m / 60, "ora", "ore"));
  export const levels = {
    strict: ["Solo quasi identiche", "Stessa inquadratura e stesso soggetto, come in una raffica."],
    normal: ["Normale", "Quasi la stessa inquadratura, anche se qualcuno si è mosso."],
    wide: ["Anche altre inquadrature", "Stesso posto visto da più lontano o da un altro lato."],
  } as const;
</script>

<script lang="ts">
  import type { UnmessOptions } from "./api";
  import { IconUnmess } from "./icons";
  import { store } from "./store.svelte";

  let { photos, onclose, onstart }: { photos: number; onclose: () => void; onstart: (o: UnmessOptions) => void } = $props();

  let options = $state<UnmessOptions>({ ...store.unmessOptions });
  // Sempre attiva all'apertura: le scelte si perdono solo togliendola apposta ogni volta.
  let remember = $state(true);

  /** Le foto in cui si cerca: solo le loro scelte si possono dimenticare. */
  const scope = $derived.by(() => {
    if (photos < store.photos.filter((p) => p.meta.kind === "photo").length) return `solo su ${photos === 1 ? "questa foto" : `queste ${count(photos, "foto", "foto")}`}`;
    return store.album === null ? "in tutti gli album, perché stai cercando in tutte le foto" : `solo in «${albumTitle(store.album)}»`;
  });

  function modal(node: HTMLDialogElement) {
    node.showModal();
  }
</script>

<dialog {@attach modal} {onclose}>
  <form method="dialog" onsubmit={(e) => { e.preventDefault(); onclose(); onstart({ ...options, remember }); }}>
    <h1>Cerca tra {count(photos, "foto", "foto")}</h1>
    <fieldset>
      <legend>Quanto devono somigliarsi</legend>
      {#each Object.entries(levels) as [id, [name, how]] (id)}
        <label><input type="radio" name="level" value={id} bind:group={options.level} /><span>{name}<small>{how}</small></span></label>
      {/each}
    </fieldset>
    <label class="line">Scattate entro
      <select bind:value={options.minutes}>
        {#each minutes as m (m)}<option value={m}>{fmtWindow(m)}</option>{/each}
      </select>
    </label>
    <label>
      <input type="checkbox" bind:checked={options.undated} />
      <span>Confronta anche le foto senza data<small>Con le altre senza data dello stesso album. Può essere lento.</small></span>
    </label>
    <label>
      <input type="checkbox" bind:checked={options.retouch} />
      <span>Proponi versioni ritoccate<small>Raddrizza le foto storte e ritaglia attorno alle persone. Scegli tu se aggiungerle, gli originali non cambiano.</small></span>
    </label>
    <label>
      <input type="checkbox" bind:checked={remember} />
      <span>
        Considera scelte precedenti
        {#if remember}
          <small>Non rivedi i gruppi che avevi tenuto interi. Negli altri ritrovi le scelte già fatte.</small>
        {:else}
          <small class="warn">Avviando la ricerca DeMess dimentica le scelte fatte {scope}. Le foto non si toccano.</small>
        {/if}
      </span>
    </label>
    <div class="end">
      <button type="button" onclick={onclose}>Annulla</button>
      <button class="primary" disabled={!!store.task}><IconUnmess />Cerca</button>
    </div>
  </form>
</dialog>

<style>
  dialog { width: min(480px, 92vw); max-height: 92vh; overflow: auto; border: 1px solid var(--line); border-radius: 10px; background: var(--panel); color: var(--ink); padding: 20px; }
  dialog::backdrop { background: #0009; }
  form { display: grid; gap: 16px; }
  fieldset { border: 0; margin: 0; padding: 0; display: grid; gap: 8px; }
  legend { padding: 0; margin-bottom: 8px; font-weight: 600; }
  label { display: flex; gap: 10px; align-items: baseline; }
  .line { align-items: center; }
  small { display: block; color: var(--dim); font-size: 13px; }
  .warn { color: var(--bad); }
  input { accent-color: var(--accent); }
  .end { display: flex; justify-content: flex-end; gap: 8px; margin-top: 4px; }
</style>
