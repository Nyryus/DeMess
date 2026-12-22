// Scrive in tauri.conf.json la versione da compilare: maggiore e minore restano, l'ultimo numero è l'argomento.
import { readFileSync, writeFileSync } from "node:fs";

const file = new URL("../src-tauri/tauri.conf.json", import.meta.url);
const patch = process.argv[2];
if (!/^\d+$/.test(patch ?? "")) throw new Error(`Numero non valido: ${patch}`);

const config = JSON.parse(readFileSync(file, "utf8"));
const [major, minor] = config.version.split(".");
config.version = `${major}.${minor}.${patch}`;
writeFileSync(file, JSON.stringify(config, null, 2) + "\n");
console.log(`version=${config.version}`);
