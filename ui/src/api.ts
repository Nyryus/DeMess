import { convertFileSrc, invoke } from "@tauri-apps/api/core";

export interface Meta {
  kind: "photo" | "video";
  taken: number | null;
  date_source: "exif" | "video" | "takeout" | "file_name" | "file_time" | null;
  exact_time: boolean;
  conflicting_date: number | null;
  lat: number | null;
  lon: number | null;
  place: string | null;
  camera: string | null;
  width: number;
  height: number;
  keywords: string[];
  rating: number | null;
  cloud_only: boolean;
}
export interface Photo {
  id: number;
  rel: string;
  album: string;
  name: string;
  size: number;
  hash: string;
  meta: Meta;
}
export type Origin = "lib" | "plan";
/** Una foto da mostrare in grande: della libreria o tra quelle da aggiungere. */
export type Viewable = Pick<Photo, "id" | "name" | "size" | "hash" | "meta" | "album"> & { origin?: Origin };
export interface Album {
  path: string;
  photos: number;
  videos: number;
  from: number | null;
  to: number | null;
  /** La foto più vecchia. */
  cover: Photo | null;
}
export interface PlanItem {
  path: string;
  name: string;
  lib_id: number | null;
  album: string | null;
  size: number;
  hash: string;
  meta: Meta;
  /** Copia identica: percorso nella libreria, oppure tra le foto che si stanno aggiungendo. */
  duplicate_of: string | null;
  /** La foto già in libreria. Senza `duplicate_of` il file è diverso ma l'immagine è la stessa. */
  existing: Photo | null;
}
export interface Candidate {
  album: string;
  is_new: boolean;
  score: number;
  reasons: string[];
}
export interface Group {
  kind: "event" | "trip" | "folder" | "misc" | "undated" | "whatsapp" | "screenshots";
  items: number[];
  from: number | null;
  to: number | null;
  place: string | null;
  uncertain: boolean;
  candidates: Candidate[];
}
export interface Plan {
  items: PlanItem[];
  /** Le foto divise per data e luogo. */
  groups: Group[];
  /** Le stesse foto nelle cartelle da cui arrivano. Vuoto se non è stata aggiunta una cartella. */
  kept: Group[];
  errors: string[];
  can_move: boolean;
  cancelled: boolean;
}
export interface ApplyReport {
  batch: number | null;
  copied: number;
  moved: number;
  errors: string[];
  cancelled: boolean;
}
export interface HistoryEntry {
  id: number;
  at: number;
  label: string;
  files: number;
  undone: boolean;
}
export interface ScanReport {
  added: number;
  removed: number;
  total: number;
  errors: string[];
  cancelled: boolean;
}
export interface Progress {
  phase: string;
  done: number;
  total: number;
}
/** Uno scatto: la foto e i file che la seguono, come RAW e video della Live Photo. */
export interface Shot {
  file: Photo;
  others: Photo[];
  notes: string[];
  /** Proposta di partenza: scartarla. */
  drop: boolean;
}
/** Rotazione e ritaglio, come `Edit` nel motore: un riquadro inclinato dentro la foto già girata di `turns`. */
export interface Edit {
  turns: number;
  /** Gradi in senso orario. */
  angle: number;
  x: number;
  y: number;
  w: number;
  h: number;
}
/** Copia di lavoro di una foto, salvata da Microsoft Foto. `id` è quello della foto di partenza. */
export interface Draft {
  id: number;
  hash: string;
  width: number;
  height: number;
}
/** Una versione ritoccata da salvare: rotazione e ritaglio, o l'impronta della copia salvata da Foto. */
export interface RetouchRequest {
  id: number;
  version: { edit: Edit } | { draft: string };
}
export interface RetouchReport {
  batch: number | null;
  /** `request` è la posizione della richiesta, `id` la foto nuova. */
  saved: { request: number; id: number }[];
  errors: string[];
  cancelled: boolean;
}
export interface SimilarSet {
  kind: "copies" | "similar";
  shots: Shot[];
  best: number;
  /** Versione ritoccata di una delle foto. Il file nasce solo se la si salva. */
  proposal: { shot: number; edit: Edit; notes: string[] } | null;
}
export interface Unmess {
  sets: SimilarSet[];
  compared: number;
  undated: number;
  unreadable: number;
  /** Gruppi già decisi, che non vengono mostrati. */
  settled: number;
  cancelled: boolean;
}
export interface UnmessOptions {
  minutes: number;
  level: "strict" | "normal" | "wide";
  undated: boolean;
  /** Tiene conto delle scelte già fatte. Se no, dimentica quelle sulle foto in cui si cerca. */
  remember: boolean;
  /** Propone anche versioni ritoccate. */
  retouch: boolean;
}
/** La decisione su un gruppo, da ricordare per le ricerche successive. */
export interface Choice {
  copies: boolean;
  kept: number[];
  dropped: number[];
}
export interface DiscardReport {
  batch: number | null;
  discarded: number;
  bytes: number;
  errors: string[];
  cancelled: boolean;
}
export interface ConvertOptions {
  target: "jxl" | "jpg" | "png";
  quality: number;
  keep: boolean;
}
export interface ConvertReport {
  batch: number | null;
  converted: number;
  exact: number;
  before: number;
  after: number;
  larger: number;
  skipped: string[];
  cancelled: boolean;
}
export type Mode = "copy" | "move";

