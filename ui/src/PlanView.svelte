<script lang="ts">
  import AlbumPicker from "./AlbumPicker.svelte";
  import AlreadyHere from "./AlreadyHere.svelte";
  import { api, type Candidate, type Group, type Mode, type Plan, type Viewable } from "./api";
  import { count, fmtDay, fmtRange, fmtSize } from "./format";
  import { IconAddFolder, IconAlbum, IconBack, IconKeep, IconMove, IconWarning, IconX } from "./icons";
  import { store } from "./store.svelte";
  import Thumb from "./Thumb.svelte";
  import Viewer from "./Viewer.svelte";

  let { plan }: { plan: Plan } = $props();

  interface Card {
    key: number;
    kind: Group["kind"] | "manual";
    items: number[];
    from: number | null;
    to: number | null;
    place: string | null;
    uncertain: boolean;
    candidates: Candidate[];
    album: string;
    skip: boolean;
    open: boolean;
  }
  let nextKey = 0;
  const toCards = (groups: Group[]): Card[] =>
    groups.map((g) => ({ ...g, key: nextKey++, album: g.candidates[0].album, skip: false, open: false }));
  // Il piano non cambia mai: ne arriva uno nuovo insieme a un componente nuovo.
  // svelte-ignore state_referenced_locally
  let cards = $state<Card[]>(toCards(plan.groups));
  /** Le foto restano nelle cartelle da cui arrivano, invece di essere divise per data e luogo. */
  let keep = $state(false);
  /** L'altra disposizione, con le modifiche già fatte: cambiando idea si ritrova com'era. */
  // svelte-ignore state_referenced_locally
  let other = toCards(plan.kept);
  function arrange(value: boolean) {
    if (value === keep) return;
    [cards, other] = [other, $state.snapshot(cards)];
    keep = value;
  }
  let selected = $state.raw(new Set<number>());
  /** Foto già presenti in un altro file che l'utente vuole aggiungere lo stesso. */
  let readd = $state.raw(new Set<number>());
  let mode = $state<Mode>("copy");

  const item = (i: number) => plan.items[i];
  // Le copie identiche non si aggiungono mai: sarebbero solo spazio sprecato.
  const wanted = (i: number) => !item(i).duplicate_of && (!item(i).existing || readd.has(i));
  const same = (i: number, album: string) => item(i).album?.toLowerCase() === album.toLowerCase();
  const inside = $derived(plan.items.every((i) => i.lib_id !== null));
  const fresh = $derived(plan.items.filter((_, i) => wanted(i)).length);
  const conflicts = $derived(plan.items.filter((i) => i.meta.conflicting_date !== null).length);
  const chosen = $derived(
    cards.flatMap((c) => (c.skip ? [] : c.items.filter((i) => wanted(i) && !same(i, c.album)).map((i) => ({ item: i, album: c.album })))),
  );
  const albums = $derived(new Set(chosen.map((c) => c.album.toLowerCase())).size);
  const bytes = $derived(chosen.reduce((n, c) => n + item(c.item).size, 0));
  const targets = $derived([...new Set(cards.map((c) => c.album))]);
  const known = $derived(new Set(store.albums.map((a) => a.path.toLowerCase())));

  const names: Record<Card["kind"], string> = {
    event: "Evento",
    trip: "Viaggio",
    folder: "Cartella",
    misc: "Foto sparse",
    undated: "Senza data",
    whatsapp: "WhatsApp",
    screenshots: "Screenshot",
    manual: "Scelte da te",
  };
  const PREVIEW = 14;
  const STEP = 300;
  let shown = $state<Record<number, number>>({});
  const visible = (c: Card) => c.items.filter(wanted).slice(0, c.open ? (shown[c.key] ?? STEP) : PREVIEW);
  const size = (c: Card) => c.items.filter(wanted).length;

  /** Foto aperte in grande. L'elenco resta quello di partenza anche se intanto cambiano album. */
  let viewing = $state.raw<Viewable[]>([]);
  let at = $state(0);
  let whole = $state(true);
  let viewer = $state<Viewer>();
  const cardOf = (i: number) => cards.find((c) => c.items.includes(i));

  function open(c: Card, i: number) {
    const list = c.items.filter(wanted);
    viewing = list.map((id) => ({ ...item(id), origin: "plan", id, album: "" }));
    at = list.indexOf(i);
  }
  function click(c: Card, i: number, e: MouseEvent) {
    if (e.ctrlKey || e.metaKey || selected.size) toggle(i);
    else open(c, i);
  }
  /** Album scelto guardando una foto in grande, per lei sola o per tutto il suo gruppo. */
  function place(i: number, album: string) {
    const c = cardOf(i);
    if (c && c.album.toLowerCase() !== album.toLowerCase()) {
      if (whole || size(c) === 1) c.album = album;
      else regroup(album, new Set([i]));
    }
    viewer?.focus();
  }

  function toggle(i: number) {
    const s = new Set(selected);
    if (!s.delete(i)) s.add(i);
    selected = s;
  }
  /** Porta le foto selezionate in un altro album, creando un gruppo se serve. */
  function regroup(album: string, moving = selected) {
    selected = new Set([...selected].filter((i) => !moving.has(i)));
    for (const c of cards) c.items = c.items.filter((i) => !moving.has(i));
    const target = cards.find((c) => c.album.toLowerCase() === album.toLowerCase());
    if (target) target.items.push(...moving);
    else {
      const taken = [...moving].map((i) => item(i).meta.taken).filter((t) => t !== null);
      cards.unshift({
        key: nextKey++,
        kind: "manual",
        items: [...moving],
        from: taken.length ? Math.min(...taken) : null,
        to: taken.length ? Math.max(...taken) : null,
        place: null,
        uncertain: false,
        candidates: [],
        album,
        skip: false,
        open: false,
      });
    }
    cards = cards.filter((c) => c.items.length);
  }

  function close() {
    api.discard();
    store.plan = null;
    store.view = "library";
  }
  async function apply() {
    const list = $state.snapshot(chosen);
    const r = await store.run(inside || mode === "move" ? "Sposto" : "Copio", () => api.apply(list, inside ? "move" : mode));
    if (!r) return;
    await store.refresh();
    close();
    const n = r.copied + r.moved;
    const done = r.moved && !r.copied ? count(n, "file spostato", "file spostati") : count(n, "file aggiunto", "file aggiunti");
    store.notify(r.cancelled ? `Interrotto: ${done}` : r.errors.length ? `${done}, ${r.errors.length} non riusciti` : done, {
      details: r.errors,
      error: r.errors.length > 0,
      undo: r.batch ?? undefined,
    });
  }
