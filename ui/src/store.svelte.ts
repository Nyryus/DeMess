import { api, type Album, type Edit, type Photo, type RetouchReport, type RetouchRequest, type Viewable, type Plan, type Progress, type Sort, type Unmess, type UnmessOptions, type ViewerChoice } from "./api";
import { count, fmtSize, leaf } from "./format";

export type View = "library" | "plan" | "history" | "unmess" | "settings";

const names = new Intl.Collator("it", { numeric: true });

/** Una cartella dentro quella aperta. I numeri contano anche quello che sta più in fondo. */
export interface Subfolder {
  path: string;
  name: string;
  folders: number;
  items: number;
  cover: Photo | null;
}

class Store {
  root = $state<string | null>(null);
  recent = $state<string[]>([]);
  albums = $state.raw<Album[]>([]);
  /** Album aperto: vuoto per la cartella principale, `null` per tutte le foto. */
  album = $state<string | null>("");
  /** Cartelle chiuse nell'albero della colonna di sinistra. */
  closed = $state<Record<string, boolean>>({});
  /** Le cartelle dentro quella aperta. "Tutte le foto" non ne mostra. */
  subfolders = $derived.by(() => {
    if (this.album === null) return [];
    const prefix = this.album && `${this.album}/`;
    const found = new Map<string, Subfolder & { inner: Set<string> }>();
    for (const a of this.albums) {
      if (!a.path || !a.path.startsWith(prefix)) continue;
      const [name, inner] = a.path.slice(prefix.length).split("/");
      let f = found.get(name);
      if (!f) found.set(name, (f = { path: prefix + name, name, folders: 0, items: 0, cover: null, inner: new Set() }));
      if (inner) f.inner.add(inner);
      f.items += a.photos + a.videos;
      // Gli album arrivano in ordine di percorso: la copertina propria viene prima di quelle più in fondo.
      f.cover ??= a.cover;
    }
    return [...found.values()].map((f) => ({ ...f, folders: f.inner.size })).sort((a, b) => names.compare(a.name, b.name));
  });
  photos = $state.raw<Photo[]>([]);
  sort = $state<Sort>({ by: "date", desc: false, ...JSON.parse(localStorage.getItem("sort") ?? "{}") });
  /** Le foto dell'album aperto, nell'ordine scelto. */
  sorted = $derived.by(() => {
    const { by, desc } = this.sort;
    const way = desc ? -1 : 1;
    const name = (a: Photo, b: Photo) => names.compare(a.name, b.name);
    return [...this.photos].sort((a, b) => {
      if (by === "name") return way * name(a, b);
      if (by === "size") return way * (a.size - b.size) || name(a, b);
      // Chi non ha data resta in fondo in tutti e due i versi.
      const [x, y] = [a.meta.taken, b.meta.taken];
      if (x === null || y === null) return x === y ? name(a, b) : x === null ? 1 : -1;
      return way * (x - y || name(a, b));
    });
  });
  viewer = $state.raw<ViewerChoice>({ mode: "internal" });
  /** Si può ritoccare con Microsoft Foto. */
  canEdit = $state(false);
  view = $state<View>("library");
  /** Versione più recente da installare. */
  update = $state<string | null>(null);
  autoUpdate = $state(localStorage.getItem("autoUpdate") !== "no");
  plan = $state.raw<Plan | null>(null);
  unmess = $state.raw<Unmess | null>(null);
  unmessOptions = $state<UnmessOptions>({
    minutes: 10,
    level: "normal",
    undated: false,
    retouch: true,
    ...JSON.parse(localStorage.getItem("unmess") ?? "{}"),
    // Dimenticare le scelte vale per una ricerca sola.
    remember: true,
  });
  unmessIds: number[] = [];
  /** Operazione lunga in corso, con il testo da mostrare. */
  task = $state<string | null>(null);
  progress = $state.raw<Progress | null>(null);
  thumbs = $state.raw<Progress | null>(null);
  toast = $state<{ text: string; details?: string[]; error?: boolean; undo?: number | number[] } | null>(null);
  #timer: ReturnType<typeof setTimeout> | undefined;

