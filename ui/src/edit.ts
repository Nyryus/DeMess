import type { Draft, Edit } from "./api";

/** Una versione ritoccata di una foto: nata da `edit`, oppure salvata da Microsoft Foto. */
export type Version = { edit: Edit; draft?: Draft };

export const NO_EDIT: Edit = { turns: 0, angle: 0, x: 0.5, y: 0.5, w: 1, h: 1 };

/** Dimensioni di una foto dopo i quarti di giro. */
export const turnedSize = (turns: number, w: number, h: number) => (turns % 2 ? { w: h, h: w } : { w, h });

/** Riporta il riquadro dentro la foto. Come `Edit::fitted` nel motore: `aspect` è quello della foto già girata. */
export function fitted(e: Edit, aspect: number): Edit {
  const [s, c] = [Math.abs(Math.sin((e.angle * Math.PI) / 180)), Math.abs(Math.cos((e.angle * Math.PI) / 180))];
  const [ex, ey] = [e.w * c + (e.h / aspect) * s, e.w * aspect * s + e.h * c];
  const k = Math.min(1, 1 / Math.max(ex, ey));
  const put = (v: number, half: number) => Math.min(1 - half, Math.max(half, v));
  return { ...e, x: put(e.x, (ex * k) / 2), y: put(e.y, (ey * k) / 2), w: e.w * k, h: e.h * k };
}

/** Mette il centro del riquadro nell'origine. `k` è quanti pixel dello schermo vale un pixel di `size`. */
export function transform(e: Edit, size: { w: number; h: number }, k: number) {
  const t = turnedSize(e.turns, size.w, size.h);
  return `rotate(${e.angle}deg) translate(${(0.5 - e.x) * t.w * k}px, ${(0.5 - e.y) * t.h * k}px) rotate(${e.turns * 90}deg) translate(-50%, -50%)`;
}

/** Cosa cambia rispetto all'originale, in parole. */
export function describe({ edit: e, draft }: Version) {
  if (draft) return ["Ritoccata in Microsoft Foto"];
  const out = [];
  if (e.turns) out.push(`Girata di ${e.turns === 3 ? "90° a sinistra" : `${e.turns * 90}°`}`);
  if (Math.abs(e.angle) >= 0.05) out.push(`Raddrizzata di ${Math.abs(e.angle).toFixed(1).replace(".", ",")}°`);
  // Raddrizzando si perde sempre un po' di bordo: è un ritaglio solo se si vede.
  if (e.w * e.h < 0.75) out.push("Ritagliata");
  return out;
}
