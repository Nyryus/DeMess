<script lang="ts">
  import type { Album } from "./api";
  import { drag } from "./drag.svelte";
  import { fmtNum, leaf } from "./format";
  import { IconAddFile, IconAddFolder, IconAlbum, IconAlbumOpen, IconAllPhotos, IconHistory, IconInbox, IconSearch, IconSettings, IconTwist } from "./icons";
  import { store } from "./store.svelte";

  let { openFolder, add }: { openFolder: () => void; add: (kind: "files" | "folder") => void } = $props();

  let filter = $state("");
  let closed = $state<Record<string, boolean>>({});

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
    for (const p of parents) if (!byPath.has(p)) byPath.set(p, { path: p, photos: 0, videos: 0, from: null, to: null });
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
    return parts.some((_, i) => i > 0 && closed[parts.slice(0, i).join("/")]);
  }
  // Fermarsi su un album chiuso con le foto in mano lo apre, per arrivare a quelli che contiene.
  $effect(() => {
    const path = drag.over;
    if (path === null || !closed[path]) return;
    const t = setTimeout(() => (closed[path] = false), 700);
    return () => clearTimeout(t);
  });
  const active = (p: string | null) => store.view === "library" && store.album === p;
  const locked = $derived(store.view === "plan" || store.view === "unmess");
</script>

<nav class={{ dropping: drag.lead }}>
  <button class="root" onclick={openFolder} title={`${store.root}\nApri un'altra cartella`} disabled={!!store.task || locked}>
    <IconAlbumOpen /><span class="clip">{store.root?.split(/[\\/]/).filter(Boolean).at(-1) ?? store.root}</span>
    <span class="dim">Cambia</span>
  </button>
  <div class="add">
    <button class="primary" onclick={() => add("folder")} disabled={!!store.task || locked}><IconAddFolder />Aggiungi cartella</button>
    <button onclick={() => add("files")} disabled={!!store.task || locked} title="Aggiungi singoli file"><IconAddFile />File</button>
  </div>
  <div class="fixed">
    <button class={["row", { active: active(null) }]} onclick={() => store.select(null)} disabled={locked}>
      <IconAllPhotos /><span>Tutte le foto</span><span class="num dim">{fmtNum(total)}</span>
    </button>
    {#if loose && size(loose)}
      <button class={["row", { active: active("") }]} onclick={() => store.select("")} disabled={locked}>
        <IconInbox /><span>Da ordinare</span><span class="num todo">{fmtNum(size(loose))}</span>
      </button>
    {/if}
    <button class={["row", { active: store.view === "history" }]} onclick={() => (store.view = "history")} disabled={locked}>
      <IconHistory /><span>Cronologia</span>
    </button>
    <button class={["row", { active: store.view === "settings" }]} onclick={() => (store.view = "settings")} disabled={locked}>
      <IconSettings /><span>Impostazioni</span>
    </button>
  </div>
  <div class="search">
    <IconSearch />
    <input type="text" placeholder="Cerca un album" aria-label="Cerca un album" bind:value={filter} />
  </div>
  <div class="tree" data-albums>
    {#each rows as a (a.path)}
      <div class={["line", { target: drag.target === a.path }]} data-album={a.path} style:padding-left={`${a.depth * 14}px`}>
        {#if a.parent && !filter}
          <button
            class="plain twist"
            aria-label={closed[a.path] ? "Espandi" : "Comprimi"}
            onclick={() => (closed[a.path] = !closed[a.path])}
          >
            <IconTwist class={closed[a.path] ? "shut" : ""} />
          </button>
        {:else}
          <span class="twist"></span>
        {/if}
        <button class={["row", { active: active(a.path) }]} title={a.path} onclick={() => store.select(a.path)} disabled={locked}>
          {#if active(a.path)}<IconAlbumOpen />{:else}<IconAlbum />{/if}<span class="clip">{filter ? a.path : leaf(a.path)}</span>
          <span class="num dim">{a.count ? fmtNum(a.count) : ""}</span>
        </button>
      </div>
    {:else}
      <p class="dim none">{filter ? "Nessun album con questo nome" : "Ancora nessun album"}</p>
    {/each}
  </div>
</nav>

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
  .tree { overflow-y: auto; flex: 1; min-height: 0; padding-bottom: 12px; }
  .line { display: flex; align-items: center; content-visibility: auto; contain-intrinsic-height: 32px; }
  .twist { width: 18px; flex: none; padding: 4px 0; }
  .twist :global(.lucide) { width: 14px; height: 14px; }
  .twist :global(.shut) { transform: rotate(-90deg); }
  .target { border-radius: var(--radius); background: color-mix(in srgb, var(--accent) 30%, transparent); box-shadow: inset 0 0 0 2px var(--accent); }
  /* Con le foto in mano conta solo l'elenco degli album. */
  .dropping > :not(.tree) { opacity: 0.4; }
  .dropping .row:hover:not(.active) { background: none; }
  .none { padding: 8px; }
</style>
