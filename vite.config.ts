import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

export default defineConfig({
  root: "ui",
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 5173, strictPort: true },
  // Le licenze delle librerie usate nell'interfaccia viaggiano con l'app.
  build: { target: "es2022", outDir: "dist", emptyOutDir: true, license: { fileName: "licenze.md" } },
});
