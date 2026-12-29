<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { open as pick } from "@tauri-apps/plugin-dialog";
  import { onMount } from "svelte";
  import { api, type Progress } from "./api";
  import DragGhost from "./DragGhost.svelte";
  import History from "./History.svelte";
  import LibraryView from "./LibraryView.svelte";
  import PlanView from "./PlanView.svelte";
  import Settings from "./Settings.svelte";
  import Sidebar from "./Sidebar.svelte";
  import Status from "./Status.svelte";
  import { store } from "./store.svelte";
  import UnmessView from "./UnmessView.svelte";
  import Welcome from "./Welcome.svelte";

  let dragging = $state(false);

  onMount(() => {
    const off = [
      listen<Progress>("progress", (e) => (store.progress = e.payload)),
      listen<Progress>("thumbs", (e) => {
        store.thumbs = e.payload.done < e.payload.total ? e.payload : null;
      }),
      listen<string>("open-folder", (e) => store.open(e.payload)),
      getCurrentWebview().onDragDropEvent((e) => {
        if (e.payload.type === "enter") dragging = true;
        if (e.payload.type === "leave") dragging = false;
        if (e.payload.type === "drop") {
          dragging = false;
          const paths = e.payload.paths;
          if (!paths.length) return;
          if (!store.root) store.open(paths[0]);
          else if (store.view !== "plan" && store.view !== "unmess") store.analyze(() => api.analyzePaths(paths));
        }
      }),
    ];
    api.viewer().then((v) => (store.viewer = v));
    api.canEdit().then((v) => (store.canEdit = v));
    api.start().then((s) => {
      store.recent = s.recent;
      if (s.open) store.open(s.open);
    });
    // Senza rete non è un problema: si riprova più tardi.
    const look = () => store.autoUpdate && !store.update && store.checkUpdate().catch(() => {});
    look();
    const timer = setInterval(look, 6 * 60 * 60 * 1000);
    return () => {
      clearInterval(timer);
      off.forEach((p) => p.then((f) => f()));
    };
  });

  async function openFolder() {
    const p = await pick({ directory: true, title: "Scegli la cartella delle foto" });
    if (p) store.open(p);
  }
  async function add(kind: "files" | "folder") {
    const p =
      kind === "folder"
        ? await pick({ directory: true, multiple: true, title: "Scegli le cartelle da aggiungere" })
        : await pick({ multiple: true, title: "Scegli le foto da aggiungere" });
    if (p?.length) store.analyze(() => api.analyzePaths(p));
  }
</script>

{#if !store.root}
  <Welcome {openFolder} />
{:else}
  <div class="shell">
    <Sidebar {openFolder} {add} />
    <main>
      {#if store.view === "plan" && store.plan}
        {#key store.plan}<PlanView plan={store.plan} />{/key}
      {:else if store.view === "unmess" && store.unmess}
        {#key store.unmess}<UnmessView result={store.unmess} />{/key}
      {:else if store.view === "history"}
        <History />
      {:else if store.view === "settings"}
        <Settings />
      {:else}
        <LibraryView {add} />
      {/if}
    </main>
  </div>
{/if}
<Status />
<DragGhost />
{#if dragging}
  <div class="drop">{store.root ? "Rilascia per aggiungere queste foto" : "Rilascia per aprire questa cartella"}</div>
{/if}

<style>
  .shell { display: grid; grid-template-columns: 264px minmax(0, 1fr); height: 100%; }
  main { min-width: 0; height: 100vh; overflow: hidden; }
  .drop {
    position: fixed;
    inset: 12px;
    display: grid;
    place-items: center;
    border: 2px dashed var(--accent);
    border-radius: 12px;
    background: color-mix(in srgb, var(--bg) 85%, transparent);
    font-size: 20px;
    font-weight: 600;
    z-index: 50;
    pointer-events: none;
  }
</style>
