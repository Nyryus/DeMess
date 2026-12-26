<script lang="ts">
  import AlbumPicker from "./AlbumPicker.svelte";
  import { api, type Sort } from "./api";
  import { albumTitle, count, fmtNum, fmtRange } from "./format";
  import ConvertDialog from "./ConvertDialog.svelte";
  import Folders from "./Folders.svelte";
  import Grid from "./Grid.svelte";
  import { IconAddFolder, IconAlbumOpen, IconAscending, IconConvert, IconDescending, IconMove, IconPropose, IconRefresh, IconRename, IconSize, IconTrash, IconUnmess, IconX } from "./icons";
  import { store } from "./store.svelte";
  import UnmessDialog from "./UnmessDialog.svelte";
  import Viewer from "./Viewer.svelte";

  let { add }: { add: (kind: "files" | "folder") => void } = $props();

  let selected = $state.raw(new Set<number>());
  let viewing = $state<number | null>(null);
  let side = $state(Number(localStorage.getItem("side")) || 168);
  let dialog = $state<"move" | "rename" | "convert" | "unmess" | null>(null);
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

  /** Dopo un'eliminazione al posto della foto c'è la successiva, o l'ultima rimasta. */
  const shown = $derived(viewing === null ? -1 : Math.min(viewing, store.sorted.length - 1));
  $effect(() => {
    if (!store.sorted.length) viewing = null;
  });
  function trash() {
    if (selected.size && !store.task) store.trash([...selected]);
  }

  const info = $derived(store.albums.find((a) => a.path === store.album));
  const title = $derived(store.album === null ? "Tutte le foto" : store.album ? albumTitle(store.album) : store.rootName);
  const chosen = $derived(selected.size ? [...selected] : store.photos.map((p) => p.id));

  const unmessable = $derived(store.photos.filter((p) => p.meta.kind === "photo" && (!selected.size || selected.has(p.id))));
  const propose = () => store.analyze(() => api.analyzeLibrary(chosen));

  async function move(ids: number[], album: string) {
    await store.move(ids, album);
    // La selezione ha fatto il suo lavoro, a meno che si sia trascinata un'altra foto.
    if (ids.some((id) => selected.has(id))) selected = new Set();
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
  function open(i: number) {
    if (store.viewer.mode === "internal") viewing = i;
    else store.openExternal(store.sorted[i]);
  }
  const orders: Record<Sort["by"], [string, string, string]> = {
    date: ["Data", "Dalla più vecchia", "Dalla più recente"],
    name: ["Nome", "Dalla A alla Z", "Dalla Z alla A"],
    size: ["Dimensione", "Dalla più piccola", "Dalla più grande"],
  };
  const order = $derived(orders[store.sort.by][store.sort.desc ? 2 : 1]);
  function key(e: KeyboardEvent) {
    if (viewing !== null || dialog || (e.target as HTMLInputElement).type === "text") return;
    if ((e.ctrlKey || e.metaKey) && e.key === "a") {
      selected = new Set(store.photos.map((p) => p.id));
      e.preventDefault();
    } else if (e.key === "Escape") selected = new Set();
    else if (e.key === "Delete" && !e.repeat) trash();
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
        <button class="primary" onclick={() => { target = ""; dialog = "move"; }} disabled={!!store.task} title="Puoi anche trascinare le foto su un album"><IconMove />Sposta in un album</button>
        <button onclick={propose} disabled={!!store.task}><IconPropose />Proponi dove metterle</button>
        <button onclick={() => (dialog = "unmess")} disabled={!!store.task || unmessable.length < 2} title="Trova copie e foto simili e scegli quali tenere"><IconUnmess />DeMess</button>
        <button onclick={() => (dialog = "convert")} disabled={!!store.task || !store.photos.length} title="Passa a JPEG XL per risparmiare spazio, o torna a JPG"><IconConvert />Converti</button>
        <button onclick={trash} disabled={!!store.task} title="Sposta nel Cestino di Windows (Canc)"><IconTrash />Elimina</button>
        <button class="plain" onclick={() => (selected = new Set())} title="Deseleziona (Esc)" aria-label="Deseleziona"><IconX /><span class="wide">Deseleziona</span></button>
      </div>
    {:else}
      <div class="title">
        <h1 class="clip" title={store.album ?? ""}>{title}</h1>
        <p class="dim">
          {store.subfolders.length ? `${count(store.subfolders.length, "cartella", "cartelle")}, ` : ""}{store.album === "" && store.photos.length ? `${fmtNum(store.photos.length)} da ordinare` : count(store.photos.length, "elemento", "elementi")}{info?.from ? `, ${fmtRange(info.from, info.to)}` : ""}
        </p>
      </div>
      <div class="tools">
        {#if store.album === "" && store.photos.length}
          <button class="primary" onclick={propose} disabled={!!store.task}><IconPropose />Proponi dove metterle</button>
        {:else if store.album}
          <button onclick={propose} disabled={!!store.task || !store.photos.length}><IconPropose />Proponi dove metterle</button>
          <button onclick={() => { target = store.album!; dialog = "rename"; }} disabled={!!store.task} title="Rinomina album" aria-label="Rinomina"><IconRename /><span class="wide">Rinomina</span></button>
          <button onclick={() => api.reveal(store.album!).catch((e) => store.notify(String(e), { error: true }))} title="Mostra in Esplora file" aria-label="Esplora file"><IconAlbumOpen /><span class="wide">Esplora file</span></button>
        {/if}
        <button onclick={() => (dialog = "unmess")} disabled={!!store.task || unmessable.length < 2} title="Trova copie e foto simili e scegli quali tenere"><IconUnmess />DeMess</button>
        <button onclick={() => (dialog = "convert")} disabled={!!store.task || !store.photos.length} title="Passa a JPEG XL per risparmiare spazio, o torna a JPG"><IconConvert />Converti</button>
        <button onclick={() => store.scan()} disabled={!!store.task} title="Rileggi la cartella (F5)" aria-label="Aggiorna"><IconRefresh /><span class="wide">Aggiorna</span></button>
        <div class="sort">
          <select aria-label="Ordina per" title="Ordina per" value={store.sort.by} onchange={(e) => store.setSort({ ...store.sort, by: e.currentTarget.value as Sort["by"] })}>
            {#each Object.entries(orders) as [by, [name]] (by)}<option value={by}>{name}</option>{/each}
          </select>
          <button aria-label={`${order}. Inverti l'ordine`} title={`${order}. Clic per invertire`} onclick={() => store.setSort({ ...store.sort, desc: !store.sort.desc })}>
            {#if store.sort.desc}<IconDescending />{:else}<IconAscending />{/if}
          </button>
        </div>
        <label class="size" title="Dimensione delle miniature">
          <IconSize />
          <input type="range" min="96" max="320" step="8" bind:value={side} aria-label="Dimensione delle miniature" />
        </label>
      </div>
    {/if}
  </header>
  <div class="body">
    {#if store.photos.length || store.subfolders.length}
      {#snippet folders()}<Folders folders={store.subfolders} />{/snippet}
      {#key `${store.album}/${store.sort.by}/${store.sort.desc}`}
        <Grid bind:this={grid} lead={store.subfolders.length ? folders : undefined} photos={store.sorted} grouped={store.sort.by === "date"} {side} {selected} onselect={(s) => (selected = s)} onopen={open} ondrop={store.task ? undefined : (photos, album) => move(photos.map((p) => p.id), album)} />
      {/key}
    {:else if !store.task}
      <div class="empty">
        <p>Qui non ci sono ancora foto.</p>
        <p class="dim">Trascinale in questa finestra, oppure scegli una cartella: DeMess ti propone in quali album metterle.</p>
        <button class="primary" onclick={() => add("folder")}><IconAddFolder />Aggiungi cartella</button>
      </div>
    {/if}
  </div>
</section>

{#if store.sorted[shown]}
  <Viewer
    photos={store.sorted}
    bind:index={() => shown, (i) => (viewing = i)}
    ondelete={(p) => store.trash([p.id])}
    onclose={() => { const v = shown; viewing = null; grid?.scrollTo(v); }}
  />
{/if}

{#if dialog === "unmess"}
  <UnmessDialog photos={unmessable.length} onclose={() => (dialog = null)} onstart={(o) => store.runUnmess(o, unmessable.map((p) => p.id))} />
{:else if dialog === "convert"}
  <ConvertDialog photos={selected.size ? store.photos.filter((p) => selected.has(p.id)) : store.photos} onclose={() => (dialog = null)} />
{:else if dialog}
  <dialog {@attach modal} onclose={() => (dialog = null)}>
    <form method="dialog" onsubmit={(e) => { e.preventDefault(); if (dialog === "move") { dialog = null; move([...selected], target); } else rename(); }}>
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
        <button class="primary" disabled={!target.trim()}>{#if dialog === "move"}<IconMove />Sposta{:else}<IconRename />Rinomina{/if}</button>
      </div>
    </form>
  </dialog>
{/if}

<style>
  section { height: 100%; container-type: inline-size; display: grid; grid-template-rows: auto minmax(0, 1fr); }
  header { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px 16px; padding: 12px 20px; min-height: 68px; border-bottom: 1px solid var(--line); }
  .title { flex: 1 1 180px; min-width: 0; }
  .tools { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .sort { display: flex; }
  .sort select { border-radius: var(--radius) 0 0 var(--radius); }
  .sort button { border-radius: 0 var(--radius) var(--radius) 0; border-left: 0; padding: 6px 9px; }
  .size { display: flex; align-items: center; gap: 6px; color: var(--dim); }
  .tools input { width: 96px; accent-color: var(--accent); }
  /* Dove non c'è posto restano le icone, con il nome nel suggerimento. */
  @container (max-width: 1110px) {
    .wide { display: none; }
  }
  @container (max-width: 700px) {
    .tools input { width: 56px; }
  }
  .end { justify-content: flex-end; margin-top: 6px; }
  .empty { padding: 48px 20px; display: grid; justify-items: start; gap: 10px; max-width: 520px; }
  dialog { width: min(460px, 90vw); overflow: visible; border: 1px solid var(--line); border-radius: 10px; background: var(--panel); color: var(--ink); padding: 20px; }
  dialog::backdrop { background: #0009; }
  form { display: grid; gap: 14px; }
</style>
