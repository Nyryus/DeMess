<script lang="ts">
  import AlbumPicker from "./AlbumPicker.svelte";
  import { api, type ApplyReport } from "./api";
  import { albumTitle, count, fmtRange } from "./format";
  import Grid from "./Grid.svelte";
  import { store } from "./store.svelte";
  import Viewer from "./Viewer.svelte";

  let { add }: { add: (kind: "files" | "folder") => void } = $props();

  let selected = $state.raw(new Set<number>());
  let viewing = $state<number | null>(null);
  let side = $state(Number(localStorage.getItem("side")) || 168);
  let dialog = $state<"move" | "rename" | null>(null);
  let target = $state("");
  let grid = $state<Grid>();

  $effect(() => localStorage.setItem("side", String(side)));
  $effect(() => {
    store.album;
    selected = new Set();
    viewing = null;
  });
  // Le foto spostate altrove non restano selezionate.
  $effect(() => {
    const ids = new Set(store.photos.map((p) => p.id));
    if ([...selected].some((id) => !ids.has(id))) selected = new Set([...selected].filter((id) => ids.has(id)));
  });

  const info = $derived(store.albums.find((a) => a.path === store.album));
  const title = $derived(store.album === null ? "Tutte le foto" : albumTitle(store.album));
  const chosen = $derived(selected.size ? [...selected] : store.photos.map((p) => p.id));

  const unmessable = $derived(store.photos.filter((p) => p.meta.kind === "photo" && (!selected.size || selected.has(p.id))));
  const unmess = () => store.runUnmess(unmessable.map((p) => p.id));
  const propose = () => store.analyze(() => api.analyzeLibrary(chosen));

  function report(r: ApplyReport | undefined, album: string) {
    if (!r) return;
    const n = r.moved + r.copied;
    if (r.errors.length) {
      store.notify(`${count(n, "file spostato", "file spostati")}, ${r.errors.length} non riusciti`, { details: r.errors, error: true, undo: r.batch ?? undefined });
    } else if (n) {
      store.notify(`${count(n, "file spostato", "file spostati")} in «${album}»`, { undo: r.batch ?? undefined });
    }
  }
  async function move() {
    const album = target;
    const ids = [...selected];
    dialog = null;
    report(await store.run("Sposto", () => api.move(ids, album)), album);
    selected = new Set();
    await store.refresh();
  }
  async function rename() {
    const from = store.album!;
    const to = target.trim();
    dialog = null;
    const ok = await store.run("Rinomino", () => api.renameAlbum(from, to).then(() => true));
    if (!ok) return;
    store.album = to;
    await store.refresh();
  }
  function key(e: KeyboardEvent) {
    if (viewing !== null || dialog || (e.target as HTMLElement).tagName === "INPUT") return;
    if ((e.ctrlKey || e.metaKey) && e.key === "a") {
      selected = new Set(store.photos.map((p) => p.id));
      e.preventDefault();
    } else if (e.key === "Escape") selected = new Set();
    else if (e.key === "F5") {
      store.scan();
      e.preventDefault();
    }
  }
  function modal(node: HTMLDialogElement) {
    node.showModal();
  }
</script>

<svelte:window onkeydown={key} />

