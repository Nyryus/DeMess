<script lang="ts">
  import { tick } from "svelte";
  import type { Album } from "./api";
  import { drag } from "./drag.svelte";
  import { fmtNum, leaf } from "./format";
  import { IconAddFile, IconAddFolder, IconAlbum, IconAlbumOpen, IconAllPhotos, IconHistory, IconInbox, IconSearch, IconSettings, IconTrash, IconTwist } from "./icons";
  import { store } from "./store.svelte";
  import UpdateNotice from "./UpdateNotice.svelte";

  let { openFolder, add }: { openFolder: () => void; add: (kind: "files" | "folder") => void } = $props();

  let filter = $state("");

  const size = (a: Album) => a.photos + a.videos;
  const total = $derived(store.albums.reduce((n, a) => n + size(a), 0));
  const loose = $derived(store.albums.find((a) => a.path === ""));

  /** Righe dell'albero, con anche le cartelle che contengono solo altri album. */
  const rows = $derived.by(() => {
    const byPath = new Map(store.albums.filter((a) => a.path).map((a) => [a.path, a]));
    const parents = new Set<string>();
    for (const p of [...byPath.keys()]) {
      const parts = p.split("/");
      for (let i = 1; i < parts.length; i++) parents.add(parts.slice(0, i).join("/"));
    }
    for (const p of parents) if (!byPath.has(p)) byPath.set(p, { path: p, photos: 0, videos: 0, from: null, to: null, cover: null });
    const q = filter.trim().toLowerCase();
    const cmp = new Intl.Collator("it", { numeric: true }).compare;
    return [...byPath.values()]
      .filter((a) => (q ? a.path.toLowerCase().includes(q) : !hidden(a.path)))
      .sort((a, b) => {
        const x = a.path.split("/");
        const y = b.path.split("/");
        for (let i = 0; i < Math.min(x.length, y.length); i++) {
          const c = cmp(x[i], y[i]);
          if (c) return c;
        }
        return x.length - y.length;
      })
      .map((a) => ({ ...a, count: size(a), depth: q ? 0 : a.path.split("/").length - 1, parent: parents.has(a.path) }));
  });
  function hidden(path: string) {
    const parts = path.split("/");
    return parts.some((_, i) => i > 0 && store.closed[parts.slice(0, i).join("/")]);
  }
  // Fermarsi su un album chiuso con qualcosa in mano lo apre, per arrivare a quelli che contiene.
  $effect(() => {
    const path = drag.over;
    if (path === null || path === drag.folder || !store.closed[path]) return;
    const t = setTimeout(() => (store.closed[path] = false), 700);
    return () => clearTimeout(t);
  });
  const active = (p: string | null) => store.view === "library" && store.album === p;
  const locked = $derived(store.view === "plan" || store.view === "unmess");

  function press(path: string, e: PointerEvent) {
    if (!locked && !store.task) drag.pressFolder(e, path, (into) => store.moveAlbum(path, into));
  }

  /** Menu del tasto destro: su una cartella, oppure nello spazio libero dell'elenco (`path` vuoto). */
  let menu = $state.raw<{ path: string; full: boolean; x: number; y: number } | null>(null);
  /** Cartella in cui crearne una nuova; vuota per la radice. */
  let parent = $state<string | null>(null);
  let name = $state("");
  let tree: HTMLElement;

  function openMenu(e: MouseEvent) {
    e.preventDefault();
    if (locked || store.task) return;
    const path = (e.target as Element).closest<HTMLElement>("[data-album]")?.dataset.album ?? "";
    const row = rows.find((r) => r.path === path);
    menu = { path, full: !!row && (row.count > 0 || row.parent), x: e.clientX, y: e.clientY };
  }
  function popup(node: HTMLElement) {
    const { x, y } = menu!;
    node.showPopover();
    node.style.left = `${Math.max(4, Math.min(x, innerWidth - node.offsetWidth - 4))}px`;
    node.style.top = `${Math.max(4, Math.min(y, innerHeight - node.offsetHeight - 4))}px`;
    node.querySelector("button")?.focus();
  }
  function menuKey(e: KeyboardEvent) {
    // Finché il menu è aperto i tasti sono suoi: Esc non deve anche deselezionare le foto.
    e.stopPropagation();
    if (e.key === "Escape") menu = null;
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const items = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>("button:enabled")];
    const i = items.indexOf(document.activeElement as HTMLElement);
    items[(i + (e.key === "ArrowDown" ? 1 : items.length - 1)) % items.length]?.focus();
  }

  const path = $derived([parent, name.trim().replaceAll("\\", "/")].filter(Boolean).join("/"));
  const taken = $derived(!!name.trim() && store.albums.some((a) => a.path.toLowerCase() === path.toLowerCase()));
  async function create() {
    if (!name.trim() || taken) return;
    const wanted = path;
    parent = null;
    const album = await store.createAlbum(wanted);
    if (!album) return;
    // La cartella nuova deve vedersi, anche se era chiusa quella che la contiene.
    filter = "";
    store.reveal(album);
    await tick();
    tree.querySelector(`[data-album="${CSS.escape(album)}"]`)?.scrollIntoView({ block: "nearest" });
  }
  function modal(node: HTMLDialogElement) {
    node.showModal();
  }
