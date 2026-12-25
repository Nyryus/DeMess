import type { Photo } from "./api";

/** Pixel da percorrere prima che un clic diventi un trascinamento. */
const THRESHOLD = 6;
/** Fascia ai bordi dell'elenco degli album in cui l'elenco scorre da solo. */
const EDGE = 40;

/**
 * Trascinamento delle foto sugli album della colonna di sinistra. Usa gli eventi del puntatore e non
 * il drag and drop di HTML: su Windows Tauri lo disattiva per ricevere i file trascinati da fuori.
 */
class Drag {
  photos = $state.raw<Photo[]>([]);
  /** La foto presa con il mouse: è quella che si vede accanto al puntatore. */
  lead = $state.raw<Photo | null>(null);
  x = $state(0);
  y = $state(0);
  /** Album sotto il puntatore, anche se le foto sono già lì. */
  over = $state<string | null>(null);
  ids = $derived(new Set(this.photos.map((p) => p.id)));
  /** Album che riceverebbe le foto lasciandole adesso. */
  target = $derived(this.over !== null && this.photos.some((p) => p.album !== this.over) ? this.over : null);

  /** Da chiamare quando si preme il pulsante su una foto. `take` dice quali foto si portano via. */
  press(e: PointerEvent, lead: Photo, take: () => Photo[], drop: (photos: Photo[], album: string) => void) {
    // Con il dito si scorre la griglia.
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
      this.photos = take();
      this.lead = lead;
      document.documentElement.classList.add("dragging");
      tick();
    };
    // A ogni fotogramma, perché l'elenco può scorrere sotto un puntatore fermo.
    const tick = () => {
      const list = document.querySelector("[data-albums]");
      if (list) {
        const r = list.getBoundingClientRect();
        if (this.x >= r.left && this.x < r.right) {
          const up = r.top + EDGE - this.y;
          const down = this.y - (r.bottom - EDGE);
          if (up > 0 && up < EDGE * 2) list.scrollTop -= up / 4;
          else if (down > 0) list.scrollTop += down / 4;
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
          // Lasciare le foto non è un clic su quello che c'è sotto.
          const swallow = (e: Event) => (e.stopPropagation(), e.preventDefault());
          window.addEventListener("click", swallow, { capture: true, once: true });
          setTimeout(() => window.removeEventListener("click", swallow, true));
        }
        const { photos, target } = this;
        finish();
        if (target !== null) drop(photos, target);
      },
      on,
    );
    window.addEventListener("pointercancel", finish, on);
    // Senza cattura: interessa la finestra che perde il fuoco, non un pulsante al suo interno.
    window.addEventListener("blur", finish, { signal: off.signal });
    window.addEventListener(
      "keydown",
      (e) => {
        if (!this.lead) return;
        // Con le foto in mano vale solo Esc: Canc o F5 agirebbero su altro.
        e.stopPropagation();
        e.preventDefault();
        // Si aspetta comunque il rilascio, che altrimenti aprirebbe la foto.
        if (e.key === "Escape") clear();
      },
      on,
    );
  }
}

export const drag = new Drag();