<section>
  <header>
    {#if selected.size}
      <h1 class="num">{count(selected.size, "selezionata", "selezionate")}</h1>
      <div class="tools">
        <button class="primary" onclick={() => { target = ""; dialog = "move"; }} disabled={!!store.task}>Sposta in un album</button>
        <button onclick={propose} disabled={!!store.task}>Proponi dove metterle</button>
        <button onclick={unmess} disabled={!!store.task || unmessable.length < 2} title="Trova copie e foto simili e scegli quali tenere">Unmess</button>
        <button class="plain" onclick={() => (selected = new Set())}>Deseleziona</button>
      </div>
    {:else}
      <div class="title">
        <h1 class="clip" title={store.album ?? ""}>{title}</h1>
        <p class="dim">
          {count(store.photos.length, "elemento", "elementi")}{info?.from ? `, ${fmtRange(info.from, info.to)}` : ""}
        </p>
      </div>
      <div class="tools">
        {#if store.album === "" && store.photos.length}
          <button class="primary" onclick={propose} disabled={!!store.task}>Proponi dove metterle</button>
        {:else if store.album}
          <button onclick={propose} disabled={!!store.task || !store.photos.length}>Proponi dove metterle</button>
          <button onclick={() => { target = store.album!; dialog = "rename"; }} disabled={!!store.task}>Rinomina</button>
          <button onclick={() => api.reveal(store.album!).catch((e) => store.notify(String(e), { error: true }))}>Esplora file</button>
        {/if}
        <button onclick={unmess} disabled={!!store.task || unmessable.length < 2} title="Trova copie e foto simili e scegli quali tenere">Unmess</button>
        <button onclick={() => store.scan()} disabled={!!store.task} title="Rileggi la cartella (F5)">Aggiorna</button>
        <input type="range" min="96" max="320" step="8" bind:value={side} aria-label="Dimensione delle miniature" />
      </div>
    {/if}
  </header>
  <div class="body">
    {#if store.photos.length}
      {#key store.album}
        <Grid bind:this={grid} photos={store.photos} {side} {selected} onselect={(s) => (selected = s)} onopen={(i) => (viewing = i)} />
      {/key}
    {:else if !store.task}
      <div class="empty">
        <p>Qui non ci sono ancora foto.</p>
        <p class="dim">Trascinale in questa finestra, oppure scegli una cartella: DeMess ti propone in quali album metterle.</p>
        <button class="primary" onclick={() => add("folder")}>Aggiungi cartella</button>
      </div>
    {/if}
  </div>
</section>

{#if viewing !== null && store.photos[viewing]}
  <Viewer photos={store.photos} bind:index={viewing} onclose={() => { const v = viewing!; viewing = null; grid?.scrollTo(v); }} />
{/if}

{#if dialog}
  <dialog {@attach modal} onclose={() => (dialog = null)}>
    <form method="dialog" onsubmit={(e) => { e.preventDefault(); if (dialog === "move") move(); else rename(); }}>
      {#if dialog === "move"}
        <h1>Sposta {count(selected.size, "elemento", "elementi")}</h1>
        <AlbumPicker value={target} onpick={(a) => (target = a)} autofocus />
      {:else}
        <h1>Rinomina album</h1>
        <input type="text" bind:value={target} aria-label="Nuovo nome" spellcheck="false" />
        <p class="dim">Rinomina la cartella sul disco. Usa / per metterla dentro un'altra.</p>
      {/if}
      <div class="tools end">
        <button type="button" onclick={() => (dialog = null)}>Lascia così</button>
        <button class="primary" disabled={!target.trim()}>{dialog === "move" ? "Sposta" : "Rinomina"}</button>
      </div>
    </form>
  </dialog>
{/if}

<style>
  section { height: 100%; display: grid; grid-template-rows: auto minmax(0, 1fr); }
  header { display: flex; justify-content: space-between; align-items: center; gap: 16px; padding: 12px 20px; min-height: 68px; border-bottom: 1px solid var(--line); }
  .title { min-width: 0; }
  .tools { display: flex; align-items: center; gap: 8px; flex: none; }
  .tools input { width: 96px; accent-color: var(--accent); }
  .end { justify-content: flex-end; margin-top: 6px; }
  .empty { padding: 48px 20px; display: grid; justify-items: start; gap: 10px; max-width: 520px; }
  dialog { width: min(460px, 90vw); overflow: visible; border: 1px solid var(--line); border-radius: 10px; background: var(--panel); color: var(--ink); padding: 20px; }
  dialog::backdrop { background: #0009; }
  form { display: grid; gap: 14px; }
</style>
