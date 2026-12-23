<script lang="ts">
  import { onMount } from "svelte";
  import { api, photoUrl, type Photo, type SimilarSet, type Unmess } from "./api";
  import ComparePane, { type Zoom } from "./ComparePane.svelte";
  import { count, fmtNum, fmtRange, fmtSize } from "./format";
  import { IconBack, IconFinish, IconKeepAll, IconTrash, IconX } from "./icons";
  import { store } from "./store.svelte";
  import Thumb from "./Thumb.svelte";

  let { result }: { result: Unmess } = $props();

  /** Foto affiancate alla volta: con più di quattro non si distinguono i dettagli. */
  const PAGE = 4;
  // Il componente viene ricreato a ogni ricerca, quindi il risultato non cambia sotto i piedi.
  // svelte-ignore state_referenced_locally
  const sets = result.sets;
  const suggested = (s: SimilarSet) => new Set(s.shots.map((_, i) => i).filter((i) => i !== s.best));

  /** Per ogni gruppo, le posizioni delle foto da scartare. Conta solo se il gruppo è confermato. */
  let drop = $state.raw(sets.map(suggested));
  let confirmed = $state.raw(sets.map(() => false));
  let current = $state(0);
  let focus = $state(sets[0]?.best ?? 0);
  let zoom = $state<Zoom>({ z: 1, x: 0.5, y: 0.5 });
  let stage = $state({ w: 0, h: 0 });

  const set = $derived(sets[current] as SimilarSet | undefined);
  const page = $derived(Math.floor(focus / PAGE));
  const shown = $derived(set ? set.shots.map((s, i) => ({ s, i })).slice(page * PAGE, (page + 1) * PAGE) : []);
  const pending = $derived(sets.findIndex((_, i) => !confirmed[i]));
  const copiesLeft = $derived(sets.filter((s, i) => s.kind === "copies" && !confirmed[i]).length);

  const files = (s: SimilarSet, i: number) => [s.shots[i].file, ...s.shots[i].others];
  const discarded = $derived.by(() => {
    const out = new Map<number, Photo>();
    sets.forEach((s, g) => confirmed[g] && drop[g].forEach((i) => files(s, i).forEach((f) => out.set(f.id, f))));
    return [...out.values()];
  });
  const bytes = $derived(discarded.reduce((n, f) => n + f.size, 0));

  /** Quante colonne fanno stare le foto più grandi nello spazio disponibile. */
  const columns = $derived.by(() => {
    const n = shown.length;
    const m = shown[0]?.s.file.meta;
    const aspect = m?.width && m?.height ? m.width / m.height : 1.4;
    let best = { cols: 1, size: 0 };
    for (let cols = 1; cols <= n; cols++) {
      const h = stage.h / Math.ceil(n / cols) - 60;
      const size = Math.min(stage.w / cols, h * aspect);
      if (size > best.size) best = { cols, size };
    }
    return best.cols;
  });

  function open(i: number) {
    current = Math.max(0, Math.min(sets.length, i));
    focus = sets[current]?.best ?? 0;
    zoom = { z: 1, x: 0.5, y: 0.5 };
    // Le anteprime del gruppo dopo si preparano mentre si guarda questo.
    for (const s of sets[current + 1]?.shots.slice(0, PAGE) ?? []) {
      new Image().src = photoUrl("preview", "lib", s.file.id, s.file.hash);
    }
  }
  function setDrop(next: Set<number>) {
    if (!set) return;
    if (set.kind === "copies" && next.size === set.shots.length) {
      store.notify("Sono copie dello stesso file: almeno una resta");
      return;
    }
    drop = drop.map((d, i) => (i === current ? next : d));
  }
  function toggle(i: number) {
    if (!set || i >= set.shots.length) return;
    focus = i;
    const next = new Set(drop[current]);
    if (!next.delete(i)) next.add(i);
    setDrop(next);
  }
  const only = (i: number) => setDrop(new Set(set!.shots.map((_, k) => k).filter((k) => k !== i)));
  function confirm() {
    confirmed = confirmed.map((c, i) => c || i === current);
    open(current + 1);
  }
  function keepAll() {
    setDrop(new Set());
    confirm();
  }
  function confirmCopies() {
    confirmed = confirmed.map((c, i) => c || sets[i].kind === "copies");
    const next = sets.findIndex((_, i) => !confirmed[i]);
    open(next < 0 ? sets.length : next);
  }

  function key(e: KeyboardEvent) {
    const el = e.target as HTMLElement;
    if (store.task || el.tagName === "SELECT" || (el.tagName === "INPUT" && e.key !== "Escape")) return;
    // Un pulsante raggiunto con Tab risponde da solo a Invio e spazio.
    if (el.tagName === "BUTTON" && (e.key === "Enter" || e.key === " ")) return;
    if (!set) {
      if (e.key === "Backspace" && sets.length) open(sets.length - 1);
      return;
    }
    const n = set.shots.length;
    const act: Record<string, () => void> = {
      ArrowRight: () => (focus = (focus + 1) % n),
      ArrowLeft: () => (focus = (focus + n - 1) % n),
      " ": () => toggle(focus),
      Enter: confirm,
      Backspace: () => open(current - 1),
      s: () => only(focus),
      t: keepAll,
      z: () => (zoom = zoom.z > 1 ? { z: 1, x: 0.5, y: 0.5 } : { ...zoom, z: 4 }),
      Escape: () => (zoom = { z: 1, x: 0.5, y: 0.5 }),
    };
    const f = /^[1-9]$/.test(e.key) ? () => toggle(Number(e.key) - 1) : act[e.key.length === 1 ? e.key.toLowerCase() : e.key];
    if (!f || e.ctrlKey || e.altKey || e.metaKey) return;
    e.preventDefault();
    f();
  }

  async function finish() {
    const r = await store.run("Sposto nel Cestino", () => api.trash(discarded.map((f) => f.id)));
    if (!r) return;
    store.closeUnmess();
    await store.refresh();
    const text = `${count(r.discarded, "file spostato", "file spostati")} nel Cestino`;
    if (r.errors.length) {
      store.notify(`${text}, ${r.errors.length} non riusciti`, { details: r.errors, error: true, undo: r.batch ?? undefined });
    } else {
      store.notify(`${text}, ${fmtSize(r.bytes)}. Lo spazio si libera svuotandolo.`, { undo: r.batch ?? undefined });
    }
  }
  onMount(() => (document.activeElement as HTMLElement | null)?.blur());

  const minutes = [1, 5, 10, 30, 60, 180];
  const levels = { strict: "Solo quasi identiche", normal: "Normale", wide: "Anche altre inquadrature" };
  const locked = $derived(!!store.task || confirmed.some(Boolean));
