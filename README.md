# DeMess

App Windows per mettere ordine in una grande cartella di foto.

- **Una cartella è una libreria, ogni sottocartella è un album.** DeMess apre una struttura esistente così com'è e la legge soltanto: indice e miniature stanno in `%LOCALAPPDATA%\com.nyryus.demess`.
- **Aggiungi** divide le foto in eventi in base a data e luogo, propone un album per ciascuno e spiega perché. Se aggiungi una cartella puoi anche tenere le sue sottocartelle così come sono. Ogni foto si apre in grande, e da lì si sceglie dove metterla. Le foto che ci sono già, in qualunque album, vengono segnalate e lasciate fuori, anche se il file è stato ricompresso o convertito.
- **Cartelle dentro cartelle:** aprendone una si vedono in alto le cartelle che contiene e sotto le sue foto. All'avvio si parte dalla cartella principale.
- **Archivi grandi:** le miniature si preparano solo per l'album aperto, cominciando da quelle sullo schermo. Anche la prima lettura parte dall'album che stai guardando.
- **Sposta** foto e cartelle trascinandole su un album, nella colonna di sinistra o tra le cartelle di quella aperta. Le foto vanno una sola o tutta la selezione, una cartella va con tutto quello che contiene; lasciandola sul nome della libreria, in alto a sinistra, torna nella cartella principale. Fermandosi su un album chiuso si apre, Esc lascia tutto com'era.
- **Crea e cancella cartelle** con il tasto destro nella colonna di sinistra. Si cancella solo una cartella vuota davvero, senza nemmeno file nascosti.
- **DeMess,** la modalità che si apre con il pulsante omonimo, trova le copie identiche e le foto simili scattate vicine nel tempo, le affianca con lo zoom sincronizzato e suggerisce quale tenere. Le foto da tenere hanno il bordo verde, quelle da scartare rosso. Le scelte sui gruppi vengono ricordate per le ricerche successive. Gli scarti vanno nel Cestino di Windows; dove il Cestino non c'è, come sui dischi di rete, il file resta al suo posto.
- **Ritocca** nella modalità DeMess: se la foto consigliata è storta o le persone sono piccole, DeMess ne propone una versione raddrizzata o ritagliata, in più rispetto a quelle del gruppo. Si può correggere a mano, o partire da qualsiasi altra foto, con rotazione, zoom e forma del ritaglio. Diventa un file nuovo accanto all'originale solo se la si aggiunge. Queste proposte nascono sul PC, senza inviare foto a nessuno.
- **Ritocca con Microsoft Foto,** sempre dalla modalità DeMess: si apre l'editor di Windows, con tutti i suoi strumenti, su una copia di lavoro. Premendo «Salva» la versione ritoccata compare nel gruppo e le altre foto passano a «Scarta»: si possono rimettere tra quelle da tenere prima di concludere. L'originale non viene mai modificato. Le copie salvate ma non aggiunte restano per 30 giorni in `%LOCALAPPDATA%\com.nyryus.demess`. Gli strumenti di Foto sono di Microsoft: per alcuni può servire un account o l'invio dell'immagine a Microsoft.
- **Ordina e apri come vuoi:** le foto si dispongono per data, nome o dimensione. Si aprono in DeMess, nel visualizzatore predefinito di Windows o in un altro programma, a scelta nelle Impostazioni. Microsoft Foto segue lo stesso ordine; per data può differire dove la data di scatto è solo nel nome del file, perché Windows non la legge.
- **Elimina** (o il tasto Canc) sposta nel Cestino di Windows le foto selezionate, o quella aperta in grande. Come ogni altra operazione si annulla, anche dalla Cronologia.
- **Converti** passa le foto a JPEG XL e ritorno. Un JPG occupa circa il 20% in meno e torna identico byte per byte; PNG, TIFF e BMP conservano ogni pixel; HEIC e AVIF si leggono con le estensioni di Windows. L'originale va nel Cestino solo dopo aver riletto e controllato il file nuovo.
- **Niente si perde:** nessun file viene sovrascritto, ogni copia è riletta e confrontata, ogni operazione si annulla dalla Cronologia.

## Installare

Scarica il file `.exe` dall'[ultima release](../../releases/latest) e aprilo. Da lì in poi DeMess avvisa quando esce una versione nuova e si aggiorna da solo con un clic; l'avviso si può spegnere nelle Impostazioni. Non è firmato, quindi Windows può mostrare un avviso.

Ogni unione su `main` pubblica una nuova release. L'ultimo numero della versione cresce da solo; per passare, ad esempio, da 0.1 a 0.2 si cambia `version` in `src-tauri/tauri.conf.json`. L'installatore di una pull request è allegato alla sua esecuzione del workflow [Windows](../../actions/workflows/windows.yml). È compilato con meno ottimizzazioni, per fare prima: per usare l'app ogni giorno conviene la release. Se la pull request cambia solo l'interfaccia le prove del motore non partono; se cambia solo la documentazione non parte nulla.

## Sviluppare

Servono [Rust](https://rustup.rs), Node 22, CMake e [NASM](https://www.nasm.us) nel `PATH`. Su Windows, per compilare libjxl, anche il componente «Strumenti Clang per Windows» di Visual Studio.

```
npm ci
npm run tauri dev          # app con ricarica automatica
npm run tauri build        # installatore in target/release/bundle/nsis
cargo test -p demess-core  # prove del motore
cargo run --release -p demess-core --example groups -- <cartella>  # prova la modalità DeMess da riga di comando, senza modificare nulla
```

| Cartella | Contenuto |
| --- | --- |
| `crates/demess-core` | Motore: scansione, metadati, proposte, operazioni sui file. Non conosce l'interfaccia. |
| `src-tauri` | Finestra Tauri e comandi che collegano motore e interfaccia |
| `ui` | Interfaccia in Svelte |

JPEG XL usa [libjxl](https://github.com/libjxl/libjxl) (BSD). I volti si riconoscono con [rustface](https://github.com/atomashpolskiy/rustface) e il modello di [SeetaFace](https://github.com/seetaface/SeetaFaceEngine) (BSD). I nomi dei luoghi vengono da [GeoNames](https://www.geonames.org) (CC BY 4.0). Le icone sono di [Lucide](https://lucide.dev) (ISC).
