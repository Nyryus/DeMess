import type { Photo } from "./api";
import { parentOf } from "./format";

/** Pixel da percorrere prima che un clic diventi un trascinamento. */
const THRESHOLD = 6;
/** Fascia ai bordi degli elenchi di album in cui l'elenco scorre da solo. */
const EDGE = 40;

/**
 * Trascinamento di foto e cartelle sugli album, nella colonna di sinistra o tra le cartelle di quella
 * aperta. Riceve ogni elemento con `data-album`; scorrono da soli quelli con `data-albums`. Usa gli eventi del puntatore e non
 * il drag and drop di HTML: su Windows Tauri lo disattiva per ricevere i file trascinati da fuori.
 */
class Drag {
  photos = $state.raw<Photo[]>([]);
  /** La foto presa con il mouse: è quella che si vede accanto al puntatore. */
  lead = $state.raw<Photo | null>(null);
  /** La cartella presa con il mouse. Si trascinano foto oppure una cartella, mai insieme. */
  folder = $state<string | null>(null);
  active = $derived(this.lead !== null || this.folder !== null);
  x = $state(0);
  y = $state(0);
  /** Album sotto il puntatore, anche se le foto sono già lì. */
  over = $state<string | null>(null);
  ids = $derived(new Set(this.photos.map((p) => p.id)));
  /** Album che riceverebbe foto o cartella lasciandole adesso; vuoto per la cartella principale. */
  target = $derived.by(() => {
    const { over, folder } = this;
    if (over === null) return null;
    if (folder === null) return this.photos.some((p) => p.album !== over) ? over : null;
    return over === parentOf(folder) || over === folder || over.startsWith(`${folder}/`) ? null : over;
  });

  /** Da chiamare quando si preme il pulsante su una foto. `take` dice quali foto si portano via. */
  press(e: PointerEvent, lead: Photo, take: () => Photo[], drop: (photos: Photo[], album: string) => void) {
    let photos: Photo[];
    const start = () => {
      photos = this.photos = take();
      this.lead = lead;
    };
    this.#follow(e, start, (album) => drop(photos, album));
  }

  /** Da chiamare quando si preme il pulsante su una cartella. */
  pressFolder(e: PointerEvent, path: string, drop: (into: string) => void) {
    this.#follow(e, () => (this.folder = path), drop);
  }

  #follow(e: PointerEvent, start: () => void, drop: (album: string) => void) {
    // Con il dito si scorre.
    if (e.button !== 0 || e.pointerType === "touch") return;
    const [x0, y0] = [e.clientX, e.clientY];
    const off = new AbortController();
    const on = { signal: off.signal, capture: true };
    let started = false;
    let frame = 0;

    const clear = () => {
      cancelAnimationFrame(frame);
      this.photos = [];
      this.lead = null;
      this.folder = null;
      this.over = null;
      document.documentElement.classList.remove("dragging");
    };
    const finish = () => {
      off.abort();
      clear();
    };
    const move = (e: PointerEvent) => {
      // Il pulsante è stato rilasciato dove la finestra non poteva saperlo.
      if (!(e.buttons & 1)) return finish();
      [this.x, this.y] = [e.clientX, e.clientY];
      if (started || Math.hypot(e.clientX - x0, e.clientY - y0) < THRESHOLD) return;
      started = true;
      start();
      document.documentElement.classList.add("dragging");
      tick();
    };
    // A ogni fotogramma, perché l'elenco può scorrere sotto un puntatore fermo.
    const tick = () => {
      for (const list of document.querySelectorAll<HTMLElement>("[data-albums]")) {
        const r = list.getBoundingClientRect();
        if (this.x >= r.left && this.x < r.right) {
          const up = r.top + EDGE - this.y;
          const down = this.y - (r.bottom - EDGE);
          if (up > 0 && up < EDGE * 2) list.scrollTop -= up / 4;
          else if (down > 0 && list.dataset.albums !== "up") list.scrollTop += down / 4;
        }
      }
      const row = document.elementFromPoint(this.x, this.y)?.closest<HTMLElement>("[data-album]");
      this.over = row?.dataset.album ?? null;
      frame = requestAnimationFrame(tick);
    };

    window.addEventListener("pointermove", move, on);
    window.addEventListener(
      "pointerup",
      (e) => {
        if (e.button !== 0) return;
        if (started) {
          // Lasciare quello che si ha in mano non è un clic su quello che c'è sotto.
          const swallow = (e: Event) => (e.stopPropagation(), e.preventDefault());
          window.addEventListener("click", swallow, { capture: true, once: true });
          setTimeout(() => window.removeEventListener("click", swallow, true));
        }
        const { target } = this;
        finish();
        if (target !== null) drop(target);
      },
      on,
    );
    window.addEventListener("pointercancel", finish, on);
    // Senza cattura: interessa la finestra che perde il fuoco, non un pulsante al suo interno.
    window.addEventListener("blur", finish, { signal: off.signal });
    window.addEventListener(
      "keydown",
      (e) => {
        if (!this.active) return;
        // Con qualcosa in mano vale solo Esc: Canc o F5 agirebbero su altro.
        e.stopPropagation();
        e.preventDefault();
        // Si aspetta comunque il rilascio, che altrimenti aprirebbe la foto o la cartella.
        if (e.key === "Escape") clear();
      },
      on,
    );
  }
}

export const drag = new Drag();