</script>

<section>
  <header>
    <div>
      {#if fresh}
        <h1>Dove metto queste foto?</h1>
        <p class="dim">
          {count(fresh, "elemento", "elementi")} in {count(cards.filter(size).length, "gruppo", "gruppi")}. Clicca una foto per vederla in grande, spuntala per spostarla da sola.
        </p>
      {:else}
        <h1>Queste foto ci sono già</h1>
        <p class="dim">Non c'è niente di nuovo da aggiungere.</p>
      {/if}
    </div>
    {#if fresh}<button class="plain" onclick={close} disabled={!!store.task}><IconX />Lascia stare</button>{/if}
  </header>

  <div class="list">
    <AlreadyHere {plan} bind:readd onopen={(list) => { viewing = list; at = 0; }} />
    {#if fresh && plan.kept.length}
      <fieldset class="arrange">
        <legend class="sr">Come disporre le foto</legend>
        <label>
          <input type="radio" name="arrange" checked={!keep} onchange={() => arrange(false)} />
          <span>Dividi per data e luogo<small>Gli album nascono dalle foto, senza guardare le cartelle di origine.</small></span>
        </label>
        <label>
          <input type="radio" name="arrange" checked={keep} onchange={() => arrange(true)} />
          <span>Tieni le mie cartelle<small>Ogni sottocartella diventa un album, con lo stesso nome.</small></span>
        </label>
      </fieldset>
    {/if}
    {#if conflicts}
      <p class="note">
        In {count(conflicts, "foto", "foto")} la data nel nome del file non coincide con quella dei metadati. Ho usato i metadati: le trovi segnate con «data?».
      </p>
    {/if}
    {#if plan.errors.length}
      <details class="note"><summary>{count(plan.errors.length, "file non è stato letto", "file non sono stati letti")}</summary>
        <ul>{#each plan.errors.slice(0, 200) as e}<li>{e}</li>{/each}</ul>
      </details>
    {/if}

    {#each cards as c (c.key)}
      {@const n = size(c)}
      {#if n}
        <article class={{ skip: c.skip }}>
          <div class="where">
            <div class="kind">
              <span>{names[c.kind]}, <span class="num">{count(n, "elemento", "elementi")}</span></span>
              <label><input type="checkbox" checked={!c.skip} onchange={() => (c.skip = !c.skip)} /> Includi</label>
            </div>
            <AlbumPicker value={c.album} onpick={(a) => (c.album = a)} also={targets} />
            <p class="state">
              {#if known.has(c.album.toLowerCase())}<IconAlbum />{:else}<IconAddFolder />{/if}
              {known.has(c.album.toLowerCase()) ? "Album esistente" : "Album nuovo"}{#if c.items.every((i) => same(i, c.album))}: non cambia nulla{/if}
            </p>
            {#each c.candidates.filter((x) => x.album === c.album) as x (x.album)}
              <ul class="why">{#each x.reasons as r}<li>{r}</li>{/each}</ul>
            {/each}
            {#if c.candidates.some((x) => x.album !== c.album)}
              <div class="others">
                <span class="dim">Oppure</span>
                {#each c.candidates.filter((x) => x.album !== c.album) as x (x.album)}
                  <button class="link" title={x.reasons.join(". ")} onclick={() => (c.album = x.album)}>{x.album}</button>
                {/each}
              </div>
            {/if}
          </div>
          <div class="what">
            <p>
              {#if c.from !== null}{fmtRange(c.from, c.to)}{:else}Data sconosciuta{/if}{c.place ? `, ${c.place}` : ""}
              {#if c.uncertain}<span class="warn"><IconWarning />Date incerte</span>{/if}
            </p>
            <div class={["strip", { open: c.open }]}>
              {#each visible(c) as i (i)}
                {@const it = item(i)}
                <div class={["shot", { on: selected.has(i) }]}>
                  <button
                    class="open"
                    aria-label={it.name}
                    title={`${it.name}\n${it.meta.taken ? fmtDay(it.meta.taken) : "Senza data"}${it.meta.conflicting_date !== null ? `\nIl nome dice ${fmtDay(it.meta.conflicting_date)}` : ""}`}
                    onclick={(e) => click(c, i, e)}
                  >
                    <Thumb origin="plan" id={i} hash={it.hash} name={it.name} meta={it.meta} />
                    {#if it.meta.conflicting_date !== null}<span class="flag">data?</span>{/if}
                  </button>
                  <button class="check" role="checkbox" aria-checked={selected.has(i)} aria-label={`Seleziona ${it.name}`} onclick={() => toggle(i)}>
                    <IconKeep />
                  </button>
                </div>
              {/each}
            </div>
            {#if c.open && n > (shown[c.key] ?? STEP)}
              <button class="link" onclick={() => (shown[c.key] = (shown[c.key] ?? STEP) + STEP)}>Mostra altre</button>
            {/if}
            {#if n > 6}
              <button class="link" onclick={() => (c.open = !c.open)}>{c.open ? "Mostra meno" : `Mostra tutte (${n})`}</button>
            {/if}
          </div>
        </article>
      {/if}
    {/each}
  </div>

  <footer>
    {#if selected.size}
      <span class="num">{count(selected.size, "selezionata", "selezionate")}</span>
      <div class="pick"><AlbumPicker value="" onpick={regroup} label="Metti le selezionate in" also={targets} /></div>
      <button class="plain" onclick={() => (selected = new Set())}><IconX />Deseleziona</button>
    {:else if !fresh}
      <button class="primary" onclick={close}><IconBack />Torna alle foto</button>
    {:else}
      {#if !inside}
        <fieldset>
          <legend class="sr">Come aggiungerle</legend>
          <label><input type="radio" bind:group={mode} value="copy" /> Copia, gli originali restano</label>
          <label title={plan.can_move ? "" : "Le foto sono su un altro disco"}>
            <input type="radio" bind:group={mode} value="move" disabled={!plan.can_move} /> Sposta{plan.can_move ? "" : " (solo sullo stesso disco)"}
          </label>
        </fieldset>
      {:else}
        <span class="dim">I file vengono spostati dentro la tua cartella. Puoi annullare.</span>
      {/if}
      <span class="dim num size">{!inside && mode === "copy" ? fmtSize(bytes) : ""}</span>
      <button class="primary" onclick={apply} disabled={!chosen.length || !!store.task}>
        {#if inside || mode === "move"}<IconMove />Sposta{:else}<IconAddFolder />Aggiungi{/if} {count(chosen.length, "elemento", "elementi")} in {count(albums, "album", "album")}
      </button>
    {/if}
  </footer>
</section>

{#if viewing.length}
  <Viewer bind:this={viewer} photos={viewing} bind:index={at} onclose={() => (viewing = [])} place={destination} />
{/if}

{#snippet destination(p: Viewable)}
  {@const c = p.origin === "plan" ? cardOf(p.id) : undefined}
  {#if p.origin !== "plan"}
    <p class="dest dim">Già in {p.album ? `«${p.album}»` : "Da ordinare"}</p>
  {:else if c && wanted(p.id)}
    <div class="dest">
      <strong>Dove va</strong>
      <AlbumPicker value={c.album} onpick={(a) => place(p.id, a)} also={targets} />
      {#if size(c) > 1}
        <label><input type="radio" bind:group={whole} value={true} /> Tutto il gruppo ({size(c)})</label>
        <label><input type="radio" bind:group={whole} value={false} /> Solo questa foto</label>
      {/if}
    </div>
  {/if}
{/snippet}

<style>
  section { height: 100%; display: grid; grid-template-rows: auto minmax(0, 1fr) auto; }
  header { display: flex; justify-content: space-between; align-items: center; gap: 16px; padding: 12px 20px; min-height: 68px; border-bottom: 1px solid var(--line); }
  .list { overflow-y: auto; padding: 0 20px 40px; }
  .note { display: flex; gap: 8px; align-items: baseline; padding: 10px 0 0; color: var(--dim); max-width: 80ch; }
  details.note { display: block; }
  article { display: grid; grid-template-columns: minmax(250px, 320px) minmax(0, 1fr); gap: 24px; padding: 18px 0; border-bottom: 1px solid var(--line); }
  .where { display: grid; align-content: start; gap: 6px; }
  .kind { display: flex; justify-content: space-between; gap: 8px; }
  .kind label { color: var(--dim); }
  .skip .what, .skip .where > :not(.kind) { opacity: 0.35; }
  .state { color: var(--ok); display: flex; align-items: center; gap: 7px; }
  .why { margin: 0; padding-left: 16px; color: var(--dim); }
  .others { display: flex; flex-wrap: wrap; gap: 4px 12px; }
  .others button { white-space: normal; text-align: left; }
  .what { min-width: 0; display: grid; align-content: start; gap: 8px; justify-items: start; }
  .strip { display: flex; gap: 4px; overflow: hidden; width: 100%; padding: 2px; }
  .strip.open { flex-wrap: wrap; }
  .shot { position: relative; flex: none; width: 104px; height: 104px; border-radius: 3px; overflow: hidden; background: var(--panel); }
  .shot .open { position: absolute; inset: 0; width: 100%; padding: 0; border: 0; border-radius: 0; background: none; white-space: normal; }
  .shot .open:focus-visible { outline-offset: -3px; }
  .shot.on::after { content: ""; position: absolute; inset: 0; pointer-events: none; border: 3px solid var(--accent); background: color-mix(in srgb, var(--accent) 25%, transparent); }
  .check { position: absolute; z-index: 1; left: 5px; top: 5px; width: 24px; height: 24px; padding: 0; border-radius: 50%; border: 2px solid #fff; background: #0007; color: transparent; opacity: 0; }
  .shot:hover .check, .check:focus-visible, .on .check { opacity: 1; }
  .on .check { background: var(--accent); color: var(--on-accent); }
  .dest { display: grid; gap: 6px; margin-bottom: 18px; }
  .flag { position: absolute; left: 5px; bottom: 5px; font-size: 11px; line-height: 1; padding: 3px 5px; border-radius: 3px; background: var(--bad); color: #1b0a05; }
  .warn { color: var(--bad); margin-left: 8px; display: inline-flex; align-items: center; gap: 5px; vertical-align: bottom; }
  footer { display: flex; align-items: center; gap: 16px; padding: 12px 20px; border-top: 1px solid var(--line); background: var(--panel); min-height: 60px; }
  footer .primary, footer .plain { margin-left: 0; }
  .pick { flex: 1; max-width: 380px; }
  .pick :global(ul) { top: auto; bottom: calc(100% + 2px); }
  fieldset { border: 0; margin: 0; padding: 0; display: flex; gap: 16px; }
  .arrange { flex-wrap: wrap; gap: 12px 32px; padding: 14px 0; border-bottom: 1px solid var(--line); }
  .arrange label { display: flex; gap: 10px; align-items: baseline; }
  .arrange small { display: block; font-size: inherit; color: var(--dim); }
  .size { margin-left: auto; }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  input[type="checkbox"], input[type="radio"] { accent-color: var(--accent); }
</style>
