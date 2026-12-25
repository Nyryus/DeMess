<script lang="ts">
  import { untrack } from "svelte";
  import { photoUrl, type Edit, type Photo } from "./api";
  import { fitted, NO_EDIT, transform, turnedSize } from "./edit";
  import { IconKeep, IconRetouch, IconTurnLeft, IconTurnRight, IconUndo } from "./icons";

  let {
    photo,
    edit: initial,
    suggestion,
    onclose,
    onsave,
  }: {
    photo: Photo;
    edit: Edit;
    /** I ritocchi proposti da DeMess, per poterci tornare. */
    suggestion?: Edit;
    onclose: () => void;
    onsave: (e: Edit) => void;
  } = $props();

  /** Quello che si è chiesto. Il riquadro vero può essere più piccolo, per restare dentro la foto inclinata. */
  let wanted = $state.raw(untrack(() => initial));
  let natural = $state({ w: photo_w(), h: photo_h() });
  let stage = $state({ w: 0, h: 0 });
  function photo_w() { return photo.meta.width || 4; }
  function photo_h() { return photo.meta.height || 3; }

  const size = $derived(turnedSize(wanted.turns, natural.w, natural.h));
  const edit = $derived(fitted(wanted, size.w / size.h));
  /** Il riquadro resta fermo al centro e la foto si muove sotto. */
  const frame = $derived.by(() => {
    const [w, h] = [edit.w * size.w, edit.h * size.h];
    const k = Math.min((stage.w - 80) / w, (stage.h - 80) / h);
    return { k: Math.max(k, 0), w: w * k, h: h * k };
  });

  const ratios = ["1:1", "4:3", "3:4", "3:2", "2:3", "16:9", "9:16"];
  const flip = (r: string) => r.split(":").reverse().join(":");
  const value = (r: string) => Number(r.split(":")[0]) / Number(r.split(":")[1]);
  /** Vuoto: le proporzioni della foto. */
  let ratio = $state(untrack(() => {
    const t = turnedSize(initial.turns, natural.w, natural.h);
    const now = (initial.w * t.w) / (initial.h * t.h);
    return Math.abs(initial.w / initial.h - 1) < 0.005 ? "" : (ratios.find((r) => Math.abs(value(r) / now - 1) < 0.01) ?? "");
  }));

  function setRatio(r: string) {
    ratio = r;
    const side = Math.max(wanted.w, wanted.h);
    // Quanto è larga la forma scelta rispetto alla foto.
    const wide = r ? value(r) / (size.w / size.h) : 1;
    wanted = { ...wanted, w: side * Math.min(1, wide), h: side / Math.max(1, wide) };
  }
  function turn(by: 1 | 3) {
    const { x, y, w, h, turns } = edit;
    wanted = { ...wanted, turns: (turns + by) % 4, w: h, h: w, x: by === 1 ? 1 - y : y, y: by === 1 ? x : 1 - x };
    ratio = flip(ratio);
  }
  function reset(to: Edit) {
    wanted = to;
    ratio = "";
  }
  /** Quanto è ingrandita la foto rispetto al riquadro più grande possibile con questa forma. */
  const zoom = $derived(1 / Math.max(edit.w, edit.h));
  function setZoom(z: number) {
    const k = 1 / Math.min(10, Math.max(1, z)) / Math.max(edit.w, edit.h);
    wanted = { ...wanted, x: edit.x, y: edit.y, w: edit.w * k, h: edit.h * k };
  }

  let drag: { x: number; y: number } | null = null;
  function move(e: PointerEvent) {
    if (!drag || !frame.k) return;
    const [dx, dy] = [(e.clientX - drag.x) / frame.k, (e.clientY - drag.y) / frame.k];
    drag = { x: e.clientX, y: e.clientY };
    const a = (edit.angle * Math.PI) / 180;
    wanted = {
      ...wanted,
      x: edit.x - (dx * Math.cos(a) + dy * Math.sin(a)) / size.w,
      y: edit.y - (dy * Math.cos(a) - dx * Math.sin(a)) / size.h,
    };
  }
  function wheelable(node: HTMLElement) {
    const f = (e: WheelEvent) => {
      e.preventDefault();
      setZoom(zoom * Math.exp(-e.deltaY * 0.0015));
    };
    node.addEventListener("wheel", f, { passive: false });
    return () => node.removeEventListener("wheel", f);
  }
  function modal(node: HTMLDialogElement) {
    node.showModal();
  }
  const degrees = $derived(`${wanted.angle > 0 ? "+" : ""}${wanted.angle.toFixed(1).replace(".", ",")}°`);
</script>

