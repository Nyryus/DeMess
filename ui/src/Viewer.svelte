<script lang="ts">
  import type { Snippet } from "svelte";
  import { api, photoUrl, type Viewable } from "./api";
  import { fmtDay, fmtSize, fmtTime } from "./format";
  import { IconAlbum, IconAlbumOpen, IconCamera, IconDate, IconExternal, IconFile, IconNext, IconPlace, IconPrevious, IconTag, IconTrash, IconX } from "./icons";
  import Status from "./Status.svelte";
  import { store } from "./store.svelte";

  let {
    photos,
    index = $bindable(),
    onclose,
    ondelete,
    place,
  }: {
    photos: Viewable[];
    index: number;
    onclose: () => void;
    /** Sposta nel Cestino la foto mostrata: al suo posto compare la successiva. */
    ondelete?: (p: Viewable) => void;
    /** Al posto dell'album, quando è ancora da scegliere. */
    place?: Snippet<[Viewable]>;
  } = $props();

  const p = $derived(photos[index]);
  const url = (q: Viewable) => photoUrl("preview", q.origin ?? "lib", q.id, q.hash);
  let failed = $state("");
  /** Le foto vicine si preparano solo quando quella mostrata è a fuoco, per non rallentarla. */
  let loaded = $state("");
  function ready(e: Event) {
    // Scorrendo in fretta possono arrivare in ritardo gli avvisi delle foto già passate.
    const src = (e.currentTarget as HTMLElement).getAttribute("src");
    if (src === url(p)) loaded = src;
  }
  let dialog: HTMLDialogElement;
  $effect(() => dialog.showModal());

  const sources: Record<string, string> = {
    exif: "dai dati della foto",
    video: "dai dati del video",
    takeout: "da Google Takeout",
    file_name: "dal nome del file",
    file_time: "data del file, può essere sbagliata",
  };
  const go = (d: number) => (index = Math.max(0, Math.min(photos.length - 1, index + d)));
  /** Le frecce tornano a scorrere le foto dopo aver scritto in un campo. */
  export const focus = () => dialog.focus();
  function key(e: KeyboardEvent) {
    if ((e.target as HTMLElement).tagName === "INPUT") return;
    const step: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1, PageDown: 1, PageUp: -1, Home: -1e9, End: 1e9 };
    if (step[e.key]) {
      go(step[e.key]);
      e.preventDefault();
    } else if (e.key === "Delete" && !e.repeat) remove();
  }
  function remove() {
    if (!store.task) ondelete?.(p);
  }
</script>