</script>

<svelte:window onkeydown={key} />

<!-- Dopo un clic la tastiera torna a comandare i gruppi, non l'ultimo pulsante premuto. -->
<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<section onclick={(e) => e.detail && (e.target as HTMLElement).closest("button")?.blur()}>
  <header>
    <div class="title">
      {#if set}
        <h1>{set.kind === "copies" ? "Copie identiche" : "Foto simili"}</h1>
        <p class="dim num">
          Gruppo {fmtNum(current + 1)} di {fmtNum(sets.length)}{set.kind === "similar" && set.shots[0].file.meta.taken != null
            ? `, ${fmtRange(set.shots[0].file.meta.taken, set.shots.at(-1)!.file.meta.taken)}`
            : ""}
        </p>
      {:else}
        <h1>{sets.length ? "Riepilogo" : "Nessuna foto simile"}</h1>
        <p class="dim num">{count(result.compared, "foto confrontata", "foto confrontate")}</p>
      {/if}
    </div>
    <div class="tools" title={confirmed.some(Boolean) ? "Hai già confermato dei gruppi: concludi prima di cercare in modo diverso" : ""}>
      <label>
        Scattate entro
        <select bind:value={store.unmessOptions.minutes} onchange={() => store.runUnmess()} disabled={locked}>
          {#each minutes as m (m)}<option value={m}>{m < 60 ? count(m, "minuto", "minuti") : count(m / 60, "ora", "ore")}</option>{/each}
        </select>
      </label>
      <label>
        Somiglianza
        <select bind:value={store.unmessOptions.level} onchange={() => store.runUnmess()} disabled={locked}>
          {#each Object.entries(levels) as [v, t] (v)}<option value={v}>{t}</option>{/each}
        </select>
      </label>
      <button onclick={() => store.closeUnmess()} disabled={!!store.task}><IconX />Esci senza modifiche</button>
    </div>
  </header>

  {#if set}
    <div class="work">
      <div class="stage" style:grid-template-columns={`repeat(${columns}, minmax(0, 1fr))`} bind:clientWidth={stage.w} bind:clientHeight={stage.h}>
        {#each shown as { s, i } (`${current}-${s.file.id}`)}
          <ComparePane
            shot={s}
            number={i + 1}
            copies={set.kind === "copies"}
            best={i === set.best}
            dropped={drop[current].has(i)}
            focused={i === focus}
            bind:zoom
            ontoggle={() => toggle(i)}
            onfocus={() => (focus = i)}
          />
        {/each}
      </div>
      {#if set.shots.length > PAGE}
        <div class="film">
          {#each set.shots as s, i (s.file.id)}
            <button
              class={["cell", { on: Math.floor(i / PAGE) === page, focused: i === focus, dropped: drop[current].has(i) }]}
              onclick={() => (focus = i)}
              aria-label={`${s.file.name}${drop[current].has(i) ? ", da scartare" : ""}`}
            >
              <Thumb origin="lib" id={s.file.id} hash={s.file.hash} name={s.file.name} meta={s.file.meta} />
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {:else}
    <div class="review">
      {#if !sets.length}
        <p>Tra queste foto non ci sono copie né scatti simili vicini nel tempo.</p>
        <p class="dim">Puoi allargare l'intervallo o la somiglianza qui sopra.</p>
      {:else if discarded.length}
        <p>
          Queste foto vanno nel Cestino di Windows. Le altre restano dove sono, e puoi annullare dalla Cronologia finché non
          svuoti il Cestino.
        </p>
        <ul>
          {#each discarded.slice(0, 500) as f (f.id)}
            <li title={f.rel}><Thumb origin="lib" id={f.id} hash={f.hash} name={f.name} meta={f.meta} /></li>
          {/each}
        </ul>
        {#if discarded.length > 500}<p class="dim">e altre {fmtNum(discarded.length - 500)}</p>{/if}
      {:else}
        <p>Hai scelto di tenere tutto: non c'è niente da spostare.</p>
      {/if}
      {#if pending >= 0 && sets.length}
        <p class="dim">
          {count(confirmed.filter((c) => !c).length, "gruppo non ancora confermato: le sue foto restano", "gruppi non ancora confermati: le loro foto restano")} dove sono.
          <button class="link" onclick={() => open(pending)}>Torna ai gruppi</button>
        </p>
      {/if}
      {#if result.undated}
        <label class="dim check">
          <input type="checkbox" bind:checked={store.unmessOptions.undated} onchange={() => store.runUnmess()} disabled={locked} />
          {result.undated === 1 ? "Confronta anche l'unica foto" : `Confronta anche le ${fmtNum(result.undated)} foto`} senza data affidabile con le altre dello stesso album. Può essere lento.
        </label>
      {/if}
      {#if result.unreadable}
        <p class="dim">{count(result.unreadable, "foto non si è potuta", "foto non si sono potute")} aprire: controllate solo le copie identiche.</p>
      {/if}
    </div>
  {/if}

  <footer>
    {#if set}
      <button onclick={() => open(current - 1)} disabled={current === 0} title="Backspace"><IconBack />Indietro</button>
      <button onclick={keepAll} title="T"><IconKeepAll />Tieni tutte</button>
      <button class="primary" onclick={confirm} title="Invio">
        {#if drop[current].size}<IconTrash />Scarta {drop[current].size} e continua{:else}<IconKeepAll />Tieni tutte e continua{/if}
      </button>
      {#if drop[current].size === set.shots.length}<span class="bad">Così non resta nessuna foto del gruppo</span>{/if}
      {#if set.kind === "copies" && copiesLeft > 1}
        <button class="push" onclick={confirmCopies}><IconKeepAll />Accetta per tutti i {fmtNum(copiesLeft)} gruppi di copie</button>
      {:else}
        <span class="keys dim">
          <kbd>1</kbd>–<kbd>9</kbd> tieni o scarta <kbd>S</kbd> tieni solo questa <kbd>Z</kbd> ingrandisci <kbd>Invio</kbd> continua
        </span>
      {/if}
      <button class="end" onclick={() => open(sets.length)}><IconFinish />Concludi{discarded.length ? ` (${fmtNum(discarded.length)})` : ""}</button>
    {:else}
      {#if sets.length}<button onclick={() => open(sets.length - 1)}><IconBack />Indietro</button>{/if}
      {#if discarded.length}
        <span class="num push">{count(discarded.length, "file", "file")}, {fmtSize(bytes)}</span>
        <button class="primary" onclick={finish} disabled={!!store.task}><IconTrash />Sposta nel Cestino</button>
      {:else}
        <button class="primary push" onclick={() => store.closeUnmess()}><IconBack />Torna alle foto</button>
      {/if}
    {/if}
  </footer>
</section>

<style>
  section { height: 100%; display: grid; grid-template-columns: minmax(0, 1fr); grid-template-rows: auto minmax(0, 1fr) auto; }
  header { display: flex; justify-content: space-between; align-items: center; gap: 16px; padding: 12px 20px; min-height: 68px; border-bottom: 1px solid var(--line); }
  .title { min-width: 0; }
  .tools { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; justify-content: flex-end; }
  .tools label { color: var(--dim); display: flex; gap: 6px; align-items: center; }
  .work { display: grid; grid-template-rows: minmax(0, 1fr) auto; min-height: 0; }
  .stage { display: grid; min-width: 0; grid-auto-rows: minmax(0, 1fr); gap: 8px; padding: 8px; min-height: 0; }
  .film { display: flex; gap: 6px; padding: 4px 8px 8px; overflow-x: auto; }
  .cell { position: relative; width: 84px; height: 64px; padding: 0; overflow: hidden; flex: none; border: 2px solid transparent; opacity: 0.6; }
  .cell.on { opacity: 1; }
  .cell.focused { border-color: var(--accent); }
  .cell.dropped::after { content: ""; position: absolute; inset: 0; background: linear-gradient(to top right, transparent 48.5%, var(--bad) 48.5% 51.5%, transparent 51.5%), #0009; }
  .review { overflow: auto; padding: 20px; display: grid; align-content: start; gap: 12px; }
  .review > p { max-width: 70ch; }
  .review ul { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(120px, 1fr)); gap: 6px; }
  .review li { position: relative; aspect-ratio: 4 / 3; overflow: hidden; border-radius: 4px; }
  .check { display: flex; gap: 8px; align-items: baseline; }
  .check input { accent-color: var(--accent); }
  footer { display: flex; align-items: center; gap: 10px; padding: 12px 20px; border-top: 1px solid var(--line); background: var(--panel); min-height: 60px; }
  .keys { margin-left: auto; font-size: 13px; white-space: nowrap; overflow: hidden; min-width: 0; }
  .push { margin-left: auto; }
  kbd { font: inherit; font-size: 12px; border: 1px solid var(--line); border-radius: 4px; padding: 0 5px; margin-left: 8px; background: var(--raised); color: var(--ink); }
  kbd + kbd { margin-left: 0; }
  .bad { color: var(--bad); }
  @media (max-width: 1250px) { .keys { display: none; } .keys + .end { margin-left: auto; } }
</style>