<dialog {@attach modal} {onclose} aria-label={`Ritocca ${photo.name}`}>
  <div class="all">
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="stage"
      bind:clientWidth={stage.w}
      bind:clientHeight={stage.h}
      {@attach wheelable}
      onpointerdown={(e) => {
        if (e.button !== 0) return;
        drag = { x: e.clientX, y: e.clientY };
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onpointermove={move}
      onpointerup={() => (drag = null)}
      onpointercancel={() => (drag = null)}
    >
      <img
        src={photoUrl("preview", "lib", photo.id, photo.hash)}
        alt={photo.name}
        draggable="false"
        style:width={`${natural.w * frame.k}px`}
        style:height={`${natural.h * frame.k}px`}
        style:transform={transform(edit, natural, frame.k)}
        onload={(e) => {
          const i = e.currentTarget as HTMLImageElement;
          natural = { w: i.naturalWidth, h: i.naturalHeight };
        }}
      />
      <div class="frame" style:width={`${frame.w}px`} style:height={`${frame.h}px`}></div>
    </div>
    <div class="tools">
      <button onclick={() => turn(3)} title="Gira a sinistra" aria-label="Gira a sinistra"><IconTurnLeft /></button>
      <button onclick={() => turn(1)} title="Gira a destra" aria-label="Gira a destra"><IconTurnRight /></button>
      <label>Raddrizza
        <input type="range" min="-45" max="45" step="0.1" value={wanted.angle} oninput={(e) => (wanted = { ...wanted, angle: Number(e.currentTarget.value) })} ondblclick={() => (wanted = { ...wanted, angle: 0 })} />
        <span class="num value">{degrees}</span>
      </label>
      <label>Zoom
        <input type="range" min="0" max="1" step="0.005" value={Math.log10(zoom)} oninput={(e) => setZoom(10 ** Number(e.currentTarget.value))} />
        <span class="num value">{zoom.toFixed(1).replace(".", ",")}×</span>
      </label>
      <label>Forma
        <select value={ratio} onchange={(e) => setRatio(e.currentTarget.value)}>
          <option value="">Originale</option>
          {#each ratios as r (r)}<option>{r}</option>{/each}
        </select>
      </label>
    </div>
    <footer>
      <button onclick={() => reset(NO_EDIT)}><IconUndo />Azzera</button>
      {#if suggestion}<button onclick={() => reset(suggestion)}><IconRetouch />Torna alla proposta</button>{/if}
      <span class="dim">Trascina la foto per spostarla, usa la rotella per ingrandire. L'originale non cambia.</span>
      <button onclick={onclose}>Annulla</button>
      <button class="primary" onclick={() => onsave(edit)}><IconKeep />Aggiungi questa versione</button>
    </footer>
  </div>
</dialog>

<style>
  dialog { width: 94vw; height: 94vh; max-width: none; max-height: none; padding: 0; border: 1px solid var(--line); border-radius: 10px; background: var(--panel); color: var(--ink); overflow: hidden; }
  dialog::backdrop { background: #000b; }
  .all { height: 100%; display: grid; grid-template-rows: minmax(0, 1fr) auto auto; }
  .stage { position: relative; overflow: hidden; background: #0c0e0d; cursor: grab; touch-action: none; }
  .stage:active { cursor: grabbing; }
  img { position: absolute; left: 50%; top: 50%; max-width: none; transform-origin: 0 0; user-select: none; }
  .frame {
    position: absolute; left: 50%; top: 50%; translate: -50% -50%; pointer-events: none;
    outline: 2px solid #fff; box-shadow: 0 0 0 9999px #000a;
    /* La griglia dei terzi aiuta a vedere se è dritta. */
    background:
      linear-gradient(to right, transparent calc(100% / 3 - 0.5px), #fff8 calc(100% / 3 - 0.5px) calc(100% / 3 + 0.5px), transparent calc(100% / 3 + 0.5px) calc(200% / 3 - 0.5px), #fff8 calc(200% / 3 - 0.5px) calc(200% / 3 + 0.5px), transparent calc(200% / 3 + 0.5px)),
      linear-gradient(to bottom, transparent calc(100% / 3 - 0.5px), #fff8 calc(100% / 3 - 0.5px) calc(100% / 3 + 0.5px), transparent calc(100% / 3 + 0.5px) calc(200% / 3 - 0.5px), #fff8 calc(200% / 3 - 0.5px) calc(200% / 3 + 0.5px), transparent calc(200% / 3 + 0.5px));
  }
  .tools { display: flex; align-items: center; justify-content: center; gap: 10px 20px; flex-wrap: wrap; padding: 12px 20px; }
  label { display: flex; align-items: center; gap: 8px; }
  input[type="range"] { width: min(240px, 22vw); accent-color: var(--accent); }
  .value { min-width: 52px; }
  footer { display: flex; align-items: center; gap: 10px; padding: 12px 20px; border-top: 1px solid var(--line); }
  footer .dim { flex: 1; min-width: 0; font-size: 13px; text-align: right; }
</style>
