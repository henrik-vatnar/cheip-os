# Migliora un'app di Cheip OS, o fanne una nuova, con Claude

Non hai mai scritto codice? Va bene. Gran parte di Cheip OS è nata così:
una persona che decide cosa deve fare l'app e la prova, e Claude (un'AI che
scrive codice) che scrive il codice. Questa guida ti porta da "Novagram
dovrebbe fare questo" o "a Cheip OS serve un'app per Reddit" a una pull
request che il proprietario può controllare e mettere nel prossimo
aggiornamento.

**Quanto ci vuole:** una sera per una piccola modifica a un'app esistente,
giorni per un'app nuova. Il codice lo scrive Claude. Tu dici cosa vuoi,
guardi gli screenshot, provi e dici sì o no.

**Cosa non rischi mai:** niente qui tocca il tuo telefono. Tutto si
compila e si controlla sul computer e su GitHub. Il proprietario controlla
ogni modifica prima che arrivi sul telefono di qualcuno.

[English](APPS-WITH-CLAUDE.md)

---

## Cosa ti serve

- **Un computer** con Linux, macOS, oppure Windows con WSL2 (Ubuntu dentro
  Windows). Claude ti può guidare nell'installazione di WSL2.
- **Claude**, con [Claude Code](https://claude.com/claude-code): la
  versione di Claude che esegue comandi e modifica file sul tuo computer.
- **Un account GitHub** (gratis).
- Un telefono con Cheip OS aiuta a provare il risultato, ma non serve: gli
  screenshot si fanno sul computer.

Il repository ha un file `CLAUDE.md` nella cartella principale. Claude Code
lo legge da solo: le regole delle app (Rust e Slint, colori Material,
velocità sui telefoni da 1 GB, testi da tradurre, nessuna chiave nel
codice) le conosce già quando inizi.

---

## Passo 1. La tua copia di Cheip OS

Su GitHub apri
[cheipstudio-cmyk/cheip-os](https://github.com/cheipstudio-cmyk/cheip-os)
e premi **Fork**. Poi apri Claude Code in una cartella vuota e incolla:

```
Clona il mio fork di Cheip OS (github.com/<il mio nome GitHub>/cheip-os),
aggiungi l'originale cheipstudio-cmyk/cheip-os come "upstream", e installa
quello che serve per compilare la shell in shell/ (Rust, le librerie di
sistema elencate in .github/workflows/shell.yml). Poi esegui una volta i
test della shell per mostrarmi che tutto funziona. Spiega ogni passo in una
riga.
```

La prima compilazione richiede un po' (da 10 a 30 minuti, una volta sola).

---

## Passo 2. Di' su cosa lavori

Prima di scrivere qualsiasi cosa, apri una issue sul repository originale:

- **Modifichi un'app esistente:** modello **Working on an app**. Il bot la
  etichetta `app: <nome>`. Se qualcuno ha già una issue aperta per
  quell'app, parlane prima con lui lì.
- **Un'app nuova:** modello **New app**: cosa fa, perché sta bene in Cheip
  OS, con quale servizio parla e come.

Così due persone non finiscono mai a cambiare la stessa app senza saperlo.

---

## Passo 3a. Migliora un'app esistente

Tutte le app e i loro file sono in [SYSTEM-APPS.md](SYSTEM-APPS.md).
Incolla a Claude, con le tue parole:

```
Voglio migliorare <app> in Cheip OS: <cosa vuoi, il più preciso possibile:
cosa tocchi, cosa deve succedere, come deve apparire>.
Issue: <link della tua issue>.

Prima aggiorna il mio branch con upstream main e crea un branch nuovo.
Leggi docs/SYSTEM-APPS.md e i file di <app>, poi dimmi in parole semplici
cosa cambierai prima di cambiarlo. Segui CLAUDE.md. Alla fine: cargo check
passa, i test passano, e mostrami gli screenshot dell'app in verticale e
in orizzontale (il binario cheip-screens, CHEIP_ONLY=<app> se l'app ha una
demo lì).
```

Guarda gli screenshot. Di' cosa non va ("il pulsante è troppo piccolo",
"la lista deve mostrare la data"), Claude lo sistema, finché è giusto.

---

## Passo 3b. Fai un'app nuova

Un'app nuova vive in `apps/<nome>/`, fatta come Novagram, Mappe e Code.
Incolla a Claude:

```
Voglio fare una nuova app per Cheip OS chiamata <nome>: <cosa fa, le
schermate che ha, cosa si tocca>. Issue: <link della tua issue>.
Parla con <servizio> tramite <la sua API pubblica ufficiale> (link ai suoi
termini: <link>).

Costruiscila come apps/novagram, apps/maps e apps/code: interfaccia Slint
in ui/app.slint con il suo global, logica in src/ in Rust, una struct Host
per quello che chiede al sistema, rete e disco fuori dal thread
dell'interfaccia, una modalità demo con dati di esempio per gli
screenshot, e src/main.rs per avviarla da sola sul computer. Material 3
con i colori Theme del sistema, funziona in verticale, in orizzontale e su
tablet. Ogni testo passa da tr(). Nessuna chiave API o password nel
codice: l'utente mette la sua nell'app.

Comincia con un piano: le schermate, i file, cosa fa ognuno. Aspetta il
mio sì prima di scriverla. Poi falla, mostrami gli screenshot di ogni
schermata, ed esegui cargo check e i test.
```

Collegare l'app al sistema (`shell/src/ctl_<nome>.rs`, la lista delle app
in `shell/src/controller.rs`, `shell/ui/main.slint`) può stare nella
stessa pull request: chiedi a Claude di farlo come è collegata `code`
(cerca `"code"` in quei file). Può farlo anche il proprietario.

