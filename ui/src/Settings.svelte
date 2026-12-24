<script lang="ts">
  import { open as pick } from "@tauri-apps/plugin-dialog";
  import { api, type ViewerChoice } from "./api";
  import { IconApp, IconExternal, IconPhoto } from "./icons";
  import { programName, store } from "./store.svelte";

  async function save(viewer: ViewerChoice) {
    try {
      await api.setViewer(viewer);
      store.viewer = viewer;
    } catch (e) {
      store.notify(`Impostazione non salvata: ${e}`, { error: true });
    }
  }
  async function choose() {
    const path = await pick({
      title: "Scegli il programma per aprire le foto",
      filters: [{ name: "Programmi", extensions: ["exe"] }],
    });
    if (path) await save({ mode: "app", path });
  }
  const program = $derived(store.viewer.mode === "app" ? store.viewer.path : null);
</script>

<section>
  <h1>Impostazioni</h1>
  <fieldset>
    <legend>Quando apro una foto</legend>
    <label>
      <input type="radio" name="viewer" checked={store.viewer.mode === "internal"} onchange={() => save({ mode: "internal" })} />
      <IconPhoto />
      <span>Mostrala in DeMess<small>Con le frecce scorri tra le foto dell'album, nell'ordine scelto.</small></span>
    </label>
    <label>
      <input type="radio" name="viewer" checked={store.viewer.mode === "system"} onchange={() => save({ mode: "system" })} />
      <IconExternal />
      <span>
        Aprila con il visualizzatore predefinito di Windows
        <small>Microsoft Foto scorre le altre foto della cartella nello stesso ordine di DeMess. Con altri programmi dipende da loro.</small>
      </span>
    </label>
    <label>
      <input
        type="radio"
        name="viewer"
        checked={store.viewer.mode === "app"}
        onclick={(e) => {
          if (store.viewer.mode === "app") return;
          // Resta sulla scelta di prima finché non c'è un programma.
          e.preventDefault();
          choose();
        }}
      />
      <IconApp />
      <span>
        Aprila con un altro programma
        <small>{program ? `${programName(program)} (${program})` : "Per esempio IrfanView o XnView, che scorrono da soli le foto della cartella."}</small>
      </span>
    </label>
    {#if program}<button onclick={choose}><IconApp />Cambia programma</button>{/if}
  </fieldset>
  <p class="dim">Dalla finestra di DeMess puoi comunque aprire ogni foto all'esterno, con il pulsante «Apri con {store.externalName}».</p>
</section>

<style>
  section { height: 100%; overflow: auto; padding: 20px 24px; display: grid; align-content: start; gap: 18px; max-width: 760px; }
  fieldset { border: 0; margin: 0; padding: 0; display: grid; gap: 14px; justify-items: start; }
  legend { font-size: 16px; font-weight: 600; padding: 0; margin-bottom: 12px; }
  label { display: flex; gap: 10px; align-items: flex-start; }
  label > :global(.lucide) { width: 18px; height: 18px; margin-top: 1px; color: var(--dim); }
  label > input { margin: 4px 0 0; }
  small { display: block; color: var(--dim); font-size: 13px; overflow-wrap: anywhere; }
  input { accent-color: var(--accent); }
  fieldset button { margin-left: 51px; }
</style>
