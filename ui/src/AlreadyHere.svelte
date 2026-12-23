<script lang="ts">
  import type { Photo, Plan, PlanItem, Viewable } from "./api";
  import { count, fmtSize } from "./format";
  import { IconCopies } from "./icons";
  import Thumb from "./Thumb.svelte";

  let { plan, readd = $bindable(), onopen }: { plan: Plan; readd: Set<number>; onopen: (list: Viewable[]) => void } = $props();

  const all = $derived(plan.items.map((it, i) => ({ it, i })));
  const identical = $derived(all.filter(({ it }) => it.duplicate_of && it.existing));
  const twins = $derived(all.filter((x): x is { it: PlanItem & { existing: Photo }; i: number } => !x.it.duplicate_of && !!x.it.existing));
  const repeated = $derived(all.filter(({ it }) => it.duplicate_of && !it.existing).length);

  /** Album in cui si trovano le copie identiche, dal più ricco. */
  const places = $derived.by(() => {
    const m = new Map<string, typeof identical>();
    for (const x of identical) {
      const a = x.it.existing!.album;
      m.set(a, [...(m.get(a) ?? []), x]);
    }
    return [...m].sort((a, b) => b[1].length - a[1].length);
  });
  const label = (album: string) => (album ? `«${album}»` : "Da ordinare");
  const pixels = (p: { meta: Photo["meta"] }) => p.meta.width * p.meta.height;
  const describe = (p: { meta: Photo["meta"]; size: number }) =>
    [p.meta.width ? `${p.meta.width} × ${p.meta.height}` : "", fmtSize(p.size)].filter(Boolean).join(", ");

  /** La foto nuova e quella già presente, una dopo l'altra nella vista grande. */
  function compare(it: PlanItem & { existing: Photo }, id: number, first: "new" | "old") {
    const pair: Viewable[] = [{ ...it, origin: "plan", id, album: "" }, { ...it.existing, origin: "lib" }];
    onopen(first === "new" ? pair : pair.reverse());
  }

  const STEP = 60;
  // Poche per volta: sotto ci sono le foto nuove, che contano di più.
  let shown = $state(4);
  let strips = $state<Record<string, number>>({});

  function toggle(i: number) {
    const next = new Set(readd);
    if (!next.delete(i)) next.add(i);
    readd = next;
  }
</script>

{#if identical.length}
  <section class="notice">
    <h2><IconCopies />{count(identical.length, "file è già nella tua libreria: non lo aggiungo", "file sono già nella tua libreria: non li aggiungo")}</h2>
    <p class="dim">Il contenuto è identico. Gli originali restano dove sono.</p>
    {#each places as [album, list] (album)}
      <details>
        <summary><span class="num">{list.length}</span> in {label(album)}</summary>
        <div class="strip">
          {#each list.slice(0, strips[album] ?? STEP) as { it, i } (i)}
            <div class="shot" title={`${it.name}\nGià presente: ${it.duplicate_of}`}>
              <Thumb origin="plan" id={i} hash={it.hash} name={it.name} meta={it.meta} />
            </div>
          {/each}
        </div>
        {#if list.length > (strips[album] ?? STEP)}
          <button class="link" onclick={() => (strips[album] = (strips[album] ?? STEP) + 300)}>Mostra altre</button>
        {/if}
      </details>
    {/each}
  </section>
{/if}

{#if twins.length}
  <section class="notice">
    <h2><IconCopies />{count(twins.length, "foto sembra già presente in un altro file: non la aggiungo", "foto sembrano già presenti in un altro file: non le aggiungo")}</h2>
    <p class="dim">L'immagine è la stessa, ma il file è diverso: per esempio è stata ricompressa. Se quella nuova è migliore puoi aggiungerla lo stesso.</p>
    <ul>
      {#each twins.slice(0, shown) as { it, i } (i)}
        <li class={{ on: readd.has(i) }}>
          <figure>
            <button class="pic" aria-label={`Apri ${it.name}`} onclick={() => compare(it, i, "new")}><Thumb origin="plan" id={i} hash={it.hash} name={it.name} meta={it.meta} /></button>
            <figcaption>
              <span class="clip" title={it.path}>Nuova: {it.name}</span>
              <span class={["num", pixels(it) > pixels(it.existing) * 1.1 ? "better" : "dim"]}>{describe(it)}</span>
            </figcaption>
          </figure>
          <figure>
            <button class="pic" aria-label={`Apri ${it.existing.name}`} onclick={() => compare(it, i, "old")}><Thumb origin="lib" id={it.existing.id} hash={it.existing.hash} name={it.existing.name} meta={it.existing.meta} /></button>
            <figcaption>
              <span class="clip" title={it.existing.rel}>In {label(it.existing.album)}</span>
              <span class="dim num">{describe(it.existing)}</span>
            </figcaption>
          </figure>
          <label><input type="checkbox" checked={readd.has(i)} onchange={() => toggle(i)} /> Aggiungi lo stesso</label>
        </li>
      {/each}
    </ul>
    {#if twins.length > shown}<button class="link more" onclick={() => (shown += STEP)}>Mostra altre ({twins.length - shown})</button>{/if}
  </section>
{/if}

{#if repeated}
  <p class="line dim">{count(repeated, "file compare", "file compaiono")} più di una volta tra quelli scelti: {repeated === 1 ? "ne aggiungo" : "di ognuno aggiungo"} una copia sola.</p>
{/if}

<style>
  .notice { margin-top: 14px; padding: 14px 16px; border: 1px solid var(--accent); border-radius: 8px; background: var(--panel); display: grid; gap: 6px; }
  h2 { font-size: 16px; font-weight: 600; display: flex; gap: 9px; }
  h2 > :global(.lucide) { width: 18px; height: 18px; margin-top: 3px; color: var(--accent); }
  summary { cursor: pointer; padding: 2px 0; overflow-wrap: anywhere; }
  .strip { display: flex; flex-wrap: wrap; gap: 4px; padding: 6px 0; }
  .shot { position: relative; width: 84px; height: 84px; overflow: hidden; border-radius: 4px; }
  ul { list-style: none; margin: 6px 0 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(330px, 1fr)); gap: 10px; }
  li { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 8px; padding: 8px; border: 1px solid var(--line); border-radius: 6px; background: var(--raised); }
  li.on { border-color: var(--accent); }
  figure { margin: 0; min-width: 0; }
  .pic { display: block; width: 100%; padding: 0; border: 0; white-space: normal; position: relative; aspect-ratio: 4 / 3; overflow: hidden; border-radius: 4px; }
  figcaption { display: grid; font-size: 13px; padding-top: 4px; }
  .better { color: var(--ok); font-weight: 600; }
  li label { grid-column: 1 / -1; }
  .more { justify-self: start; }
  .line { padding-top: 10px; }
  input { accent-color: var(--accent); }
</style>