Un client del servizio di qualcun altro (una chat, un forum, un social)
solo tramite quello che il servizio permette: la sua API pubblica e i suoi
termini. Copiare il protocollo privato di un'app ufficiale può far bannare
gli account di chi la usa, e non viene accettato.

---

## Passo 4. La pull request

Incolla a Claude:

```
Aggiorna il branch con upstream main, esegui di nuovo cargo check e i
test, fai un commit con un messaggio chiaro e fai il push sul mio fork.
Poi apri una pull request su cheipstudio-cmyk/cheip-os con: cosa è
cambiato e perché, la issue che chiude, e gli screenshot. Usa il modello
della pull request.
```

Poi:

- La CI controlla che compili e fa gli screenshot. La sua esecuzione deve
  essere verde.
- Se un'altra pull request aperta tocca la stessa app, il bot commenta su
  entrambe: parla con l'altro autore prima di andare avanti.
- Il proprietario la controlla, la prova su un telefono, e chiede modifiche
  o la unisce. Incolla i suoi commenti a Claude e di' "sistema questo".
- Una volta unita arriva su ogni telefono con il prossimo aggiornamento di
  Cheip OS. Le app non si aggiornano mai una per una: arrivano con il
  sistema, tutte insieme.

---

## Cosa dire a Claude quando qualcosa va storto

| Cosa succede | Cosa incollare |
| --- | --- |
| La compilazione fallisce | `La compilazione fallisce con questo errore: <incolla>. Sistemalo e spiega in una riga cosa non andava.` |
| Funziona ma è lenta | `È troppo lenta per un telefono con 1 GB di RAM. Trova cosa gira sul thread dell'interfaccia o disegna troppo e sistemalo.` |
| In orizzontale è brutta | `In orizzontale è così: <screenshot>. Usa la larghezza, lista e contenuto affiancati come Novagram.` |
| Non sei sicuro di cosa ha fatto | `Spiega cosa hai cambiato, file per file, in parole semplici.` |
| Il tuo branch è indietro | `Aggiorna il mio branch con upstream main e risolvi i conflitti tenendo entrambe le modifiche.` |

Domande: il [gruppo Telegram](https://t.me/+pj2vFx7Uemw0MTI8) o una issue
su GitHub.