<dialog bind:this={dialog} tabindex="-1" {onclose} onkeydown={key} aria-label={p.name}>
  <div class="stage">
    {#if p.meta.cloud_only || failed === p.hash}
      <p class="dim">Anteprima non disponibile. {p.meta.kind === "video" ? "Il video si apre con il programma di Windows." : ""}</p>
    {:else}
      <!-- La miniatura, già pronta, riempie l'attesa dell'anteprima. -->
      <div class="frame" style:background-image={`url("${photoUrl("thumb", p.origin ?? "lib", p.id, p.hash)}")`}>
        {#key `${p.origin}/${p.id}`}<img src={url(p)} alt={p.name} onload={ready} onerror={() => (failed = p.hash)} />{/key}
      </div>
    {/if}
    {#each [index + 1, index - 1] as n (n)}
      {#if loaded === url(p) && photos[n] && !photos[n].meta.cloud_only}<link rel="preload" as="image" href={url(photos[n])} />{/if}
    {/each}
    <button class="nav prev" aria-label="Precedente" disabled={index === 0} onclick={() => go(-1)}><IconPrevious /></button>
    <button class="nav next" aria-label="Successiva" disabled={index === photos.length - 1} onclick={() => go(1)}><IconNext /></button>
  </div>
  <aside>
    <div class="bar">
      <span class="dim num">{index + 1} di {photos.length}</span>
      <button class="plain" onclick={() => dialog.close()}><IconX />Chiudi</button>
    </div>
    <h2>{p.name}</h2>
    {@render place?.(p)}
    <dl>
      <dt><IconDate />Data</dt>
      <dd>
        {#if p.meta.taken != null}
          {fmtDay(p.meta.taken)}{p.meta.exact_time ? `, ${fmtTime(p.meta.taken)}` : ""}
          <span class="dim">{sources[p.meta.date_source ?? ""] ?? ""}</span>
          {#if p.meta.conflicting_date != null}
            <span class="warn">Il nome del file dice {fmtDay(p.meta.conflicting_date)}</span>
          {/if}
        {:else}Sconosciuta{/if}
      </dd>
      {#if p.meta.lat != null && p.meta.lon != null}
        <dt><IconPlace />Luogo</dt>
        <dd>{p.meta.place ?? ""}<span class="dim num">{p.meta.lat.toFixed(4)}, {p.meta.lon.toFixed(4)}</span></dd>
      {/if}
      {#if p.meta.camera}<dt><IconCamera />Scattata con</dt><dd>{p.meta.camera}</dd>{/if}
      <dt><IconFile />File</dt>
      <dd>{p.meta.width ? `${p.meta.width} × ${p.meta.height}, ` : ""}{fmtSize(p.size)}</dd>
      {#if p.meta.keywords.length}<dt><IconTag />Parole chiave</dt><dd>{p.meta.keywords.join(", ")}</dd>{/if}
      {#if !place}
        <dt><IconAlbum />Album</dt>
        <dd>{p.album || "Da ordinare"}</dd>
      {/if}
    </dl>
    <button onclick={() => store.openExternal(p)}><IconExternal />Apri con {store.externalName}</button>
    <button onclick={() => api.revealPhoto(p.origin ?? "lib", p.id).catch((e) => store.notify(String(e), { error: true }))}><IconAlbumOpen />Mostra in Esplora file</button>
    {#if ondelete}
      <button onclick={remove} disabled={!!store.task} title="Sposta nel Cestino di Windows (Canc)"><IconTrash />Elimina</button>
    {/if}
  </aside>
  <!-- La finestra copre gli avvisi dell'app: qui servono per annullare. -->
  <Status left />
</dialog>

<style>
  dialog { width: 100vw; height: 100vh; max-width: none; max-height: none; margin: 0; padding: 0; border: 0; background: var(--bg); color: var(--ink); }
  dialog:focus { outline: none; }
  dialog[open] { display: grid; grid-template-columns: minmax(0, 1fr) 290px; }
  .stage { position: relative; background: #0c0e0d; display: grid; place-items: center; min-height: 0; height: 100vh; }
  .frame { width: 100%; height: 100%; background: center / contain no-repeat; min-height: 0; }
  img { width: 100%; height: 100%; object-fit: contain; display: block; }
  .nav { position: absolute; top: 50%; translate: 0 -50%; width: 44px; height: 64px; padding: 0; background: #0008; color: #fff; border-color: transparent; }
  .nav > :global(.lucide) { width: 28px; height: 28px; }
  .nav:disabled { opacity: 0; }
  .prev { left: 10px; }
  .next { right: 10px; }
  aside { background: var(--panel); border-left: 1px solid var(--line); padding: 12px 16px; overflow: auto; }
  .bar { display: flex; justify-content: space-between; align-items: center; }
  h2 { font-size: 15px; margin: 14px 0; overflow-wrap: anywhere; }
  dl { margin: 0 0 20px; }
  dt { color: var(--dim); font-size: 13px; display: flex; align-items: center; gap: 7px; }
  dd { margin: 0 0 12px 23px; overflow-wrap: anywhere; }
  dd span { display: block; font-size: 13px; }
  aside > button { width: 100%; margin-bottom: 8px; }
  .warn { color: var(--bad); }
</style>
