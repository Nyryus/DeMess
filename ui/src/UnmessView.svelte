<script lang="ts">
  import { onMount } from "svelte";
  import { api, photoUrl, type Draft, type Edit, type Photo, type RetouchReport, type SimilarSet, type Unmess } from "./api";
  import ComparePane, { type Zoom } from "./ComparePane.svelte";
  import { describe, NO_EDIT, type Version } from "./edit";
  import { count, fmtNum, fmtRange, fmtSize } from "./format";
  import { IconBack, IconFilter, IconFinish, IconKeep, IconKeepAll, IconTrash, IconX } from "./icons";
  import RetouchDialog from "./RetouchDialog.svelte";
  import Retouched from "./Retouched.svelte";
  import RetouchPane from "./RetouchPane.svelte";
  import { store } from "./store.svelte";
  import Thumb from "./Thumb.svelte";
  import UnmessDialog, { fmtWindow, levels } from "./UnmessDialog.svelte";

  let { result }: { result: Unmess } = $props();

  // Il componente viene ricreato a ogni ricerca, quindi il risultato non cambia sotto i piedi.
  // svelte-ignore state_referenced_locally
  const sets = result.sets;
  const suggested = (s: SimilarSet) => new Set([...s.shots.keys()].filter((i) => s.shots[i].drop));

  /**
   * Le versioni ritoccate di un gruppo. Ogni foto ne può avere due: una ritagliata in DeMess, con la posizione
   * della foto più il numero di foto del gruppo, e una salvata da Microsoft Foto, più avanti di altrettanto.
   */
  type Retouch = Version & { notes: string[]; suggested: boolean };
  let retouched = $state.raw(
    sets.map((s) => new Map<number, Retouch>(s.proposal ? [[s.shots.length + s.proposal.shot, { ...s.proposal, suggested: true }]] : [])),
  );
  /** Quelle da salvare. */
  let add = $state.raw(sets.map(() => new Set<number>()));
  const isRetouch = (i: number) => i >= set!.shots.length;
  const shotOf = (i: number) => i % set!.shots.length;
  const draftOf = (shot: number, g = current) => 2 * sets[g].shots.length + shot;

  /** Per ogni gruppo, le posizioni delle foto da scartare. Conta solo se il gruppo è confermato. */
  let drop = $state.raw(sets.map(suggested));
  /** Le foto già tolte dalla vista: da scartare, o versioni ritoccate che non interessano. */
  let gone = $state.raw(sets.map(() => new Set<number>()));
  let confirmed = $state.raw(sets.map(() => false));
  let current = $state(0);
  let focus = $state(sets[0]?.best ?? 0);
  let zoom = $state<Zoom>({ z: 1, x: 0.5, y: 0.5 });
  let stage = $state({ w: 0, h: 0 });

  const set = $derived(sets[current] as SimilarSet | undefined);
  const shown = $derived.by(() => {
    if (!set) return [];
    const n = set.shots.length;
    const all = set.shots.flatMap((s, i) => {
      const versions = [n + i, 2 * n + i].map((i) => ({ s, i, r: retouched[current].get(i) }));
      return [{ s, i, r: undefined }, ...versions.filter((v) => v.r)];
    });
    return all.filter((x) => !gone[current].has(x.i));
  });
  const goneShots = $derived(set ? [...gone[current]].filter((i) => !isRetouch(i)).length : 0);
  const pending = $derived(sets.findIndex((_, i) => !confirmed[i]));
  const copiesLeft = $derived(sets.filter((s, i) => s.kind === "copies" && !confirmed[i]).length);

  const files = (s: SimilarSet, i: number) => [s.shots[i].file, ...s.shots[i].others];
  const discarded = $derived.by(() => {
    const out = new Map<number, Photo>();
    sets.forEach((s, g) => confirmed[g] && drop[g].forEach((i) => files(s, i).forEach((f) => out.set(f.id, f))));
    return [...out.values()];
  });
  /** Le versioni ritoccate da salvare, nei gruppi confermati. */
  const saves = $derived(
    sets.flatMap((s, g) => (confirmed[g] ? [...add[g]].map((i) => ({ g, i, photo: s.shots[i % s.shots.length].file, version: retouched[g].get(i)! })) : [])),
  );
  const bytes = $derived(discarded.reduce((n, f) => n + f.size, 0));

  /** Sotto questa altezza non si riconosce più nulla: i gruppi molto grandi scorrono. */
  const ROW = 240;
  /** Quante colonne fanno stare le foto più grandi nello spazio disponibile. */
  const columns = $derived.by(() => {
    const n = shown.length;
    const m = shown[0]?.s.file.meta;
    const aspect = m?.width && m?.height ? m.width / m.height : 1.4;
    let best = { cols: 1, size: 0 };
    for (let cols = 1; cols <= n; cols++) {
      const h = Math.max(ROW, stage.h / Math.ceil(n / cols)) - 60;
      const size = Math.min(stage.w / cols, h * aspect);
      // Quando il gruppo scorre, a parità di grandezza conviene riempire la riga.
      if (size > best.size || (size === best.size && h === ROW - 60)) best = { cols, size };
    }
    return best.cols;
  });

  function open(i: number) {
    current = Math.max(0, Math.min(sets.length, i));
    const s = sets[current];
    focus = s && gone[current].has(s.best) ? s.shots.findIndex((_, k) => !gone[current].has(k)) : (s?.best ?? 0);
    zoom = { z: 1, x: 0.5, y: 0.5 };
    // Le anteprime del gruppo dopo si preparano mentre si guarda questo.
    for (const s of sets[current + 1]?.shots.slice(0, 12) ?? []) {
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
    if (!shown.some((x) => x.i === i)) return;
    focus = i;
    if (isRetouch(i)) {
      setAdd(i, !add[current].has(i));
      if (!add[current].size && drop[current].size === set!.shots.length) setDrop(undecided());
      return;
    }
    const next = new Set(drop[current]);
    if (!next.delete(i)) next.add(i);
    setDrop(next);
  }
  /** Gli scarti di partenza, più le foto già tolte dalla vista. */
  const undecided = () => new Set([...suggested(set!), ...[...gone[current]].filter((i) => !isRetouch(i))]);
  function setAdd(i: number, on: boolean, group = current) {
    const next = new Set(add[group]);
    if (on) next.add(i);
    else next.delete(i);
    add = add.map((a, g) => (g === group ? next : a));
  }
  /** Tiene solo questa foto, o solo questa versione ritoccata. */
  function only(i: number) {
    setDrop(new Set([...set!.shots.keys()].filter((k) => k !== i)));
    add = add.map((a, g) => (g === current ? new Set(isRetouch(i) ? [i] : []) : a));
  }
  const setGone = (next: Set<number>, group = current) => (gone = gone.map((g, i) => (i === group ? next : g)));

  let advanced = 0;
  /** Scarta la foto e la toglie dalla vista. Se ne resta una sola si tiene quella e si va avanti. */
  function dismiss(i: number) {
    // Un clic di troppo non deve colpire il gruppo appena comparso.
    if (!set || store.task || gone[current].has(i) || Date.now() - advanced < 400) return;
    const at = shown.findIndex((x) => x.i === i);
    const left = shown.filter((x) => x.i !== i).map((x) => x.i);
    if (!left.length) return;
    setGone(new Set(gone[current]).add(i));
    if (left.length === 1) {
      only(left[0]);
      confirm();
      advanced = Date.now();
      return;
    }
    let next = new Set(drop[current]);
    if (!isRetouch(i)) next.add(i);
    else {
      setAdd(i, false);
      // Tolta la versione che le aveva sostituite, le foto tornano alla proposta di partenza.
      if (!add[current].size && next.size === set.shots.length) next = undecided();
    }
    // Tolta l'unica da tenere, sulle altre non si è ancora deciso: restano tutte.
    if (left.every((k) => (isRetouch(k) ? !add[current].has(k) : next.has(k)))) left.forEach((k) => next.delete(k));
    drop = drop.map((d, g) => (g === current ? next : d));
    if (focus === i) focus = left[Math.min(at, left.length - 1)];
  }
  function restore(i: number) {
    const g = new Set(gone[current]);
    g.delete(i);
    setGone(g);
    focus = i;
    if (isRetouch(i)) return;
    const d = new Set(drop[current]);
    d.delete(i);
    setDrop(d);
  }

  /** Posizione della foto che si sta ritoccando. */
  let editing = $state<number | null>(null);
  // I RAW si vedono grazie a Windows, ma non si possono riscrivere.
  const canRetouch = (f: Photo) => set?.kind === "similar" && !/\.(dng|cr2|cr3|nef|arw|orf|rw2|raf|pef|srw)$/i.test(f.name);
  function saveEdit(edit: Edit) {
    const shot = editing!;
    editing = null;
    const id = set!.shots.length + shot;
    const p = set!.proposal;
    const suggested = p?.shot === shot && JSON.stringify(p.edit) === JSON.stringify(edit);
    put(current, id, { edit, suggested, notes: suggested ? p.notes : describe({ edit }) });
    focus = id;
  }
  /**
   * Mette una versione ritoccata nel gruppo, già scelta. Quando compare prende il posto di tutte le foto, che
   * passano agli scarti. Se il gruppo è confermato, o se la versione si aggiorna soltanto, quelle scelte restano.
   */
  function put(group: number, i: number, r: Retouch) {
    if (!confirmed[group] && !add[group].has(i)) drop = drop.map((d, g) => (g === group ? new Set(sets[g].shots.keys()) : d));
    retouched = retouched.map((m, g) => (g === group ? new Map(m).set(i, r) : m));
    const left = new Set(gone[group]);
    left.delete(i);
    setGone(left, group);
    setAdd(i, true, group);
  }

  /** Le foto aperte in Microsoft Foto, per numero: dove stanno e l'ultimo salvataggio visto. */
  let inPhotos = $state.raw(new Map<number, { g: number; shot: number; hash: string }>());
  const waiting = (g: number, shot: number) => inPhotos.has(sets[g].shots[shot].file.id) && !retouched[g].has(draftOf(shot, g));
  const unsaved = $derived([...inPhotos.values()].filter((o) => waiting(o.g, o.shot)).length);

  /** Apre in Microsoft Foto una copia della foto o di una sua versione. Una già ritoccata lì si riprende com'è. */
  async function editor(i: number) {
    const [g, shot] = [current, shotOf(i)];
    const id = sets[g].shots[shot].file.id;
    const d = draftOf(shot, g);
    // Tolta dalla vista, non interessa più: si ricomincia.
    const restart = gone[g].has(d);
    if (!(await store.openEditor(id, retouched[g].get(i)?.edit ?? NO_EDIT, restart))) return;
    if (restart) forget(g, [d]);
    inPhotos = new Map(inPhotos).set(id, { g, shot, hash: retouched[g].get(d)?.draft?.hash ?? "" });
  }
  function forget(group: number, versions: number[]) {
    const without = (s: Set<number>) => new Set([...s].filter((i) => !versions.includes(i)));
    retouched = retouched.map((m, g) => (g === group ? new Map([...m].filter(([i]) => !versions.includes(i))) : m));
    add = add.map((a, g) => (g === group ? without(a) : a));
    gone = gone.map((a, g) => (g === group ? without(a) : a));
  }
  function receive(g: number, shot: number, draft: Draft) {
    const v = { edit: NO_EDIT, draft };
    put(g, draftOf(shot, g), { ...v, suggested: false, notes: describe(v) });
  }

  let asking = false;
  /** Guarda se Microsoft Foto ha salvato qualcosa di nuovo. */
  async function poll() {
    if (asking || store.task || !inPhotos.size) return;
    asking = true;
    try {
      for (const d of await api.drafts([...inPhotos.keys()])) {
        const o = inPhotos.get(d.id);
        if (!o || o.hash === d.hash || store.task) continue;
        inPhotos = new Map(inPhotos).set(d.id, { ...o, hash: d.hash });
        receive(o.g, o.shot, d);
        if (o.g === current) focus = draftOf(o.shot);
        else store.notify(`Versione ritoccata aggiunta al gruppo ${o.g + 1}`);
      }
    } catch {
      // Si riprova tra poco.
    } finally {
      asking = false;
    }
  }
  /** Le versioni salvate da Foto in una ricerca precedente e mai aggiunte tornano nei loro gruppi. */
  async function recover() {
    const at = new Map(sets.flatMap((s, g) => (s.kind === "similar" ? s.shots.map((x, shot) => [x.file.id, { g, shot }] as const) : [])));
    for (const d of await api.drafts([...at.keys()])) receive(at.get(d.id)!.g, at.get(d.id)!.shot, d);
  }

  /** Conferma i gruppi e ne ricorda le scelte, anche se poi si esce senza spostare nulla. */
  function settle(groups: number[]) {
    confirmed = confirmed.map((c, i) => c || groups.includes(i));
    const choices = groups.map((g) => {
      const ids = (dropped: boolean) => sets[g].shots.filter((_, i) => drop[g].has(i) === dropped).map((s) => s.file.id);
      return { copies: sets[g].kind === "copies", kept: ids(false), dropped: ids(true) };
    });
    api.rememberChoices(choices).catch((e) => store.notify(`Scelta non ricordata: ${e}`, { error: true }));
  }
  function confirm() {
    settle([current]);
    open(current + 1);
  }
  function keepAll() {
    setGone(new Set());
    setDrop(new Set());
    confirm();
  }
  function confirmCopies() {
    settle([...sets.keys()].filter((i) => sets[i].kind === "copies" && !confirmed[i]));
    const next = sets.findIndex((_, i) => !confirmed[i]);
    open(next < 0 ? sets.length : next);
  }

  function key(e: KeyboardEvent) {
    const el = e.target as HTMLElement;
    if (store.task || filters || editing !== null || el.tagName === "SELECT" || (el.tagName === "INPUT" && e.key !== "Escape")) return;
    // Un pulsante raggiunto con Tab risponde da solo a Invio e spazio.
    if (el.tagName === "BUTTON" && (e.key === "Enter" || e.key === " ")) return;
    if (!set) {
      if (e.key === "Backspace" && sets.length) open(sets.length - 1);
      return;
    }
    const step = (by: number) => {
      const at = shown.findIndex((x) => x.i === focus);
      focus = shown[(at + by + shown.length) % shown.length].i;
    };
    const act: Record<string, () => void> = {
      ArrowRight: () => step(1),
      ArrowLeft: () => step(-1),
      " ": () => toggle(focus),
      Enter: confirm,
      Backspace: () => open(current - 1),
      s: () => only(focus),
      x: () => dismiss(focus),
      Delete: () => dismiss(focus),
      t: keepAll,
      r: () => canRetouch(set.shots[shotOf(focus)].file) && (store.canEdit ? editor(focus) : (editing = shotOf(focus))),
      c: () => canRetouch(set.shots[shotOf(focus)].file) && (editing = shotOf(focus)),
      a: () => {
        const r = shown.find((x) => x.r && x.i === focus) ?? shown.find((x) => x.r && shotOf(x.i) === shotOf(focus)) ?? shown.find((x) => x.r);
        if (r) toggle(r.i);
      },
      z: () => (zoom = zoom.z > 1 ? { z: 1, x: 0.5, y: 0.5 } : { ...zoom, z: 4 }),
      Escape: () => (zoom = { z: 1, x: 0.5, y: 0.5 }),
    };
    const f = /^[1-9]$/.test(e.key) ? () => Number(e.key) <= set.shots.length && toggle(Number(e.key) - 1) : act[e.key.length === 1 ? e.key.toLowerCase() : e.key];
    if (!f || e.ctrlKey || e.altKey || e.metaKey) return;
    e.preventDefault();
    f();
  }

  async function finish() {
    const ids = discarded.map((f) => f.id);
    let saved: RetouchReport | undefined;
    // Prima i file nuovi: se uno non riesce, nessun originale lascia il suo posto.
    if (saves.length) {
      const todo = saves;
      saved = await store.retouch(todo.map(({ photo, version: v }) => ({ id: photo.id, version: v.draft ? { draft: v.draft.hash } : { edit: v.edit } })));
      if (!saved) return;
      const made = saved.saved.map((s) => ({ ...todo[s.request], id: s.id }));
      const groups = [...new Set(made.map((s) => s.g))];
      // La versione nuova entra nel gruppo già deciso, altrimenti alla prossima ricerca lo riaprirebbe.
      await api
        .rememberChoices(groups.map((g) => {
          const at = (dropped: boolean) => sets[g].shots.filter((_, i) => drop[g].has(i) === dropped).map((s) => s.file.id);
          const born = made.filter((s) => s.g === g).map((s) => s.id);
          return { copies: false, kept: [...at(false), ...born], dropped: at(true) };
        }))
        .catch((e) => store.notify(`Scelta non ricordata: ${e}`, { error: true }));
      if (saved.errors.length || saved.cancelled) {
        // Quelle riuscite non vanno salvate due volte.
        groups.forEach((g) => forget(g, made.filter((s) => s.g === g).map((s) => s.i)));
        return;
      }
    }
    if (!ids.length || (await store.trash(ids, saved))) store.closeUnmess();
  }
  onMount(() => {
    (document.activeElement as HTMLElement | null)?.blur();
    recover().catch(() => {});
    const timer = setInterval(poll, 1000);
    return () => clearInterval(timer);
  });

  let filters = $state(false);
  // Cercando di nuovo si perderebbero gli scarti confermati ma non ancora spostati.
  const locked = $derived(!!store.task || discarded.length > 0 || saves.length > 0);
</script>

<svelte:window onkeydown={key} onfocus={poll} />

<!-- Dopo un clic la tastiera torna a comandare i gruppi, non l'ultimo pulsante premuto. -->
<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<section onclick={(e) => e.detail && (e.target as HTMLElement).closest("button")?.blur()}>
  <header>
    <div class="title">
      {#if set}
        <h1>{set.kind === "copies" ? "Copie identiche" : "Foto simili"}</h1>
        <p class="dim num">
          Gruppo {fmtNum(current + 1)} di {fmtNum(sets.length)}, {count(set.shots.length, "foto", "foto")}{goneShots ? ` (${count(goneShots, "scartata", "scartate")})` : ""}{set.kind === "similar" && set.shots[0].file.meta.taken != null
            ? `, ${fmtRange(set.shots[0].file.meta.taken, set.shots.at(-1)!.file.meta.taken)}`
            : ""}
        </p>
      {:else}
        <h1>{sets.length ? "Riepilogo" : result.settled ? "Niente di nuovo da decidere" : "Nessuna foto simile"}</h1>
        <p class="dim num">{count(result.compared, "foto confrontata", "foto confrontate")}</p>
      {/if}
    </div>
    <div class="tools">
      <span class="dim">{levels[store.unmessOptions.level][0]}, entro {fmtWindow(store.unmessOptions.minutes)}</span>
      <button
        onclick={() => (filters = true)}
        disabled={locked}
        title={locked ? "Hai scelte da completare: concludi prima di cercare in modo diverso" : "Cerca di nuovo con altri filtri"}
      ><IconFilter />Filtri</button>
      <button onclick={() => store.closeUnmess()} disabled={!!store.task} title="Le foto restano dove sono. Le scelte sui gruppi confermati vengono ricordate."><IconX />Esci senza spostare</button>
    </div>
  </header>

  {#if set}
    <div class="work">
      <div class="stage" style:grid-template-columns={`repeat(${columns}, minmax(0, 1fr))`} style:grid-auto-rows={`minmax(${ROW}px, 1fr)`} bind:clientWidth={stage.w} bind:clientHeight={stage.h}>
        {#each shown as { s, i, r } (`${current}-${i}`)}
          {#if r}
            <RetouchPane
              photo={s.file}
              version={r}
              notes={r.notes}
              suggested={r.suggested}
              added={add[current].has(i)}
              focused={i === focus}
              ontoggle={() => toggle(i)}
              ondismiss={() => dismiss(i)}
              onedit={r.draft ? undefined : () => { focus = i; editing = shotOf(i); }}
              oneditor={store.canEdit ? () => { focus = i; editor(i); } : undefined}
              onfocus={() => (focus = i)}
            />
          {:else}
            <ComparePane
              shot={s}
              number={i + 1}
              copies={set.kind === "copies"}
              best={i === set.best}
              dropped={drop[current].has(i)}
              focused={i === focus}
              bind:zoom
              ondismiss={() => dismiss(i)}
              ontoggle={() => toggle(i)}
              onfocus={() => (focus = i)}
              onretouch={canRetouch(s.file) ? () => { focus = i; editing = i; } : undefined}
              oneditor={store.canEdit && canRetouch(s.file) ? () => { focus = i; editor(i); } : undefined}
              waiting={waiting(current, i)}
            />
          {/if}
        {/each}
      </div>
      {#if gone[current].size}
        <div class="film">
          <span class="dim">Scartate</span>
          {#each [...gone[current]].map((i) => ({ i, f: set.shots[shotOf(i)].file, r: retouched[current].get(i) })) as { i, f, r } (i)}
            <button class="cell" onclick={() => restore(i)} title={`Rimetti ${f.name} tra le foto da scegliere`} aria-label={`Rimetti ${f.name}`}>
              {#if r}<Retouched photo={f} version={r} size="thumb" />{:else}<Thumb origin="lib" id={f.id} hash={f.hash} name={f.name} meta={f.meta} />{/if}
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {:else}
    <div class="review">
      {#if !sets.length}
        {#if result.settled}
          <p>Le foto simili trovate sono in gruppi che avevi già scelto di tenere interi.</p>
          <p class="dim">Per rivederli apri i filtri e togli «Considera scelte precedenti».</p>
        {:else}
          <p>Tra queste foto non ci sono copie né scatti simili vicini nel tempo.</p>
          <p class="dim">Dai filtri puoi allargare l'intervallo o la somiglianza.</p>
        {/if}
      {:else if discarded.length || saves.length}
        {#if saves.length}
          <p>{saves.length === 1 ? "Questa versione ritoccata diventa un file nuovo" : "Queste versioni ritoccate diventano file nuovi"} accanto all'originale, con la stessa data e lo stesso luogo.</p>
          <ul>
            {#each saves as s (`${s.g}-${s.i}`)}
              <li title={`${s.photo.rel}: ${describe(s.version).join(", ")}`}><Retouched photo={s.photo} version={s.version} size="thumb" /></li>
            {/each}
          </ul>
        {/if}
        {#if discarded.length}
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
        {/if}
      {:else}
        <p>Hai scelto di tenere tutto: non c'è niente da spostare.</p>
      {/if}
      {#if unsaved}
        <p class="dim">{count(unsaved, "foto aperta in Microsoft Foto non è ancora stata salvata", "foto aperte in Microsoft Foto non sono ancora state salvate")}. Per aggiungere i ritocchi premi «Salva» in Foto prima di concludere.</p>
      {/if}
      {#if result.settled && sets.length}
        <p class="dim">{count(result.settled, "gruppo già deciso non è stato mostrato", "gruppi già decisi non sono stati mostrati")}.</p>
      {/if}
      {#if pending >= 0 && sets.length}
        <p class="dim">
          {count(confirmed.filter((c) => !c).length, "gruppo non ancora confermato: le sue foto restano", "gruppi non ancora confermati: le loro foto restano")} dove sono.
          <button class="link" onclick={() => open(pending)}>Torna ai gruppi</button>
        </p>
      {/if}
      {#if result.undated && !store.unmessOptions.undated}
        <p class="dim">{count(result.undated, "foto senza data non è stata confrontata", "foto senza data non sono state confrontate")}: si può fare dai filtri.</p>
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
        {#if drop[current].size}<IconTrash />Scarta {drop[current].size}{:else}<IconKeepAll />Tieni tutte{/if}{add[current].size ? `, aggiungi ${add[current].size === 1 ? "la ritoccata" : `${add[current].size} ritoccate`}` : ""} e continua
      </button>
      {#if drop[current].size === set.shots.length}<span class={{ bad: !add[current].size }}>{add[current].size ? "Del gruppo resta solo la versione ritoccata" : "Così non resta nessuna foto del gruppo"}</span>{/if}
      {#if set.kind === "copies" && copiesLeft > 1}
        <button class="push" onclick={confirmCopies}><IconKeepAll />Accetta per tutti i {fmtNum(copiesLeft)} gruppi di copie</button>
      {:else}
        <span class="keys dim">
          <kbd>1</kbd>–<kbd>9</kbd> tieni o scarta <kbd>Clic destro</kbd> scarta subito <kbd>S</kbd> solo questa <kbd>R</kbd> ritocca {#if store.canEdit}<kbd>C</kbd> ritaglia {/if}{#if shown.some((x) => x.r)}<kbd>A</kbd> aggiungi {/if}<kbd>Z</kbd> zoom <kbd>Invio</kbd> continua
        </span>
      {/if}
      <button class="end" onclick={() => open(sets.length)}><IconFinish />Concludi{discarded.length + saves.length ? ` (${fmtNum(discarded.length + saves.length)})` : ""}</button>
    {:else}
      {#if sets.length}<button onclick={() => open(sets.length - 1)}><IconBack />Indietro</button>{/if}
      {#if discarded.length || saves.length}
        <span class="num push">{[
          saves.length ? count(saves.length, "ritoccata da salvare", "ritoccate da salvare") : "",
          discarded.length ? `${count(discarded.length, "file", "file")} da scartare, ${fmtSize(bytes)}` : "",
        ].filter(Boolean).join(", ")}</span>
        <button class="primary" onclick={finish} disabled={!!store.task}>
          {#if !discarded.length}<IconKeep />Salva{:else if saves.length}<IconTrash />Salva e sposta nel Cestino{:else}<IconTrash />Sposta nel Cestino{/if}
        </button>
      {:else}
        <button class="primary push" onclick={() => store.closeUnmess()}><IconBack />Torna alle foto</button>
      {/if}
    {/if}
  </footer>
</section>
{#if editing !== null && set}
  <RetouchDialog
    photo={set.shots[editing].file}
    edit={retouched[current].get(set.shots.length + editing)?.edit ?? NO_EDIT}
    suggestion={set.proposal?.shot === editing ? set.proposal.edit : undefined}
    onclose={() => (editing = null)}
    onsave={saveEdit}
  />
{/if}
{#if filters}
  <UnmessDialog photos={store.unmessIds.length} onclose={() => (filters = false)} onstart={(o) => store.runUnmess(o)} />
{/if}

<style>
  section { height: 100%; display: grid; grid-template-columns: minmax(0, 1fr); grid-template-rows: auto minmax(0, 1fr) auto; }
  header { display: flex; justify-content: space-between; align-items: center; gap: 16px; padding: 12px 20px; min-height: 68px; border-bottom: 1px solid var(--line); }
  .title { min-width: 0; }
  .tools { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; justify-content: flex-end; }
  .work { display: grid; grid-template-rows: minmax(0, 1fr) auto; min-height: 0; }
  .stage { display: grid; min-width: 0; gap: 8px; padding: 8px; min-height: 0; overflow: auto; }
  .film { display: flex; align-items: center; gap: 6px; padding: 4px 8px 8px; overflow-x: auto; }
  .cell { position: relative; width: 84px; height: 64px; padding: 0; overflow: hidden; flex: none; border: 2px solid var(--drop); }
  .cell:hover { border-color: var(--accent); }
  .cell:not(:hover)::after { content: ""; position: absolute; inset: 0; background: linear-gradient(to top right, transparent 48.5%, var(--drop) 48.5% 51.5%, transparent 51.5%), #0009; }
  .review { overflow: auto; padding: 20px; display: grid; align-content: start; gap: 12px; }
  .review > p { max-width: 70ch; }
  .review ul { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(120px, 1fr)); gap: 6px; }
  .review li { position: relative; aspect-ratio: 4 / 3; overflow: hidden; border-radius: 4px; }
  footer { display: flex; align-items: center; gap: 10px; padding: 12px 20px; border-top: 1px solid var(--line); background: var(--panel); min-height: 60px; }
  .keys { margin-left: auto; font-size: 13px; white-space: nowrap; overflow: hidden; min-width: 0; }
  .push { margin-left: auto; }
  kbd { font: inherit; font-size: 12px; border: 1px solid var(--line); border-radius: 4px; padding: 0 5px; margin-left: 8px; background: var(--raised); color: var(--ink); }
  kbd + kbd { margin-left: 0; }
  .bad { color: var(--bad); }
  @media (max-width: 1400px) { .keys { display: none; } .keys + .end { margin-left: auto; } }
</style>
