// Le date arrivano come ora locale dello scatto salvata in UTC: si mostrano senza convertirle.
const opts = (o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat("it-IT", { ...o, timeZone: "UTC" });
const day = opts({ day: "numeric", month: "long", year: "numeric" });
const month = opts({ month: "long", year: "numeric" });
const time = opts({ hour: "2-digit", minute: "2-digit" });
const local = new Intl.DateTimeFormat("it-IT", { dateStyle: "medium", timeStyle: "short" });

const d = (ts: number) => new Date(ts * 1000);
export const fmtDay = (ts: number) => day.format(d(ts));
export const fmtMonth = (ts: number) => {
  const s = month.format(d(ts));
  return s[0].toUpperCase() + s.slice(1);
};
const seconds = opts({ hour: "2-digit", minute: "2-digit", second: "2-digit" });
export const fmtSeconds = (ts: number) => seconds.format(d(ts));
export const fmtTime = (ts: number) => time.format(d(ts));
/** Per gli istanti veri, come quelli della cronologia. */
export const fmtMoment = (ts: number) => local.format(d(ts));
export const fmtRange = (a: number | null, b: number | null) =>
  a == null || b == null ? "" : day.formatRange(d(a), d(b));

const num = new Intl.NumberFormat("it-IT");
export const fmtNum = (n: number) => num.format(n);
export const count = (n: number, one: string, many: string) => `${fmtNum(n)} ${n === 1 ? one : many}`;

export function fmtSize(bytes: number) {
  const units = ["byte", "KB", "MB", "GB"];
  let i = 0;
  while (bytes >= 1000 && i < 3) {
    bytes /= 1000;
    i++;
  }
  return `${bytes.toLocaleString("it-IT", { maximumFractionDigits: bytes < 10 && i ? 1 : 0 })} ${units[i]}`;
}

export const leaf = (album: string) => album.split("/").at(-1)!;
/** La cartella che contiene un album; vuota per quella principale. */
export const parentOf = (album: string) => album.slice(0, Math.max(0, album.lastIndexOf("/")));
export const albumTitle = (album: string) => (album === "" ? "Da ordinare" : leaf(album));
