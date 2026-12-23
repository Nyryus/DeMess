<script lang="ts">
  import { IconAddFolder, IconAlbum } from "./icons";
  import { store } from "./store.svelte";

  /** Campo per scegliere un album esistente o scriverne uno nuovo. */
  let {
    value,
    onpick,
    label = "Album di destinazione",
    autofocus = false,
    also = [],
  }: { value: string; onpick: (album: string) => void; label?: string; autofocus?: boolean; also?: string[] } = $props();

  // svelte-ignore state_referenced_locally
  let text = $state(value);
  let open = $state(false);
  let typed = $state(false);
  let cursor = $state(-1);
  let input: HTMLInputElement;
  const id = $props.id();

  $effect(() => {
    text = value;
  });
  $effect(() => {
    if (autofocus) input.focus();
  });

  const names = $derived([...new Set([...also, ...store.albums.map((a) => a.path).filter(Boolean)])]);
  const matches = $derived.by(() => {
    const q = typed ? text.trim().toLowerCase() : "";
    return names.filter((n) => n.toLowerCase().includes(q)).slice(0, 40);
  });
  const isNew = $derived(!!text.trim() && !names.some((n) => n.toLowerCase() === text.trim().toLowerCase()));

  function choose(v: string) {
    v = v.trim().replaceAll("\\", "/");
    open = false;
    typed = false;
    cursor = -1;
    if (v) onpick(v);
    text = v || value;
  }
  function key(e: KeyboardEvent) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      open = true;
      const n = matches.length;
      if (n) cursor = (cursor + (e.key === "ArrowDown" ? 1 : n) + (cursor < 0 && e.key === "ArrowUp" ? 1 : 0)) % n;
      e.preventDefault();
    } else if (e.key === "Enter") {
      choose(cursor >= 0 ? matches[cursor] : text);
      e.preventDefault();
    } else if (e.key === "Escape" && open) {
      open = false;
      text = value;
      // Chiude solo l'elenco, non la finestra che lo contiene.
      e.preventDefault();
      e.stopPropagation();
    }
  }
</script>

<div class="picker">
  <input
    type="text"
    role="combobox"
    aria-label={label}
    aria-expanded={open}
    aria-controls={id}
    spellcheck="false"
    placeholder="Scrivi o scegli un album"
    bind:this={input}
    bind:value={text}
    onfocus={() => { open = true; input.select(); }}
    oninput={() => { typed = true; open = true; cursor = -1; }}
    onblur={() => { if (open) choose(text); }}
    onkeydown={key}
  />
  {#if open && (matches.length || (typed && isNew))}
    <ul {id} role="listbox">
      {#if typed && isNew}
        <li role="option" aria-selected={cursor < 0} class={{ on: cursor < 0 }} onpointerdown={(e) => { e.preventDefault(); choose(text); }}>
          <IconAddFolder />Crea «{text.trim()}»
        </li>
      {/if}
      {#each matches as m, i (m)}
        <li role="option" aria-selected={cursor === i} class={{ on: cursor === i }} onpointerdown={(e) => { e.preventDefault(); choose(m); }}><IconAlbum />{m}</li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .picker { position: relative; min-width: 0; }
  ul { position: absolute; z-index: 20; left: 0; right: 0; top: calc(100% + 2px); margin: 0; padding: 4px; list-style: none; max-height: 240px; overflow: auto; background: var(--raised); border: 1px solid var(--line); border-radius: var(--radius); box-shadow: 0 10px 30px #0007; }
  li { display: flex; gap: 8px; padding: 6px 8px; border-radius: 4px; cursor: pointer; overflow-wrap: anywhere; }
  li > :global(.lucide) { margin-top: 2px; opacity: 0.7; }
  li:hover, li.on { background: color-mix(in srgb, var(--accent) 22%, transparent); }
</style>
