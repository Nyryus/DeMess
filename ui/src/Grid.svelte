<script lang="ts">
  import type { Snippet } from "svelte";
  import type { Photo } from "./api";
  import { drag } from "./drag.svelte";
  import { fmtMonth } from "./format";
  import Thumb from "./Thumb.svelte";

  let {
    photos,
    grouped,
    side,
    selected,
    onselect,
    onopen,
    ondrop,
    lead,
  }: {
    photos: Photo[];
    /** Divide per mese: ha senso solo in ordine di data. */
    grouped: boolean;
    side: number;
    selected: Set<number>;
    onselect: (s: Set<number>) => void;
    onopen: (index: number) => void;
    /** Foto lasciate su un album; assente quando non si possono spostare. */
    ondrop?: (photos: Photo[], album: string) => void;
    /** Quello che sta sopra le foto e scorre con loro. */
    lead?: Snippet;
  } = $props();

  const GAP = 4;
  const HEAD = 44;
  let width = $state(0);
  let height = $state(0);
  let scrolled = $state(0);
  let leadHeight = $state(0);
  /** Quanto si è scorso dentro le foto: negativo finché si vede quello che sta sopra. */
  const top = $derived(scrolled - (lead ? leadHeight : 0));
  let box: HTMLDivElement;
  let anchor = -1;

  type Row = { y: number; h: number; title?: string; from: number; to: number };
  /** Righe con posizione già calcolata: si disegnano solo quelle visibili. */
  const layout = $derived.by(() => {
    const inner = Math.max(width - 40, side);
    const cols = Math.max(1, Math.floor((inner + GAP) / (side + GAP)));
    const cell = (inner - GAP * (cols - 1)) / cols;
    const rows: Row[] = [];
    let y = 0;
    let i = 0;
    while (i < photos.length) {
      let end = photos.length;
      if (grouped) {
        const key = title(photos[i]);
        end = i + 1;
        while (end < photos.length && title(photos[end]) === key) end++;
        rows.push({ y, h: HEAD, title: key, from: i, to: end });
        y += HEAD;
      } else y = 16;
      for (let k = i; k < end; k += cols) {
        rows.push({ y, h: cell + GAP, from: k, to: Math.min(k + cols, end) });
        y += cell + GAP;
      }
      i = end;
    }
    return { rows, cell, total: y + 24 };
  });
  const cache = new Map<number, string>();
  function title(p: Photo) {
    if (p.meta.taken == null) return "Senza data";
    const day = Math.floor(p.meta.taken / 86400);
    let t = cache.get(day);
    if (!t) cache.set(day, (t = fmtMonth(p.meta.taken)));
    return t;
  }
  const visible = $derived.by(() => {
    const { rows } = layout;
    const a = top - 600;
    const b = top + height + 600;
    let lo = 0;
    let hi = rows.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (rows[mid].y + rows[mid].h < a) lo = mid + 1;
      else hi = mid;
    }
    let end = lo;
    while (end < rows.length && rows[end].y < b) end++;
    return rows.slice(lo, end);
  });

  export function scrollTo(index: number) {
    const r = layout.rows.find((r) => !r.title && index >= r.from && index < r.to);
    if (!r) return;
    const y = r.y + (lead ? leadHeight : 0);
    if (y < box.scrollTop) box.scrollTop = y - HEAD;
    else if (y + r.h > box.scrollTop + height) box.scrollTop = y + r.h - height + 20;
  }

  function toggle(i: number, e: MouseEvent) {
    const s = new Set(selected);
    if (e.shiftKey && anchor >= 0) {
      for (let k = Math.min(anchor, i); k <= Math.max(anchor, i); k++) if (photos[k]) s.add(photos[k].id);
    } else {
      if (!s.delete(photos[i].id)) s.add(photos[i].id);
      anchor = i;
    }
    onselect(s);
  }
  function click(i: number, e: MouseEvent) {
    if (e.shiftKey || e.ctrlKey || e.metaKey || selected.size) toggle(i, e);
    else onopen(i);
  }
  /** Una foto selezionata porta con sé tutta la selezione, una non selezionata va da sola. */
  function press(p: Photo, e: PointerEvent) {
    if (ondrop) drag.press(e, p, () => (selected.has(p.id) ? photos.filter((q) => selected.has(q.id)) : [p]), ondrop);
  }
  function toggleMonth(r: Row) {
    const s = new Set(selected);
    const ids = photos.slice(r.from, r.to).map((p) => p.id);
    const all = ids.every((id) => s.has(id));
    ids.forEach((id) => (all ? s.delete(id) : s.add(id)));
    onselect(s);
  }
</script>

<div class="scroll" data-albums={lead ? "up" : undefined} bind:this={box} bind:clientWidth={width} bind:clientHeight={height} onscroll={() => (scrolled = box.scrollTop)}>
  {#if lead}<div bind:offsetHeight={leadHeight}>{@render lead()}</div>{/if}
  <div class="canvas" style:height={`${layout.total}px`}>
    {#each visible as r (r.title ? `t${r.from}` : r.from)}
      {#if r.title}
        <div class="head" style:transform={`translateY(${r.y}px)`}>
          <h2>{r.title}</h2>
          <button class="link" onclick={() => toggleMonth(r)}>Seleziona</button>
        </div>
      {:else}
        <div class="cells" style:transform={`translateY(${r.y}px)`} style:gap={`${GAP}px`}>
          {#each photos.slice(r.from, r.to) as p, k (p.id)}
            <div class={["cell", { on: selected.has(p.id), taken: drag.ids.has(p.id) }]} style:width={`${layout.cell}px`} style:height={`${layout.cell}px`}>
              <button class="open" aria-label={p.name} title={p.name} onpointerdown={(e) => press(p, e)} onclick={(e) => click(r.from + k, e)}>
                <Thumb origin="lib" id={p.id} hash={p.hash} name={p.name} meta={p.meta} />
              </button>
              <button class="check" role="checkbox" aria-checked={selected.has(p.id)} aria-label={`Seleziona ${p.name}`} onclick={(e) => toggle(r.from + k, e)}>
                <svg viewBox="0 0 16 16" width="14" height="14"><path d="M3 8.5l3.2 3.2L13 5" fill="none" stroke="currentColor" stroke-width="2.2" /></svg>
              </button>
            </div>
          {/each}
        </div>
      {/if}
    {/each}
  </div>
</div>

<style>
  .scroll { overflow-y: scroll; height: 100%; }
  .canvas { position: relative; contain: strict; }
  .head, .cells { position: absolute; left: 20px; right: 20px; display: flex; }
  .head { height: 44px; align-items: center; gap: 14px; }
  .head h2 { font-size: 15px; font-weight: 600; }
  .head .link { opacity: 0; }
  .head:hover .link, .head .link:focus-visible { opacity: 1; }
  .cell { position: relative; flex: none; background: var(--panel); border-radius: 3px; overflow: hidden; }
  .open { position: absolute; inset: 0; padding: 0; border: 0; border-radius: 0; background: none; width: 100%; }
  .open:focus-visible { outline-offset: -3px; }
  .on .open { inset: 9px; width: calc(100% - 18px); }
  .on { background: color-mix(in srgb, var(--accent) 38%, var(--panel)); }
  .taken { opacity: 0.4; }
  .check { position: absolute; left: 6px; top: 6px; width: 24px; height: 24px; padding: 0; display: grid; place-items: center; border-radius: 50%; border: 2px solid #fff; background: #0007; color: transparent; opacity: 0; }
  .cell:hover .check, .check:focus-visible, .on .check { opacity: 1; }
  .on .check { background: var(--accent); color: var(--on-accent); }
</style>
