<script lang="ts">
  import { api, type ConvertOptions, type Photo } from "./api";
  import { count, fmtSize } from "./format";
  import { IconConvert } from "./icons";
  import { store } from "./store.svelte";

  let { photos, onclose }: { photos: Photo[]; onclose: () => void } = $props();

  const ext = (p: Photo) => p.name.split(".").at(-1)!.toLowerCase();
  const JPEG = ["jpg", "jpeg", "jpe", "jfif"];
  const RAW = ["dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf", "pef", "srw"];
  /** Formati che hanno già perso qualcosa: tenerne ogni pixel li ingrandirebbe e basta. */
  const LOSSY = ["heic", "heif", "hif", "avif", "webp"];

  const images = $derived(photos.filter((p) => p.meta.kind === "photo" && !p.meta.cloud_only && !RAW.includes(ext(p))));
  let target = $state<ConvertOptions["target"]>("jxl");
  let quality = $state(92);
  let keep = $state(false);
  // svelte-ignore state_referenced_locally
  if (images.length && images.every((p) => ext(p) === "jxl")) target = "jpg";

  const todo = $derived(
    images.filter((p) => (JPEG.includes(ext(p)) ? target === "jxl" : ext(p) !== target)),
  );
  const rows = $derived.by(() => {
    const jpeg = todo.filter((p) => JPEG.includes(ext(p)));
    const jxl = todo.filter((p) => ext(p) === "jxl");
    const lossy = todo.filter((p) => LOSSY.includes(ext(p)));
    const other = todo.length - jpeg.length - jxl.length - lossy.length;
    const out: [string, string][] = [];
    if (jpeg.length) out.push([`${count(jpeg.length, "JPG", "JPG")}`, "Circa il 20% in meno. Si può tornare al JPG di partenza, identico byte per byte."]);
    if (target === "jxl") {
      if (other) out.push([count(other, "PNG o simile", "PNG o simili"), "Senza perdere un pixel."]);
      if (lossy.length) out.push([count(lossy.length, "HEIC, AVIF o WebP", "HEIC, AVIF o WebP"), "Differenze invisibili a occhio. Se il file non diventa più piccolo resta com'è."]);
    } else if (target === "jpg") {
      if (jxl.length) out.push([count(jxl.length, "JXL", "JXL"), "Chi era nato da un JPG torna identico a prima. Gli altri usano la qualità qui sotto."]);
      if (other + lossy.length) out.push([count(other + lossy.length, "altra immagine", "altre immagini"), "Con la qualità qui sotto. Le parti trasparenti diventano bianche."]);
    } else if (todo.length) {
      out.push([count(todo.length, "immagine", "immagini"), "Senza perdere un pixel, ma i file diventano molto più grandi."]);
    }
    return out;
  });
  const left = $derived(photos.length - todo.length);

  async function start() {
    const ids = todo.map((p) => p.id);
    const options = { target, quality, keep };
    onclose();
    const r = await store.run("Converto e verifico", () => api.convert(ids, options));
    if (!r) return;
    await store.refresh();
    const saved = r.before - r.after;
    const parts = [count(r.converted, "foto convertita", "foto convertite")];
    if (r.converted && !options.keep && saved > 0) parts.push(`${fmtSize(saved)} in meno quando svuoti il Cestino`);
    else if (r.converted && saved < 0) parts.push(`${fmtSize(-saved)} in più`);
    if (r.larger) parts.push(`${count(r.larger, "lasciata", "lasciate")} com'${r.larger === 1 ? "era" : "erano"} perché più piccol${r.larger === 1 ? "a" : "e"} così`);
    if (r.skipped.length) parts.push(count(r.skipped.length, "non riuscita", "non riuscite"));
    if (r.cancelled) parts.push("interrotto");
    store.notify(parts.join(", "), { details: r.skipped, error: r.skipped.length > 0, undo: r.batch ?? undefined });
  }
  function modal(node: HTMLDialogElement) {
    node.showModal();
  }
</script>

<dialog {@attach modal} {onclose}>
  <form method="dialog" onsubmit={(e) => { e.preventDefault(); start(); }}>
    <h1>Converti {count(photos.length, "elemento", "elementi")}</h1>
    <div class="targets" role="radiogroup" aria-label="Formato">
      {#each [["jxl", "JPEG XL"], ["jpg", "JPG"], ["png", "PNG"]] as const as [id, name] (id)}
        <label class={{ on: target === id }}><input type="radio" name="target" value={id} bind:group={target} />{name}</label>
      {/each}
    </div>
    {#if rows.length}
      <ul>
        {#each rows as [what, how] (what)}<li><strong class="num">{what}</strong><span>{how}</span></li>{/each}
      </ul>
    {:else}
      <p>Qui non c'è niente da convertire in questo formato.</p>
    {/if}
    {#if left && rows.length}
      <p class="dim">{count(left, "altro resta com'è", "altri restano come sono")}: video, RAW, file solo nel cloud o già a posto.</p>
    {/if}
    {#if target === "jpg" && todo.length}
      <label class="line">Qualità
        <select bind:value={quality}>
          <option value={97}>Massima</option>
          <option value={92}>Alta</option>
          <option value={82}>Leggera</option>
        </select>
      </label>
    {/if}
    <fieldset>
      <legend>Gli originali</legend>
      <label><input type="radio" name="keep" value={false} bind:group={keep} /><span>Vanno nel Cestino<small>Solo dopo aver riletto e controllato ogni file nuovo.</small></span></label>
      <label><input type="radio" name="keep" value={true} bind:group={keep} /><span>Restano accanto ai file nuovi</span></label>
    </fieldset>
    {#if target === "jxl"}
      <p class="dim">Per vedere i JXL fuori da DeMess serve Windows 11 24H2 con l'estensione gratuita JPEG XL del Microsoft Store.</p>
    {/if}
    <div class="end">
      <button type="button" onclick={onclose}>Lascia così</button>
      <button class="primary" disabled={!todo.length || !!store.task}><IconConvert />{todo.length ? `Converti ${count(todo.length, "foto", "foto")}` : "Converti"}</button>
    </div>
  </form>
</dialog>

<style>
  dialog { width: min(520px, 92vw); max-height: 92vh; overflow: auto; border: 1px solid var(--line); border-radius: 10px; background: var(--panel); color: var(--ink); padding: 20px; }
  dialog::backdrop { background: #0009; }
  form { display: grid; gap: 14px; }
  .targets { display: grid; grid-template-columns: repeat(3, 1fr); border: 1px solid var(--line); border-radius: var(--radius); overflow: hidden; }
  .targets label { text-align: center; padding: 8px; cursor: pointer; }
  .targets label + label { border-left: 1px solid var(--line); }
  .targets .on { background: var(--accent); color: var(--on-accent, #fff); }
  .targets input { position: absolute; opacity: 0; }
  .targets label:has(:focus-visible) { outline: 2px solid var(--accent); outline-offset: -4px; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
  li { display: grid; grid-template-columns: 130px 1fr; gap: 12px; }
  fieldset { border: 0; margin: 0; padding: 0; display: grid; gap: 8px; }
  legend { padding: 0; margin-bottom: 8px; font-weight: 600; }
  fieldset label, .line { display: flex; gap: 10px; align-items: baseline; }
  small { display: block; color: var(--dim); font-size: 13px; }
  p { margin: 0; }
  fieldset input { accent-color: var(--accent); }
  .end { display: flex; justify-content: flex-end; gap: 8px; margin-top: 6px; }
</style>