/** Dove si aprono le foto: finestra di DeMess, programma predefinito di Windows o un altro. */
export type ViewerChoice = { mode: "internal" } | { mode: "system" } | { mode: "app"; path: string };
export interface Sort {
  by: "date" | "name" | "size";
  desc: boolean;
}

export const api = {
  viewer: () => invoke<ViewerChoice>("viewer"),
  setViewer: (viewer: ViewerChoice) => invoke<void>("set_viewer", { viewer }),
  openExternal: (origin: Origin, id: number, sort: Sort) => invoke<void>("open_external", { origin, id, sort }),
  version: () => invoke<string>("version"),
  /** Numero della versione più recente, o `null` se quella in uso è l'ultima. */
  checkUpdate: () => invoke<string | null>("check_update"),
  /** Se riesce l'app si chiude e si riapre aggiornata. `false` se è stato interrotto. */
  installUpdate: () => invoke<boolean>("install_update"),
  start: () => invoke<{ open: string | null; recent: string[] }>("start"),
  open: (path: string) => invoke<string>("open_library", { path }),
  scan: () => invoke<ScanReport>("scan"),
  albums: () => invoke<Album[]>("albums"),
  photos: (album: string | null) => invoke<Photo[]>("photos", { album }),
  analyzePaths: (paths: string[]) => invoke<Plan>("analyze_paths", { paths }),
  analyzeLibrary: (ids: number[]) => invoke<Plan>("analyze_library", { ids }),
  apply: (chosen: { item: number; album: string }[], mode: Mode) =>
    invoke<ApplyReport>("apply_plan", { chosen, mode }),
  discard: () => invoke<void>("discard_plan"),
  move: (ids: number[], album: string) => invoke<ApplyReport>("move_to_album", { ids, album }),
  unmess: (ids: number[], options: UnmessOptions) => invoke<Unmess>("unmess", { ids, options }),
  rememberChoices: (choices: Choice[]) => invoke<void>("remember_choices", { choices }),
  retouch: (requests: RetouchRequest[]) => invoke<RetouchReport>("retouch", { requests }),
  /** C'è l'editor di Microsoft Foto? */
  canEdit: () => invoke<boolean>("can_edit"),
  openEditor: (id: number, edit: Edit, restart: boolean) => invoke<void>("open_editor", { id, edit, restart }),
  drafts: (ids: number[]) => invoke<Draft[]>("drafts", { ids }),
  trash: (ids: number[]) => invoke<DiscardReport>("discard", { ids }),
  convert: (ids: number[], options: ConvertOptions) => invoke<ConvertReport>("convert", { ids, options }),
  createAlbum: (name: string) => invoke<{ album: string; batch: number }>("create_album", { name }),
  deleteAlbum: (album: string) => invoke<number>("delete_album", { album }),
  renameAlbum: (from: string, to: string) => invoke<void>("rename_album", { from, to }),
  /** Sposta una cartella dentro `into`, vuoto per la cartella principale. */
  moveAlbum: (album: string, into: string) => invoke<{ album: string; batch: number }>("move_album", { album, into }),
  history: () => invoke<HistoryEntry[]>("history"),
  undo: (batch: number) => invoke<{ restored: number; skipped: string[] }>("undo", { batch }),
  cancel: () => invoke<void>("cancel"),
  reveal: (rel: string) => invoke<void>("reveal", { rel }),
  revealPhoto: (origin: Origin, id: number) => invoke<void>("reveal_photo", { origin, id }),
};

/** Indirizzo di una miniatura o anteprima. L'impronta evita di riusare immagini vecchie. */
export function photoUrl(size: "thumb" | "preview" | "full", origin: Origin | "draft", id: number, hash: string) {
  return `${convertFileSrc("", "photo")}${size}/${origin}/${id}?${hash}`;
}
