<script lang="ts">
  import { photoUrl, type Meta } from "./api";
  import { IconCloud, IconNoPreview, IconVideo } from "./icons";
  let {
    origin,
    id,
    hash,
    name,
    meta,
  }: { origin: "lib" | "plan"; id: number; hash: string; name: string; meta: Meta } = $props();
  let failed = $state(false);

  /** Una miniatura uscita dallo schermo prima di arrivare non serve più: si annulla, e non fa aspettare le altre. */
  const cancel = (img: HTMLImageElement) => () => img.removeAttribute("src");
</script>

{#if failed || meta.cloud_only}
  <span class="none">{#if meta.cloud_only}<IconCloud />{:else}<IconNoPreview />{/if}<span class="clip">{name}</span><span class="dim">{meta.cloud_only ? "solo nel cloud" : "senza anteprima"}</span></span>
{:else}
  <img src={photoUrl("thumb", origin, id, hash)} alt={name} draggable="false" decoding="async" loading="lazy" onerror={() => (failed = true)} {@attach cancel} />
{/if}
{#if meta.kind === "video"}<span class="tag"><IconVideo />Video</span>{/if}

<style>
  img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .none { width: 100%; height: 100%; display: grid; align-content: center; justify-items: center; gap: 2px; padding: 8px; font-size: 12px; text-align: center; background: var(--panel); }
  .none > :global(.lucide) { width: 20px; height: 20px; color: var(--dim); }
  .none .clip { max-width: 100%; }
  .tag { display: flex; align-items: center; gap: 3px; position: absolute; right: 5px; bottom: 5px; font-size: 11px; line-height: 1; padding: 3px 5px; border-radius: 3px; background: #000a; color: #fff; }
  .tag > :global(.lucide) { width: 10px; height: 10px; fill: currentColor; }
</style>
