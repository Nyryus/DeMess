<script lang="ts">
  import { open as pick } from "@tauri-apps/plugin-dialog";
  import { api, type ViewerChoice } from "./api";
  import { IconApp, IconExternal, IconPhoto, IconRefresh, IconUpdate } from "./icons";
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
  let version = $state("");
  api.version().then((v) => (version = v));
  let checking = $state(false);
  let outcome = $state("");
  async function check() {
    checking = true;
    outcome = "";
    try {
      await store.checkUpdate();
      if (!store.update) outcome = "È la più recente.";
    } catch (e) {
      outcome = `Non riesco a controllare: ${e}`;
    } finally {
      checking = false;
    }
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
  <fieldset>
    <legend>Aggiornamenti</legend>
    <p aria-live="polite">
      Stai usando DeMess {version}. {store.update ? `È uscita la versione ${store.update}.` : outcome}
    </p>
    {#if store.update}
      <button class="primary flush" disabled={!!store.task} onclick={() => store.installUpdate()}><IconUpdate />Scarica e aggiorna</button>
      <small>DeMess si chiude, si aggiorna e si riapre da solo. Foto e impostazioni restano come sono.</small>
    {:else}
      <button class="flush" disabled={checking} onclick={check}><IconRefresh />{checking ? "Controllo" : "Controlla adesso"}</button>
    {/if}
    <label>
      <input type="checkbox" checked={store.autoUpdate} onchange={(e) => store.setAutoUpdate(e.currentTarget.checked)} />
      <span>Avvisami quando esce una nuova versione<small>DeMess lo chiede a GitHub all'avvio e poi ogni sei ore. Non invia nulla sulle tue foto.</small></span>
    </label>
  </fieldset>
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
  fieldset button:not(.flush) { margin-left: 51px; }
</style>
