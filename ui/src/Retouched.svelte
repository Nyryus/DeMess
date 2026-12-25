<script lang="ts">
  import { photoUrl, type Edit, type Photo } from "./api";
  import { transform, turnedSize } from "./edit";

  /** Una foto come verrebbe ritoccata, senza che il file esista. Occupa tutto lo spazio che ha. */
  let { photo, edit, size = "preview" }: { photo: Photo; edit: Edit; size?: "thumb" | "preview" } = $props();

  let box = $state({ w: 0, h: 0 });
  let natural = $state({ w: 0, h: 0 });
  let failed = $state(false);

  const frame = $derived.by(() => {
    const t = turnedSize(edit.turns, natural.w, natural.h);
    const k = Math.min(box.w / (edit.w * t.w), box.h / (edit.h * t.h)) || 0;
    return { k, w: edit.w * t.w * k, h: edit.h * t.h * k };
  });
</script>

<div class="box" bind:clientWidth={box.w} bind:clientHeight={box.h}>
  {#if failed}
    <p class="dim">Anteprima non disponibile</p>
  {:else}
    <div class="frame" style:width={`${frame.w}px`} style:height={`${frame.h}px`}>
      <img
        src={photoUrl(size, "lib", photo.id, photo.hash)}
        alt={`${photo.name}, ritoccata`}
        draggable="false"
        style:width={`${natural.w * frame.k}px`}
        style:height={`${natural.h * frame.k}px`}
        style:transform={transform(edit, natural, frame.k)}
        onload={(e) => {
          const i = e.currentTarget as HTMLImageElement;
          natural = { w: i.naturalWidth, h: i.naturalHeight };
        }}
        onerror={() => (failed = true)}
      />
    </div>
  {/if}
</div>

<style>
  .box { position: absolute; inset: 0; display: grid; place-items: center; overflow: hidden; }
  .frame { position: relative; overflow: hidden; }
  img { position: absolute; left: 50%; top: 50%; max-width: none; transform-origin: 0 0; user-select: none; }
</style>