  notify(text: string, extra: { details?: string[]; error?: boolean; undo?: number | number[] } = {}) {
    clearTimeout(this.#timer);
    this.toast = { text, ...extra };
    if (!extra.error && !extra.details?.length) this.#timer = setTimeout(() => (this.toast = null), 9000);
  }

  /** Esegue un'operazione lunga mostrando avanzamento ed errori. */
  async run<T>(label: string, f: () => Promise<T>): Promise<T | undefined> {
    if (this.task) return;
    this.task = label;
    this.progress = null;
    try {
      return await f();
    } catch (e) {
      this.notify(`Non riuscito: ${e}`, { error: true });
    } finally {
      this.task = null;
      this.progress = null;
    }
  }

  setAutoUpdate(on: boolean) {
    this.autoUpdate = on;
    localStorage.setItem("autoUpdate", on ? "yes" : "no");
  }
  async checkUpdate() {
    this.update = await api.checkUpdate();
  }
  async installUpdate() {
    await this.run("Preparo l'aggiornamento", api.installUpdate);
  }

  /** Nome della cartella principale. */
  get rootName() {
    return this.root?.split(/[\\/]/).filter(Boolean).at(-1) ?? this.root ?? "";
  }

  async refresh() {
    this.albums = await api.albums();
    if (this.album !== null && this.album !== "" && !this.albums.some((a) => a.path === this.album)) {
      this.album = "";
    }
    const album = this.album;
    const photos = await api.photos(album);
    // Nel frattempo può essere stato aperto un altro album.
    if (this.album === album) this.photos = photos;
  }

  async select(album: string | null) {
    this.view = "library";
    this.album = album;
    this.thumbs = null;
    if (album) this.reveal(album);
    const photos = await api.photos(album);
    if (this.album === album) this.photos = photos;
  }

  /** Apre nell'albero le cartelle che ne contengono una, perché si veda. */
  reveal(album: string) {
    album.split("/").forEach((_, i, parts) => (this.closed[parts.slice(0, i).join("/")] = false));
  }

  async open(path: string) {
    const ok = await this.run("Apro la cartella", async () => {
      this.root = await api.open(path);
      this.view = "library";
      this.plan = null;
      this.unmess = null;
      // Non tutte le foto: con decine di migliaia ci vorrebbe troppo.
      this.album = "";
      this.photos = [];
      this.thumbs = null;
      this.recent = [this.root, ...this.recent.filter((r) => r !== this.root)];
      await this.refresh();
      return true;
    });
    if (ok) await this.scan();
  }

  async scan() {
    // La prima lettura di una cartella grande dura minuti: intanto si mostra quello che c'è già.
    let live = true;
    const follow = async () => {
      while (live) {
        let pause = 500;
        if (this.progress?.phase === "read") {
          const start = performance.now();
          await this.refresh().catch(() => {});
          // Più l'elenco è lungo, meno spesso si aggiorna.
          pause = Math.max(3000, 10 * (performance.now() - start));
        }
        await new Promise((r) => setTimeout(r, pause));
      }
    };
    follow();
    const r = await this.run("Leggo la cartella", api.scan);
    live = false;
    if (!r) return;
    await this.refresh();
    if (r.errors.length) {
      this.notify(`${r.errors.length} elementi non sono stati letti`, { details: r.errors, error: true });
    }
  }

  async analyze(f: () => Promise<Plan>) {
    const plan = await this.run("Guardo date e luoghi delle foto", f);
    if (!plan || plan.cancelled) return;
    if (plan.items.length === 0) {
      this.notify("Qui non ci sono foto o video", { details: plan.errors });
      return;
    }
    this.toast = null;
    this.plan = plan;
    this.view = "plan";
  }

  /** Cerca copie e foto simili. Senza `ids` ripete la ricerca sulle stesse foto. */
  async runUnmess(options: UnmessOptions, ids = this.unmessIds) {
    const r = await this.run("Cerco le foto simili", () => api.unmess(ids, options));
    if (!r || r.cancelled) return;
    this.unmessIds = ids;
    this.unmessOptions = { ...options, remember: true };
    localStorage.setItem("unmess", JSON.stringify(this.unmessOptions));
    this.toast = null;
    this.unmess = r;
    this.view = "unmess";
  }
  closeUnmess() {
    this.unmess = null;
    this.view = "library";
  }

  setSort(sort: Sort) {
    this.sort = sort;
    localStorage.setItem("sort", JSON.stringify(sort));
  }
  /** Programma esterno che aprirebbe le foto, da mostrare sui pulsanti. */
  get externalName() {
    return this.viewer.mode === "app" ? programName(this.viewer.path) : "Windows";
  }
  #lastOpen = { id: "", at: 0 };
  async openExternal(p: Viewable) {
    const origin = p.origin ?? "lib";
    const id = `${origin}/${p.id}`;
    // Un doppio clic non deve aprire due finestre.
    const now = Date.now();
    if (this.#lastOpen.id === id && now - this.#lastOpen.at < 1500) return;
    this.#lastOpen = { id, at: now };
    try {
      await api.openExternal(origin, p.id, { ...this.sort });
    } catch (e) {
      this.notify(`Non si apre: ${e}`, { error: true });
    }
  }

  /** Crea una cartella vuota e ne restituisce il percorso. L'album aperto e le foto scelte restano com'erano. */
  async createAlbum(name: string) {
    const r = await this.run("Creo la cartella", async () => {
      const r = await api.createAlbum(name);
      await this.refresh();
      return r;
    });
    if (r) this.notify(`Creata la cartella «${r.album}»`, { undo: r.batch });
    return r?.album;
  }

  /** Cancella una cartella, se è vuota. */
  async deleteAlbum(album: string) {
    const batch = await this.run("Cancello la cartella", async () => {
      try {
        return await api.deleteAlbum(album);
      } finally {
        await this.refresh();
      }
    });
    if (batch !== undefined) this.notify(`Cancellata la cartella «${album}»`, { undo: batch });
  }

  /** Sposta una cartella dentro un'altra, o in quella principale se `into` è vuoto. */
  async moveAlbum(from: string, into: string) {
    const r = await this.run("Sposto la cartella", async () => {
      try {
        const r = await api.moveAlbum(from, into);
        // L'album aperto e le cartelle chiuse seguono lo spostamento.
        const follow = (p: string) => (p === from || p.startsWith(`${from}/`) ? r.album + p.slice(from.length) : p);
        if (this.album) this.album = follow(this.album);
        this.closed = Object.fromEntries(Object.entries(this.closed).map(([p, shut]) => [follow(p), shut]));
        return r;
      } finally {
        await this.refresh();
      }
    });
    if (r) this.notify(`Cartella «${leaf(from)}» spostata ${into ? `in «${into}»` : "nella cartella principale"}`, { undo: r.batch });
  }

  /** Sposta le foto in un album. */
  async move(ids: number[], album: string) {
    const r = await this.run("Sposto", async () => {
      try {
        return await api.move(ids, album);
      } finally {
        await this.refresh();
      }
    });
    if (!r) return;
    const n = r.moved + r.copied;
    const text = count(n, "file spostato", "file spostati");
    if (r.errors.length) {
      this.notify(`${text}, ${r.errors.length} non riusciti`, { details: r.errors, error: true, undo: r.batch ?? undefined });
    } else if (n) {
      this.notify(`${text} in «${album}»`, { undo: r.batch ?? undefined });
    }
  }

  /** Apre una copia della foto nell'editor di Microsoft Foto. Dice se si è aperta. */
  async openEditor(id: number, edit: Edit, restart: boolean) {
    return this.run("Preparo la foto per Microsoft Foto", async () => {
      await api.openEditor(id, edit, restart);
      return true;
    });
  }

  /** Salva versioni ritoccate come file nuovi. Restituisce il resoconto solo se sono riuscite tutte. */
  async retouch(requests: RetouchRequest[]) {
    const r = await this.run("Salvo le foto ritoccate", async () => {
      const r = await api.retouch(requests);
      await this.refresh();
      return r;
    });
    if (!r) return;
    const text = count(r.saved.length, "foto ritoccata salvata", "foto ritoccate salvate");
    if (r.errors.length || r.cancelled) {
      const why = r.cancelled ? "interrotto prima di finire" : count(r.errors.length, "non riuscita", "non riuscite");
      this.notify(`${text}, ${why}. Nessuna foto è andata nel Cestino.`, { details: r.errors, error: true, undo: r.batch ?? undefined });
    } else {
      this.notify(text, { undo: r.batch ?? undefined });
    }
    return r;
  }

  /** Sposta le foto nel Cestino di Windows. Dice se qualcosa è cambiato. `saved` è il salvataggio appena fatto, da annullare insieme. */
  async trash(ids: number[], saved?: RetouchReport) {
    // L'elenco si aggiorna prima di accettare altri comandi: Canc premuto due volte non colpisce la stessa foto.
    const r = await this.run("Sposto nel Cestino", async () => {
      const r = await api.trash(ids);
      await this.refresh();
      return r;
    });
    if (!r) return false;
    const before = saved?.saved.length ? `${count(saved.saved.length, "foto ritoccata salvata", "foto ritoccate salvate")}, ` : "";
    const text = `${before}${count(r.discarded, "file spostato", "file spostati")} nel Cestino`;
    // Prima tornano gli originali, poi si tolgono le versioni ritoccate.
    const undo = [r.batch, saved?.batch].filter((b) => b != null);
    if (r.errors.length) {
      this.notify(`${text}, ${r.errors.length} non riusciti`, { details: r.errors, error: true, undo: undo.length ? undo : undefined });
    } else {
      this.notify(`${text}, ${fmtSize(r.bytes)}. Lo spazio si libera svuotandolo.`, { undo: undo.length ? undo : undefined });
    }
    return true;
  }

  async undo(batches: number | number[]) {
    const skipped = await this.run("Annullo", async () => {
      const out: string[] = [];
      try {
        for (const b of [batches].flat()) out.push(...(await api.undo(b)).skipped);
      } finally {
        await this.refresh();
      }
      return out;
    });
    if (!skipped) return;
    if (skipped.length) {
      this.notify(`Annullato, ma ${skipped.length} file sono rimasti dov'erano`, { details: skipped, error: true });
    } else {
      this.notify("Annullato: i file sono tornati com'erano");
    }
  }
}

export const programName = (path: string) => path.split(/[\\/]/).at(-1)!.replace(/\.exe$/i, "");

export const store = new Store();
