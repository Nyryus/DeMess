<script lang="ts">
  import type { Photo } from "./api";
  import { turnedSize, type Version } from "./edit";
  import { IconEditor, IconKeep, IconPlus, IconRetouch } from "./icons";
  import Retouched from "./Retouched.svelte";

  let {
    photo,
    version,
    notes,
    suggested,
    added,
    focused,
    ontoggle,
    ondismiss,
    onedit,
    oneditor,
    onfocus,
  }: {
    photo: Photo;
    version: Version;
    notes: string[];
    /** L'ha proposta DeMess, non l'utente. */
    suggested: boolean;
    added: boolean;
    focused: boolean;
    ontoggle: () => void;
    ondismiss: () => void;
    /** Rotazione e ritaglio in DeMess. Assente per le versioni di Foto. */
    onedit?: () => void;
    /** Apre l'editor di Microsoft Foto. Assente se non c'è. */
    oneditor?: () => void;
    onfocus: () => void;
  } = $props();

  const size = $derived.by(() => {
    if (version.draft) return { w: version.draft.width, h: version.draft.height };
    const { turns, w, h } = version.edit;
    const t = turnedSize(turns, photo.meta.width, photo.meta.height);
    return { w: Math.round(t.w * w), h: Math.round(t.h * h) };
  });
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<figure class={{ focused, added }} oncontextmenu={(e) => { e.preventDefault(); ondismiss(); }}>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="view" onpointerdown={(e) => e.button === 0 && onfocus()} ondblclick={onedit ?? oneditor}>
    <Retouched {photo} {version} />
    <span class="tag">{version.draft ? "Ritoccata in Foto" : suggested ? "Proposta di ritocco" : "Ritoccata da te"}</span>
  </div>
  <figcaption>
    <button class={["mark", { on: added }]} aria-pressed={added} onclick={ontoggle} title="A">
      {#if added}<IconKeep />Aggiunta{:else}<IconPlus />Aggiungi{/if}
    </button>
    <div class="info">
      <div class="clip" title={notes.join(", ")}>{notes.join(", ") || "Come l'originale"}</div>
      <div class="dim clip num">da {photo.name}{size.w ? `, ${size.w} × ${size.h}` : ""}</div>
    </div>
    {#if onedit}<button class="tool" onclick={onedit} title={oneditor ? "Cambia rotazione e ritaglio (C)" : "Cambia rotazione e ritaglio (R)"} aria-label="Cambia rotazione e ritaglio"><IconRetouch /></button>{/if}
    {#if oneditor}<button class="tool" onclick={oneditor} title={version.draft ? "Continua in Microsoft Foto (R)" : "Continua da qui in Microsoft Foto (R)"} aria-label="Continua in Microsoft Foto"><IconEditor /></button>{/if}
  </figcaption>
</figure>

<style>
  figure { margin: 0; display: grid; grid-template-rows: minmax(0, 1fr) auto; min-width: 0; min-height: 0; border: 2px dashed var(--accent); border-radius: 8px; overflow: hidden; background: var(--panel); }
  .added { border-style: solid; border-color: var(--ok); }
  .focused { box-shadow: 0 0 0 3px var(--accent); }
  .view { position: relative; overflow: hidden; background: #0c0e0d; }
  .tag { position: absolute; left: 8px; top: 8px; background: #000b; color: #fff; border: 1px solid var(--accent); font-size: 12px; font-weight: 600; padding: 1px 8px; border-radius: 4px; pointer-events: none; }
  figcaption { display: flex; gap: 10px; align-items: center; padding: 7px 7px; min-width: 0; }
  .info { min-width: 0; line-height: 1.35; flex: 1; }
  .tool { padding: 6px 8px; flex: none; }
  .mark { min-width: 104px; justify-content: flex-start; font-weight: 600; }
  .mark.on { border-color: var(--ok); color: var(--ok); }
</style>
