<script lang="ts">
  import { photoUrl, type Photo } from "./api";
  import { transform, turnedSize, type Version } from "./edit";

  /** Una foto come verrebbe ritoccata, senza che il file esista. Occupa tutto lo spazio che ha. */
  let { photo, version, size = "preview" }: { photo: Photo; version: Version; size?: "thumb" | "preview" } = $props();

  const edit = $derived(version.edit);
  const src = $derived(version.draft ? photoUrl(size, "draft", photo.id, version.draft.hash) : photoUrl(size, "lib", photo.id, photo.hash));

  let box = $state({ w: 0, h: 0 });
  let natural = $state({ w: 0, h: 0 });
  /** L'indirizzo che non si è potuto caricare: dopo un nuovo salvataggio si riprova. */
  let failed = $state("");

  const frame = $derived.by(() => {
    const t = turnedSize(edit.turns, natural.w, natural.h);
    const k = Math.min(box.w / (edit.w * t.w), box.h / (edit.h * t.h)) || 0;
    return { k, w: edit.w * t.w * k, h: edit.h * t.h * k };
  });
</script>

<div class="box" bind:clientWidth={box.w} bind:clientHeight={box.h}>
  {#if failed === src}
    <p class="dim">Anteprima non disponibile</p>
  {:else}
    <div class="frame" style:width={`${frame.w}px`} style:height={`${frame.h}px`}>
      <img
        {src}
        alt={`${photo.name}, ritoccata`}
        draggable="false"
        style:width={`${natural.w * frame.k}px`}
        style:height={`${natural.h * frame.k}px`}
        style:transform={transform(edit, natural, frame.k)}
        onload={(e) => {
          const i = e.currentTarget as HTMLImageElement;
          natural = { w: i.naturalWidth, h: i.naturalHeight };
        }}
        onerror={() => (failed = src)}
      />
    </div>
  {/if}
</div>

<style>
  .box { position: absolute; inset: 0; display: grid; place-items: center; overflow: hidden; }
  .frame { position: relative; overflow: hidden; }
  img { position: absolute; left: 50%; top: 50%; max-width: none; transform-origin: 0 0; user-select: none; }
</style>
