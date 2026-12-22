# DeMess

App Windows per mettere ordine in una grande cartella di foto.

- **Una cartella è una libreria, ogni sottocartella è un album.** DeMess apre una struttura esistente così com'è e la legge soltanto: indice e miniature stanno in `%LOCALAPPDATA%\com.nyryus.demess`.
- **Aggiungi** divide le foto in eventi in base a data e luogo, propone un album per ciascuno e spiega perché.
- **Niente si perde:** nessun file viene sovrascritto, ogni copia è riletta e confrontata, ogni operazione si annulla dalla Cronologia.

In arrivo: Unmess (foto simili scattate vicine nel tempo) e conversione da e verso JPEG XL.

## Installare

L'installatore è allegato a ogni esecuzione del workflow [Windows](../../actions/workflows/windows.yml), con il nome `DeMess-installatore`. Non è firmato: al primo avvio Windows mostra un avviso.

## Sviluppare

Servono [Rust](https://rustup.rs), Node 22, CMake e [NASM](https://www.nasm.us) nel `PATH`.

```
npm ci
npm run tauri dev          # app con ricarica automatica
npm run tauri build        # installatore in target/release/bundle/nsis
cargo test -p demess-core  # prove del motore
```

| Cartella | Contenuto |
| --- | --- |
| `crates/demess-core` | Motore: scansione, metadati, proposte, operazioni sui file. Non conosce l'interfaccia. |
| `src-tauri` | Finestra Tauri e comandi che collegano motore e interfaccia |
| `ui` | Interfaccia in Svelte |

I nomi dei luoghi vengono da [GeoNames](https://www.geonames.org) (CC BY 4.0).