</script>

<nav class={{ dropping: drag.active }}>
  <!-- Con una cartella in mano il nome della libreria la riceve, per portarla fuori da quelle che la contengono. -->
  <button class={["root", { ready: drag.folder !== null, target: drag.target === "" }]} data-album={drag.folder !== null ? "" : undefined} onclick={openFolder} title={`${store.root}\nApri un'altra cartella`} disabled={!!store.task || locked}>
    <IconAlbumOpen /><span class="clip">{store.rootName}</span>
    <span class="dim">Cambia</span>
  </button>
  <div class="add">
    <button class="primary" onclick={() => add("folder")} disabled={!!store.task || locked}><IconAddFolder />Aggiungi cartella</button>
    <button onclick={() => add("files")} disabled={!!store.task || locked} title="Aggiungi singoli file"><IconAddFile />File</button>
  </div>
  <div class="fixed">
    <button class={["row", { active: active("") }]} onclick={() => store.select("")} disabled={locked}>
      <IconInbox /><span>Cartella principale</span>
      {#if loose && size(loose)}<span class="num todo" title="Foto da ordinare, fuori dagli album">{fmtNum(size(loose))}</span>{/if}
    </button>
    <button class={["row", { active: active(null) }]} onclick={() => store.select(null)} disabled={locked}>
      <IconAllPhotos /><span>Tutte le foto</span><span class="num dim">{fmtNum(total)}</span>
    </button>
    <button class={["row", { active: store.view === "history" }]} onclick={() => (store.view = "history")} disabled={locked}>
      <IconHistory /><span>Cronologia</span>
    </button>
    <button class={["row", { active: store.view === "settings" }]} onclick={() => (store.view = "settings")} disabled={locked}>
      <IconSettings /><span>Impostazioni</span>
    </button>
  </div>
  <UpdateNotice {locked} />
  <div class="search">
    <IconSearch />
    <input type="text" placeholder="Cerca un album" aria-label="Cerca un album" bind:value={filter} />
  </div>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="tree" data-albums bind:this={tree} oncontextmenu={openMenu}>
    {#each rows as a (a.path)}
      <div class={["line", { target: drag.target === a.path, taken: drag.folder === a.path }]} data-album={a.path} style:padding-left={`${a.depth * 14}px`}>
        {#if a.parent && !filter}
          <button
            class="plain twist"
            aria-label={store.closed[a.path] ? "Espandi" : "Comprimi"}
            onclick={() => (store.closed[a.path] = !store.closed[a.path])}
          >
            <IconTwist class={store.closed[a.path] ? "shut" : ""} />
          </button>
        {:else}
          <span class="twist"></span>
        {/if}
        <button class={["row", { active: active(a.path) }]} title={a.path} onpointerdown={(e) => press(a.path, e)} onclick={() => store.select(a.path)} disabled={locked}>
          {#if active(a.path)}<IconAlbumOpen />{:else}<IconAlbum />{/if}<span class="clip">{filter ? a.path : leaf(a.path)}</span>
          <span class="num dim">{a.count ? fmtNum(a.count) : ""}</span>
        </button>
      </div>
    {:else}
      <p class="dim none">{filter ? "Nessun album con questo nome" : "Ancora nessun album"}</p>
    {/each}
  </div>
</nav>

{#if menu}
  {#key menu}
    <div class="menu" role="menu" tabindex="-1" popover="auto" {@attach popup} onkeydown={menuKey} oncontextmenu={(e) => e.preventDefault()} ontoggle={(e) => { if (e.newState === "closed") menu = null; }}>
      <button role="menuitem" onclick={() => { name = ""; parent = menu!.path; menu = null; }}>
        <IconAddFolder />{menu.path ? "Crea cartella qui dentro" : "Crea cartella"}
      </button>
      {#if menu.path}
        <button role="menuitem" disabled={menu.full} onclick={() => { store.deleteAlbum(menu!.path); menu = null; }}>
          <IconTrash />Cancella cartella
        </button>
        {#if menu.full}<p class="dim">Si cancella solo una cartella vuota.</p>{/if}
      {/if}
    </div>
  {/key}
{/if}

{#if parent !== null}
  <dialog {@attach modal} onclose={() => (parent = null)}>
    <form method="dialog" onsubmit={(e) => { e.preventDefault(); create(); }}>
      <h1>Crea cartella</h1>
      <input type="text" bind:value={name} aria-label="Nome della cartella" placeholder="Nome della cartella" spellcheck="false" />
      <p class={{ dim: !taken, bad: taken }}>
        {#if taken}«{path}» esiste già.{:else if parent}Dentro «{parent}».{:else}Nella cartella principale, accanto agli altri album.{/if}
      </p>
      <div class="end">
        <button type="button" onclick={() => (parent = null)}>Lascia così</button>
        <button class="primary" disabled={!name.trim() || taken}><IconAddFolder />Crea</button>
      </div>
    </form>
  </dialog>
{/if}

<style>
  nav {
    background: var(--panel);
    border-right: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 10px 0;
    min-height: 0;
    height: 100vh;
  }
  .root { display: flex; gap: 8px; background: none; border-color: transparent; padding: 4px 8px; font-weight: 600; }
  .root .dim { font-weight: 400; margin-left: auto; }
  .add { display: grid; grid-template-columns: 1fr auto; gap: 6px; }
  .fixed { display: grid; }
  .row {
    display: flex;
    justify-content: flex-start;
    gap: 8px;
    flex: 1;
    min-width: 0;
    text-align: left;
    background: none;
    border-color: transparent;
    padding: 5px 8px;
  }
  .row > :global(.lucide), .root > :global(.lucide) { color: var(--dim); }
  .row.active > :global(.lucide) { color: var(--accent); }
  .row .num { margin-left: auto; }
  .row:hover:not(:disabled) { background: var(--raised); border-color: transparent; }
  .row.active { background: var(--raised); box-shadow: inset 2px 0 var(--accent); }
  .todo { color: var(--accent); font-weight: 600; }
  .search { position: relative; }
  .search > :global(.lucide) { position: absolute; left: 9px; top: 50%; translate: 0 -50%; color: var(--dim); pointer-events: none; }
  .search input { padding-left: 32px; }
  .tree { overflow-y: auto; flex: 1; min-height: 0; padding-bottom: 40px; }
  .line { display: flex; align-items: center; content-visibility: auto; contain-intrinsic-height: 32px; }
  .twist { width: 18px; flex: none; padding: 4px 0; }
  .twist :global(.lucide) { width: 14px; height: 14px; }
  .twist :global(.shut) { transform: rotate(-90deg); }
  .target { border-radius: var(--radius); background: color-mix(in srgb, var(--accent) 30%, transparent); box-shadow: inset 0 0 0 2px var(--accent); }
  .taken { opacity: 0.4; }
  /* Con qualcosa in mano conta solo dove lo si può lasciare. */
  .dropping > :not(.tree, .ready) { opacity: 0.4; }
  .ready { border: 1px dashed var(--dim); }
  .dropping .row:hover:not(.active) { background: none; }
  .none { padding: 8px; }
  .menu { position: fixed; inset: auto; margin: 0; min-width: 200px; padding: 4px; background: var(--raised); color: var(--ink); border: 1px solid var(--line); border-radius: var(--radius); box-shadow: 0 10px 30px #0007; }
  .menu:popover-open { display: grid; }
  .menu button { justify-content: flex-start; background: none; border-color: transparent; padding: 6px 8px; }
  .menu button:hover:not(:disabled), .menu button:focus-visible { background: color-mix(in srgb, var(--accent) 22%, transparent); border-color: transparent; outline: none; }
  .menu p { padding: 2px 8px 6px 31px; font-size: 13px; }
  dialog { width: min(420px, 90vw); border: 1px solid var(--line); border-radius: 10px; background: var(--panel); color: var(--ink); padding: 20px; }
  dialog::backdrop { background: #0009; }
  form { display: grid; gap: 14px; }
  form p { overflow-wrap: anywhere; }
  .bad { color: var(--bad); }
  .end { display: flex; justify-content: flex-end; gap: 8px; margin-top: 6px; }
</style>
