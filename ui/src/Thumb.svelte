<script lang="ts">
  import { photoUrl, type Meta } from "./api";
  let {
    origin,
    id,
    hash,
    name,
    meta,
  }: { origin: "lib" | "plan"; id: number; hash: string; name: string; meta: Meta } = $props();
  let failed = $state(false);
</script>

{#if failed || meta.cloud_only}
  <span class="none"><span class="clip">{name}</span><span class="dim">{meta.cloud_only ? "solo nel cloud" : "senza anteprima"}</span></span>
{:else}
  <img src={photoUrl("thumb", origin, id, hash)} alt={name} draggable="false" decoding="async" loading="lazy" onerror={() => (failed = true)} />
{/if}
{#if meta.kind === "video"}<span class="tag">Video</span>{/if}

<style>
  img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .none { width: 100%; height: 100%; display: grid; align-content: center; padding: 8px; font-size: 12px; text-align: center; background: var(--panel); }
  .tag { position: absolute; right: 5px; bottom: 5px; font-size: 11px; line-height: 1; padding: 3px 5px; border-radius: 3px; background: #000a; color: #fff; }
</style>
