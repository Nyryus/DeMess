<script module lang="ts">
  /** Ingrandimento comune a tutte le foto: `x` e `y` sono il punto al centro, da 0 a 1. */
  export type Zoom = { z: number; x: number; y: number };
</script>

<script lang="ts">
  import { photoUrl, type Shot } from "./api";
  import { fmtSeconds, fmtSize } from "./format";
  import { IconEditor, IconKeep, IconRetouch, IconTrash } from "./icons";

  let {
    shot,
    number,
    copies,
    best,
    dropped,
    focused,
    zoom = $bindable(),
    ontoggle,
    ondismiss,
    onfocus,
    onretouch,
    oneditor,
    waiting = false,
  }: {
    shot: Shot;
    number: number;
    copies: boolean;
    best: boolean;
    dropped: boolean;
    focused: boolean;
    zoom: Zoom;
    ontoggle: () => void;
    ondismiss: () => void;
    onfocus: () => void;
    /** Assente se la foto non si può ritoccare. */
    onretouch?: () => void;
    /** Apre l'editor di Microsoft Foto. Assente se non c'è o se la foto non si può ritoccare. */
    oneditor?: () => void;
    /** Aperta in Microsoft Foto e non ancora salvata. */
    waiting?: boolean;
  } = $props();

  const f = $derived(shot.file);
  let box = $state({ w: 0, h: 0 });
  let natural = $state({ w: 4, h: 3 });
  let failed = $state(false);
  let sharp = $state(false);
  let drag: { px: number; py: number; x: number; y: number; moved: boolean } | null = null;

  // Dimensioni della foto quando sta tutta nel riquadro.
  const fit = $derived.by(() => {
    const k = Math.min(box.w / natural.w, box.h / natural.h) || 0;
    return { w: natural.w * k, h: natural.h * k };
  });
  const clamp = (v: number, view: number, size: number) => {
    const half = view / 2 / size;
    return half >= 0.5 ? 0.5 : Math.min(1 - half, Math.max(half, v));
  };
  const place = $derived.by(() => {
    const [w, h] = [fit.w * zoom.z, fit.h * zoom.z];
    return { w, h, x: box.w / 2 - clamp(zoom.x, box.w, w) * w, y: box.h / 2 - clamp(zoom.y, box.h, h) * h };
  });
  const style = $derived(`width:${place.w}px;height:${place.h}px;translate:${place.x}px ${place.y}px`);
  // Oltre i pixel dell'anteprima serve la foto intera.
  const detail = $derived(Math.max(place.w, place.h) * devicePixelRatio > 2048);

  /** Ingrandisce tenendo fermo il punto sotto il puntatore. */
  function zoomAt(e: MouseEvent, z: number) {
    const max = Math.max(4, (2 * Math.max(f.meta.width, natural.w)) / (fit.w || 1));
    z = Math.min(max, Math.max(1, z));
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const [mx, my] = [e.clientX - r.left, e.clientY - r.top];
    const [u, v] = [(mx - place.x) / place.w, (my - place.y) / place.h];
    zoom = {
      z,
      x: clamp(u - (mx - box.w / 2) / (fit.w * z), box.w, fit.w * z),
      y: clamp(v - (my - box.h / 2) / (fit.h * z), box.h, fit.h * z),
    };
  }
  function wheel(e: WheelEvent) {
    e.preventDefault();
    zoomAt(e, zoom.z * Math.exp(-e.deltaY * 0.0015));
  }
  function down(e: PointerEvent) {
    if (e.button !== 0) return;
    onfocus();
    drag = { px: e.clientX, py: e.clientY, x: zoom.x, y: zoom.y, moved: false };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function move(e: PointerEvent) {
    if (!drag || zoom.z === 1) return;
    zoom = {
      z: zoom.z,
      x: clamp(drag.x - (e.clientX - drag.px) / place.w, box.w, place.w),
      y: clamp(drag.y - (e.clientY - drag.py) / place.h, box.h, place.h),
    };
  }
  /** La rotella deve poter fermare lo scorrimento della pagina. */
  function wheelable(node: HTMLElement) {
    node.addEventListener("wheel", wheel, { passive: false });
    return () => node.removeEventListener("wheel", wheel);
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<figure class={{ focused, dropped }} oncontextmenu={(e) => { e.preventDefault(); ondismiss(); }}>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="view"
    bind:clientWidth={box.w}
    bind:clientHeight={box.h}
    {@attach wheelable}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={() => (drag = null)}
    onpointercancel={() => (drag = null)}
    ondblclick={(e) => zoomAt(e, zoom.z > 1 ? 1 : Math.max(2, f.meta.width / fit.w / devicePixelRatio))}
  >
    {#if failed}
      <p class="dim">Anteprima non disponibile</p>
    {:else}
      <img
        src={photoUrl("preview", "lib", f.id, f.hash)}
        alt={f.name}
        draggable="false"
        {style}
        onload={(e) => {
          const i = e.currentTarget as HTMLImageElement;
          natural = { w: i.naturalWidth, h: i.naturalHeight };
        }}
        onerror={() => (failed = true)}
      />
      {#if detail}
        <img class={["full", { sharp }]} src={photoUrl("full", "lib", f.id, f.hash)} alt="" draggable="false" {style} onload={() => (sharp = true)} />
      {/if}
    {/if}
    {#if best}<span class="best">{copies ? "Da tenere" : "Consigliata"}</span>{/if}
    {#if waiting}<span class="waiting">Aperta in Microsoft Foto: premi «Salva», non «Salva come copia», e la versione ritoccata comparirà qui</span>{/if}
  </div>
  <figcaption>
    <button class={["mark", { off: dropped }]} aria-pressed={!dropped} onclick={ontoggle}>
      <span class="num">{number}</span>{#if dropped}<IconTrash />Scarta{:else}<IconKeep />Tieni{/if}
    </button>
    <div class="info">
      <div class="clip" title={f.rel}>{copies ? f.rel : f.name}{#each shot.others as o (o.id)}<span class="dim">{` + ${o.name.split(".").at(-1)!.toUpperCase()}`}</span>{/each}</div>
      <div class="dim clip num">
        {[
          f.meta.taken != null && f.meta.exact_time && !copies ? fmtSeconds(f.meta.taken) : "",
          f.meta.width ? `${f.meta.width} × ${f.meta.height}` : "",
          fmtSize(f.size),
          ...shot.notes,
        ].filter(Boolean).join(", ")}
      </div>
    </div>
    {#if onretouch}<button class="plain retouch" onclick={onretouch} title={oneditor ? "Ruota e ritaglia (C)" : "Ritocca: ruota e ritaglia (R)"} aria-label={`Ruota e ritaglia ${f.name}`}><IconRetouch /></button>{/if}
    {#if oneditor}<button class="plain retouch" onclick={oneditor} title="Ritocca con Microsoft Foto (R). L'originale non cambia." aria-label={`Ritocca ${f.name} con Microsoft Foto`}><IconEditor /></button>{/if}
  </figcaption>
</figure>

<style>
  figure { margin: 0; display: grid; grid-template-rows: minmax(0, 1fr) auto; min-width: 0; min-height: 0; border: 4px solid var(--keep); border-radius: 8px; overflow: hidden; background: var(--panel); }
  .dropped { border-color: var(--drop); }
  .focused { box-shadow: 0 0 0 3px var(--accent); }
  .view { position: relative; overflow: hidden; background: #0c0e0d; touch-action: none; cursor: zoom-in; }
  .view > p { position: absolute; inset: 0; display: grid; place-items: center; }
  img { position: absolute; left: 0; top: 0; max-width: none; user-select: none; }
  .full { opacity: 0; }
  .sharp { opacity: 1; }
  .best { position: absolute; left: 8px; top: 8px; background: var(--accent); color: var(--on-accent); font-size: 12px; font-weight: 600; padding: 2px 8px; border-radius: 4px; pointer-events: none; }
  .waiting { position: absolute; left: 8px; right: 8px; bottom: 8px; background: #000c; color: #fff; border: 1px solid var(--accent); font-size: 13px; padding: 4px 10px; border-radius: 4px; pointer-events: none; }
  figcaption { display: flex; gap: 10px; align-items: center; padding: 7px 10px 7px 7px; min-width: 0; }
  .info { min-width: 0; line-height: 1.35; flex: 1; }
  .retouch { padding: 6px 8px; flex: none; }
  .retouch + .retouch { margin-left: -6px; }
  .mark { min-width: 104px; justify-content: flex-start; border-color: var(--keep); color: var(--keep); font-weight: 600; }
  .mark.off { border-color: var(--drop); background: var(--drop); color: var(--bg); }
  .mark .num { opacity: 0.75; font-weight: 400; }
</style>
