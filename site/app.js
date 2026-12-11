// Cheip OS installer: dispositivi, avanzamento passi, link alle release, console USB (fastboot)
import { FastbootDevice, setDebugLevel } from "./vendor/fastboot.min.mjs";
import { parseHive, writeHive, bcdAddCheip, bcdEntries } from "./bcd.mjs";

// Repository pubblico che ospita le release scaricabili
const REPO = "cheipstudio-cmyk/cheip-os";

const DEVICES = [
  { id: "735", name: "Lumia 735", code: "Windows Phone · dual boot", soc: "Snapdragon 400", status: "ok", label: "Available", fill: "#006b5f" },
];

// The Italian pages (it/) get these messages in Italian
const IT_MSG = {
"Pick your phone first: the installer only runs on the models Cheip OS supports today.": "Prima scegli il telefono: l'installer funziona solo sui modelli che Cheip OS supporta oggi.",
"Good: Cheip OS is made for this phone.": "Bene: Cheip OS è fatto per questo telefono.",
"Not yet. Cheip OS for the 735 can stop another Lumia from starting, so the installer stays locked. Ask in the shop to hear when yours is ready.": "Non ancora. Cheip OS per il 735 può impedire a un altro Lumia di avviarsi, quindi l'installer resta bloccato. Chiedi il tuo telefono e ti avvisiamo quando è pronto.",
"The first public build is on its way.": "La prima build pubblica sta arrivando.",
"This browser can't write to the phone. Use Chrome or Edge on the PC.": "Questo browser non può scrivere sul telefono. Usa Chrome o Edge sul PC.",
"Backup saved on the phone and in Downloads.": "Backup salvato sul telefono e in Download.",
"Bootloader copied.": "Bootloader copiato.",
"Boot menu installed": "Menu di avvio installato",
"Boot menu written · Cheip OS starts by default": "Menu di avvio scritto: parte Cheip OS",
"Boot menu written · Windows Phone starts by default": "Menu di avvio scritto: parte Windows Phone",
"Now restart the phone: hold Power + Volume down until it vibrates. In about 10 seconds this box turns green.": "Ora riavvia il telefono: tieni premuti Accensione e Volume giù finché vibra. In circa 10 secondi questo riquadro diventa verde.",
"Restart the phone (Power + Volume down): Windows Phone starts and charges as usual.": "Riavvia il telefono (Accensione e Volume giù): parte Windows Phone e si ricarica come sempre.",
"Not installed": "Non installato",
"Couldn't write the boot menu": "Impossibile scrivere il menu di avvio",
"The phone must be in Mass Storage (WPInternals > Manual mode > Mass Storage). Then pick the EFIESP folder inside the MainOS drive.": "Il telefono deve essere in Mass Storage (WPInternals > Manual mode > Mass Storage). Poi scegli la cartella EFIESP dentro l'unità MainOS.",
"No backup on this phone: Cheip OS was never added here.": "Nessun backup su questo telefono: Cheip OS non è mai stato aggiunto qui.",
"Original boot menu restored. The microSD keeps Cheip OS until you format it.": "Menu di avvio originale ripristinato. La microSD tiene Cheip OS finché non la formatti.",
"This browser has no WebUSB. Open the page in Chrome or Edge on a PC.": "Questo browser non ha WebUSB. Apri la pagina in Chrome o Edge su un PC.",
"Bootloader found, but it can't see a microSD or it's an older bootloader. Repeat step 3, then put a card in the phone.": "Bootloader trovato, ma non vede la microSD oppure è un bootloader vecchio. Ripeti il passaggio 3, poi metti una scheda nel telefono.",
"Ready. Press Install Cheip OS in step 4.": "Pronto. Premi Installa Cheip OS nel passaggio 4.",
"Connected. The system image is not on the site yet.": "Collegato. L'immagine del sistema non è ancora sul sito.",
"Not connected": "Non collegato",
"Connection failed: ": "Connessione non riuscita: ",
"Can't reach the phone": "Il telefono non risponde",
"The phone must be in the Cheip bootloader. Restart it (Power + Volume down until it vibrates) and wait 10 seconds: this box turns green by itself.": "Il telefono deve essere nel bootloader di Cheip. Riavvialo (Accensione e Volume giù finché vibra) e aspetta 10 secondi: questo riquadro diventa verde da solo.",
"Pair the phone first": "Prima abbina il telefono",
"Restart the phone (Power + Volume down). While the bootloader text is on its screen, press Pair phone and pick it in the list. Then press Install again.": "Riavvia il telefono (Accensione e Volume giù). Mentre sullo schermo c'è il testo del bootloader, premi Abbina telefono e sceglilo nella lista. Poi premi di nuovo Installa.",
"Everything on the microSD inside the phone will be erased and replaced by Cheip OS. Continue?": "Tutto quello che c'è sulla microSD del telefono verrà cancellato e sostituito da Cheip OS. Continuare?",
"Install armed. Restart the phone now.": "Installazione pronta. Riavvia il telefono ora.",
"Restart it now: hold Power + Volume down until it vibrates, then let go. The install starts by itself when the bootloader appears.": "Riavvialo ora: tieni premuti Accensione e Volume giù finché vibra, poi lascia. L'installazione parte da sola quando compare il bootloader.",
"Keep the cable connected and don't touch the phone.": "Tieni il cavo collegato e non toccare il telefono.",
"Install could not start: ": "L'installazione non è partita: ",
"Install could not start": "L'installazione non è partita",
"Press Install Cheip OS and restart the phone again (Power + Volume down).": "Premi Installa Cheip OS e riavvia di nuovo il telefono (Accensione e Volume giù).",
"The microSD is too small for Cheip OS.": "La microSD è troppo piccola per Cheip OS.",
"Repair: only the boot files of Cheip OS are rewritten (kernel, device tree, boot menu). Your apps and data stay. Continue?": "Riparazione: vengono riscritti solo i file di avvio di Cheip OS (kernel, device tree, menu di avvio). App e dati restano. Continuare?",
"Installing…": "Installazione…",
"Installed": "Installato",
"Restarting into Cheip OS…": "Riavvio in Cheip OS…",
"Cheip OS starts by itself. Wait a couple of minutes and look at its screen.": "Cheip OS parte da solo. Aspetta un paio di minuti e guarda lo schermo.",
"Restarting": "Riavvio",
"Install stopped": "Installazione interrotta",
"Install stopped: ": "Installazione interrotta: ",
"Nothing is broken. Restart the phone (Power + Volume down), wait for this box to turn green, then press Install again.": "Non si è rotto niente. Riavvia il telefono (Accensione e Volume giù), aspetta che questo riquadro diventi verde, poi premi di nuovo Installa.",
"Cheip bootloader detected": "Bootloader di Cheip rilevato",
"Cheip OS starts in a few seconds. To reinstall or update instead, press Connect phone now.": "Cheip OS parte tra pochi secondi. Per reinstallare o aggiornare, premi Collega telefono ora.",
"Phone found · connecting…": "Telefono trovato, collegamento…",
"Started from RAM: the phone disconnects now.": "Avviato dalla RAM: il telefono ora si scollega.",
"Test image started: watch the phone screen.": "Immagine di prova avviata: guarda lo schermo del telefono.",
"Reading logs…": "Lettura dei log…",
"Connected": "Collegato",
"Cheip OS bootloader ready. microSD:": "Bootloader di Cheip OS pronto. microSD:",
"Phone connected, Cheip bootloader, microSD": "Telefono collegato, bootloader di Cheip, microSD",
"The card is too small: Cheip OS needs": "La scheda è troppo piccola: Cheip OS ha bisogno di",
"Installing Cheip OS…": "Installazione di Cheip OS…",
"This image does not have the Lumia 830, 640 and 640 XL device trees yet: they come with the next release.": "Questa immagine non ha ancora i device tree di Lumia 830, 640 e 640 XL: arrivano con la prossima release.",
"Not in this image yet": "Non ancora in questa immagine",
"Good: the same Cheip OS as the 735, with this phone's own device tree. Calls, SMS and mobile data come next.": "Bene: lo stesso Cheip OS del 735, con il device tree di questo telefono. Chiamate, SMS e dati mobili sono il prossimo passo.",
"Loading the image list…": "Carico l'elenco dei pezzi dell'immagine…",
"The bootloader is locked: unlock it first, then try again.": "Il bootloader è bloccato: sbloccalo prima, poi riprova.",
"Nothing was written.": "Non è stato scritto niente.",
"Done: Cheip OS is starting. The first start takes a couple of minutes.": "Fatto: Cheip OS si sta avviando. Il primo avvio richiede un paio di minuti.",
"Restart the phone into fastboot and press Install again.": "Riavvia il telefono in fastboot e premi di nuovo Installa."
};
const L = (s) => (document.documentElement.lang === "it" && IT_MSG[s]) || s;
const $ = (s) => document.querySelector(s);
const store = {
  get: (k, d) => { try { return JSON.parse(localStorage.getItem(k)) ?? d; } catch { return d; } },
  set: (k, v) => { try { localStorage.setItem(k, JSON.stringify(v)); } catch {} },
};

// ---------- Dispositivi ----------
function renderDevices() {
  const list = $("#devlist");
  list.innerHTML = "";
  for (const d of DEVICES) {
    const el = document.createElement("div");
    el.className = "dev" + (d.status === "ok" ? (d.id === "735" ? " sel" : "") : " soon");
    el.innerHTML = `
      <svg class="shape" viewBox="0 0 100 100" aria-hidden="true"><use href="#cookie" fill="${d.fill}"/></svg>
      <div class="dev-t"><h3>${d.name}</h3>
      <div class="code"><span>${d.code}</span></div><div class="code"><span>${d.soc}</span></div></div>
      <span class="chip ${d.status === "ok" ? "ok" : "soon"}">${d.label}</span>`;
    if (d.status === "ok") el.addEventListener("click", () => location.hash = "#install");
    list.appendChild(el);
  }
}

// ---------- Model gate ----------
// The system, the bootloader and the boot menu are built for the Lumia 735
// only (the 730 has another chip and was never tried). On another Lumia they can stop it from starting, so the
// boot menu and the install refuse to run until the model is confirmed
function modelOk() { return ["735", "830", "640", "640xl"].includes(store.get("cheip-model", "")); }
// the 830 and the 640 run the same system with their own device tree: the
// installer writes its path where extlinux.conf names the 735's (same length)
const FDT = { "830": "/lum830/qcom-msm8926-microsoft-tesla.dtb", "640": "/l640/qcom-msm8226-microsoft-dempsey.dtb", "640xl": "/xl/qcom-msm8226-microsoft-makepeace.dtb" };
function fdtFix(buf, c) {
  const path = FDT[store.get("cheip-model", "")];
  if (!path || !manifest || !manifest.fdt) return buf;
  const enc = new TextEncoder().encode(path);
  const out = new Uint8Array(buf);
  for (const at of manifest.fdt) {
    const i = at - c.offset;
    if (i >= 0 && i + enc.length <= out.length) out.set(enc, i);
  }
  return out.buffer;
}
function renderModel() {
  document.querySelectorAll("#model-pick button").forEach((b) => {
    b.classList.toggle("on", b.dataset.m === store.get("cheip-model", ""));
    b.onclick = () => { store.set("cheip-model", b.dataset.m); renderModel(); };
  });
  const m = store.get("cheip-model", "");
  const note = $("#model-note");
  if (note) {
    note.dataset.kind = m === "" ? "idle" : modelOk() ? "ok" : "no";
    note.textContent = m === "" ? L("Pick your phone first: the installer only runs on the models Cheip OS supports today.")
      : m === "830" || m === "640" || m === "640xl" ? L("Good: the same Cheip OS as the 735, with this phone's own device tree. Calls, SMS and mobile data come next.")
      : modelOk() ? L("Good: Cheip OS is made for this phone.")
      : L("Not yet. Cheip OS for the 735 can stop another Lumia from starting, so the installer stays locked. Ask in the shop to hear when yours is ready.");
  }
  document.querySelectorAll("#esp-default, #usb-install").forEach((b) => b.classList.toggle("locked", !modelOk()));
}
function modelGate() {
  if (modelOk()) return true;
  document.getElementById("model").scrollIntoView({ behavior: "smooth", block: "center" });
  const note = $("#model-note");
  if (note) { note.classList.remove("shake"); void note.offsetWidth; note.classList.add("shake"); }
  return false;
}

// ---------- Passi ----------
function renderSteps() {
  const done = store.get("cheip-steps", {});
  document.querySelectorAll(".step").forEach((step) => {
    const n = step.dataset.step;
    const box = step.querySelector("input[type=checkbox]");
    box.checked = !!done[n];
    step.classList.toggle("done", box.checked);
    box.onchange = () => {
      done[n] = box.checked;
      store.set("cheip-steps", done);
      step.classList.toggle("done", box.checked);
    };
  });
}

// ---------- Release ----------
function human(b) {
  if (b > 1e9) return (b / 1e9).toFixed(2) + " GB";
  if (b > 1e6) return (b / 1e6).toFixed(1) + " MB";
  return Math.round(b / 1e3) + " KB";
}

async function loadRelease() {
  let rel = null;
  try {
    const r = await fetch(`https://api.github.com/repos/${REPO}/releases?per_page=10`);
    if (r.ok) rel = (await r.json()).find((x) => !x.draft && x.assets.length > 0);
  } catch {}
  const assets = rel ? rel.assets : [];
  document.querySelectorAll(".dl[data-asset], .dl[data-asset-match]").forEach((a) => {
    const name = a.dataset.asset;
    const re = a.dataset.assetMatch ? new RegExp(a.dataset.assetMatch) : null;
    const asset = assets.find((x) => (name && x.name.endsWith(name)) || (re && re.test(x.name)));
    if (asset) {
      a.href = asset.browser_download_url;
      a.removeAttribute("disabled");
    } else {
      a.setAttribute("disabled", "");
      a.href = "#";
    }
  });
}

// ---------- Image served by this site ----------
// ?os=rescue: a repair image that rewrites only the boot files (kernel,
// device tree, boot menu) of a Cheip OS that no longer starts; the system
// and the user's data are left alone
// relative to this script, so the Italian pages (it/) find the same files
const OS = new URL(new URLSearchParams(location.search).get("os") === "rescue" ? "./rescue/" : "./os/", import.meta.url).href;
let manifest = null;
async function loadManifest() {
  try {
    const r = await fetch(OS + "manifest.json", { cache: "no-cache" });
    if (r.ok) manifest = await r.json();
  } catch {}
  $("#img-info").textContent = manifest
    ? (document.documentElement.lang === "it" ? `Cheip OS ${manifest.version}: ${human(manifest.download)} da scaricare, ${human(manifest.data)} scritti` : `Cheip OS ${manifest.version}: ${human(manifest.download)} to download, ${human(manifest.data)} written`)
    : L("The first public build is on its way.");
  return manifest;
}

const logTo = (el) => (t) => { el.textContent += t + "\n"; el.scrollTop = el.scrollHeight; };

// ---------- Step 3: boot menu on EFIESP (File System Access API) ----------
const espLog = logTo($("#esp-out"));

// Direct lookups (the PC's file system ignores case). Listing a drive root
// fails on "System Volume Information", so we never iterate unless needed.
async function dirPath(root, parts, create = false) {
  let d = root;
  for (const p of parts) {
    try { d = await d.getDirectoryHandle(p, { create }); }
    catch (e) { if (e.name === "NotFoundError" || e.name === "TypeMismatchError") return null; throw e; }
  }
  return d;
}
async function fileIn(dir, name) {
  try { return await dir.getFileHandle(name); }
  catch (e) { if (e.name === "NotFoundError" || e.name === "TypeMismatchError") return null; throw e; }
}
async function writeFile(dir, name, data) {
  const h = (await fileIn(dir, name)) || (await dir.getFileHandle(name, { create: true }));
  const w = await h.createWritable();
  await w.write(data);
  await w.close();
}
function saveCopy(name, data) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([data]));
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 5000);
}
async function fetchBin(path) {
  const r = await fetch(OS + path, { cache: "no-cache" });
  if (!r.ok) throw new Error(`${path} is not on the site yet (${r.status})`);
  return new Uint8Array(await r.arrayBuffer());
}

async function pickEsp() {
  if (!("showDirectoryPicker" in window)) throw new Error(L("This browser can't write to the phone. Use Chrome or Edge on the PC."));
  let root = await window.showDirectoryPicker({ id: "efiesp", mode: "readwrite" });
  // Picked MainOS instead of its EFIESP folder: step inside
  const inner = await dirPath(root, ["EFIESP"]);
  if (inner && (await dirPath(inner, ["efi"]))) root = inner;
  const bootDir = await dirPath(root, ["efi", "Microsoft", "Boot"]);
  const bcdH = bootDir && (await fileIn(bootDir, "BCD"));
  const sysBoot = await dirPath(root, ["Windows", "System32", "Boot"]);
  if (!bcdH || !sysBoot) throw new Error(`"${root.name}" is not EFIESP: efi\\Microsoft\\Boot\\BCD is missing. Pick the EFIESP drive or the EFIESP folder inside MainOS.`);
  return { root, bootDir, bcdH, sysBoot };
}

function espState(ok, label) {
  $("#esp-dot").classList.toggle("on", ok);
  $("#esp-state").textContent = label;
}

// both buttons copy the 735/830/640 bootloader onto the phone: never on a
// Lumia we do not support (a Lumia 820, another chip, got it this way)
$("#esp-install").addEventListener("click", () => { if (modelGate()) installMenu(false); });
$("#esp-default").addEventListener("click", () => { if (modelGate()) installMenu(true); });
async function installMenu(makeDefault) {
  try {
    const esp = await pickEsp();
    espLog(`EFIESP found (${esp.root.name}).`);
    const [shim, lk] = await Promise.all([fetchBin("boot/BootShim.efi"), fetchBin("boot/emmc_appsboot.mbn")]);
    const original = new Uint8Array(await (await esp.bcdH.getFile()).arrayBuffer());
    const hive = parseHive(original);
    if (!(await fileIn(esp.bootDir, "BCD.cheipbak"))) {
      await writeFile(esp.bootDir, "BCD.cheipbak", original);
      saveCopy("BCD-lumia-backup", original);
      espLog(L("Backup saved on the phone and in Downloads."));
    }
    await writeFile(esp.sysBoot, "cheipshim.efi", shim);
    await writeFile(esp.root, "emmc_appsboot.mbn", lk);
    espLog(L("Bootloader copied."));
    // Both menus, for "Restart into Windows" in Cheip OS: it copies the
    // Windows-first one over BCD; the Cheip-first one brings Cheip OS back
    const variants = {};
    for (const first of [true, false]) {
      const h = parseHive(original);
      bcdAddCheip(h, { makeDefault: first });
      const b = writeHive(h);
      parseHive(b);
      variants[first ? "cheip" : "windows"] = b;
    }
    await writeFile(esp.bootDir, "BCD.cheipos", variants.cheip);
    await writeFile(esp.bootDir, "BCD.cheipwin", variants.windows);
    const id = bcdAddCheip(hive, { makeDefault });
    const bcd = writeHive(hive);
    parseHive(bcd); // sanity check before replacing the real one
    await writeFile(esp.bootDir, "BCD", bcd);
    espLog(`Boot menu ready: ${bcdEntries(hive).filter((e) => e.desc).map((e) => e.desc).join(", ")}.`);
    espLog(`Cheip OS entry ${id}. Starts by default: ${makeDefault ? "Cheip OS" : "Windows Phone"}. Go to step 4.`);
    espState(true, L("Boot menu installed"));
    phone("ok", makeDefault ? L("Boot menu written · Cheip OS starts by default") : L("Boot menu written · Windows Phone starts by default"), makeDefault ? L("Now restart the phone: hold Power + Volume down until it vibrates. In about 10 seconds this box turns green.") : L("Restart the phone (Power + Volume down): Windows Phone starts and charges as usual."));
    markStep(3);
  } catch (e) {
    if (e.name === "AbortError") return;
    espLog("Error: " + (e.message || e));
    espState(false, L("Not installed"));
    phone("error", L("Couldn't write the boot menu"), L("The phone must be in Mass Storage (WPInternals > Manual mode > Mass Storage). Then pick the EFIESP folder inside the MainOS drive."));
  }
}

$("#esp-remove").addEventListener("click", async () => {
  try {
    const esp = await pickEsp();
    const bak = await fileIn(esp.bootDir, "BCD.cheipbak");
    if (!bak) throw new Error(L("No backup on this phone: Cheip OS was never added here."));
    await writeFile(esp.bootDir, "BCD", new Uint8Array(await (await bak.getFile()).arrayBuffer()));
    for (const [dir, n] of [[esp.sysBoot, "cheipshim.efi"], [esp.root, "emmc_appsboot.mbn"], [esp.bootDir, "BCD.cheipbak"], [esp.bootDir, "BCD.cheipos"], [esp.bootDir, "BCD.cheipwin"]])
      if (await fileIn(dir, n)) await dir.removeEntry(n);
    espLog(L("Original boot menu restored. The microSD keeps Cheip OS until you format it."));
    espState(false, "Removed");
  } catch (e) {
    if (e.name !== "AbortError") espLog("Error: " + (e.message || e));
  }
});

function markStep(n) {
  const done = store.get("cheip-steps", {});
  done[n] = true;
  store.set("cheip-steps", done);
  renderSteps();
}

// ---------- Step 4: install over USB (lk1st fastboot, WebUSB) ----------
const log = logTo($("#usb-out"));
const bar = $("#usb-bar");
const progress = (p) => {
  bar.style.display = "block";
  bar.firstElementChild.style.width = (p * 100).toFixed(1) + "%";
  // Same progress inside the status box, which stays on screen while scrolling
  const pb = $("#ps-bar");
  pb.style.display = "block";
  pb.firstElementChild.style.width = (p * 100).toFixed(1) + "%";
  $("#ps-pct").textContent = Math.floor(p * 100) + "%";
};
let dev = null, sd = null, busy = false;

// The phone can be opened by two parties at once right after it appears (the
// browser itself and fastboot.js): "operation in progress" just means wait a bit
async function connectRetry(d) {
  for (let i = 0; ; i++) {
    try {
      return await d.connect();
    } catch (e) {
      const busyNow = /in progress|already open|InvalidStateError/i.test(String(e && (e.message || e)));
      if (!busyNow || i >= 8) throw e;
      await new Promise((r) => setTimeout(r, 300));
    }
  }
}

// Big status box at the top of the install section: what the phone is doing, what to do next
function phone(kind, title, hint) {
  if (kind !== "busy") { $("#ps-bar").style.display = "none"; $("#ps-pct").textContent = ""; }
  const el = $("#phone-status");
  if (!el) return;
  el.dataset.kind = kind;
  $("#ps-title").textContent = title;
  $("#ps-hint").textContent = hint;
}

function setConnected(ok, label) {
  $("#usb-dot").classList.toggle("on", ok);
  $("#usb-state").textContent = label;
  for (const id of ["#usb-boot", "#usb-info", "#usb-reboot", "#usb-log", "#usb-klog", "#usb-windows"]) $(id).disabled = !ok || busy;
  $("#usb-install").disabled = busy;
}

$("#usb-connect").addEventListener("click", () => connectPhone());
async function connectPhone(auto = false) {
  if (busy) return;
  if (!("usb" in navigator)) return log(L("This browser has no WebUSB. Open the page in Chrome or Edge on a PC."));
  try {
    setDebugLevel(0);
    dev = new FastbootDevice();
    await connectRetry(dev);
    const product = await dev.getVariable("product").catch(() => "");
    sd = null;
    try {
      const r = await dev.runCommand("oem sd-info");
      const [blocks, bs] = r.text.trim().split(/\s+/).map(Number);
      if (blocks && bs) sd = { blocks, bs, bytes: blocks * bs };
    } catch {}
    if (!sd) {
      setConnected(true, (L("Connected") + (product ? " · " + product : "")));
      log(L("Bootloader found, but it can't see a microSD or it's an older bootloader. Repeat step 3, then put a card in the phone."));
      return;
    }
    await loadManifest();
    setConnected(true, `${L("Connected")} · microSD ${human(sd.bytes)}`);
    log(`${L("Cheip OS bootloader ready. microSD:")} ${human(sd.bytes)}.`);
    phone("ok", `${L("Phone connected, Cheip bootloader, microSD")} ${human(sd.bytes)}`, manifest ? L("Ready. Press Install Cheip OS in step 4.") : L("Connected. The system image is not on the site yet."));
    if (manifest && manifest.size > sd.bytes) log(`${L("The card is too small: Cheip OS needs")} ${human(manifest.size)}.`);
  } catch (e) {
    setConnected(false, L("Not connected"));
    if (auto) return;
    log(L("Connection failed: ") + (e.message || e));
    phone("error", L("Can't reach the phone"), L("The phone must be in the Cheip bootloader. Restart it (Power + Volume down until it vibrates) and wait 10 seconds: this box turns green by itself."));
  }
}

async function sha256hex(buf) {
  return [...new Uint8Array(await crypto.subtle.digest("SHA-256", buf))].map((b) => b.toString(16).padStart(2, "0")).join("");
}
async function getChunk(c) {
  for (let attempt = 1; ; attempt++) {
    try {
      const r = await fetch(OS + c.file);
      if (!r.ok) throw new Error("HTTP " + r.status);
      const buf = await new Response(r.body.pipeThrough(new DecompressionStream("gzip"))).arrayBuffer();
      if (buf.byteLength !== c.length || (await sha256hex(buf)) !== c.sha256) throw new Error("corrupted download");
      return buf;
    } catch (e) {
      if (attempt >= 3) throw new Error(`${c.file}: ${e.message || e}`);
    }
  }
}

$("#usb-install").addEventListener("click", () => { if (modelGate()) startInstall(); });
// Install button: right away if the bootloader is connected, otherwise arm the
// install and let the phone come to us (the bootloader only waits a few seconds)
async function startInstall() {
  if (busy) return;
  if (dev && sd && manifest) return installOs(false);
  if (!("usb" in navigator)) return log(L("This browser has no WebUSB. Open the page in Chrome or Edge on a PC."));
  const paired = (await navigator.usb.getDevices()).length > 0;
  if (!paired) {
    phone("error", L("Pair the phone first"), L("Restart the phone (Power + Volume down). While the bootloader text is on its screen, press Pair phone and pick it in the list. Then press Install again."));
    return;
  }
  if (!confirm(L("Everything on the microSD inside the phone will be erased and replaced by Cheip OS. Continue?"))) return;
  store.set("cheip-pending", true);
  log(L("Install armed. Restart the phone now."));
  phone("busy", "1 of 4 · Waiting for the phone", L("Restart it now: hold Power + Volume down until it vibrates, then let go. The install starts by itself when the bootloader appears."));
}
async function autoInstall() {
  if (busy) return;
  store.set("cheip-pending", false);
  phone("busy", "2 of 4 · Phone found, starting", L("Keep the cable connected and don't touch the phone."));
  try {
    setDebugLevel(0);
    dev = new FastbootDevice();
    await connectRetry(dev);
    const r = await dev.runCommand("oem sd-info");
    const [blocks, bs] = r.text.trim().split(/\s+/).map(Number);
    sd = blocks && bs ? { blocks, bs, bytes: blocks * bs } : null;
    await loadManifest();
    if (!sd) throw new Error("the bootloader can't see a microSD");
    return installOs(true);
  } catch (e) {
    log(L("Install could not start: ") + (e.message || e));
    phone("error", L("Install could not start"), L("Press Install Cheip OS and restart the phone again (Power + Volume down)."));
  }
}
async function installOs(auto) {
  if (!dev || !sd || !manifest || busy) return;
  if (manifest.size > sd.bytes) return log(L("The microSD is too small for Cheip OS."));
  // the 640 XL's device tree is in the images from 0.6.38 on
  const older = (v) => String(v || "0").split(".").map(Number).reduce((a, n, i) => a || (n !== [0, 6, 38][i] ? (n < [0, 6, 38][i] ? 1 : -1) : 0), 0) === 1;
  if (FDT[store.get("cheip-model", "")] && (!(manifest.fdt && manifest.fdt.length) || (store.get("cheip-model", "") === "640xl" && older(manifest.version)))) {
    log(L("This image does not have the Lumia 830, 640 and 640 XL device trees yet: they come with the next release."));
    return phone("error", L("Not in this image yet"), L("This image does not have the Lumia 830, 640 and 640 XL device trees yet: they come with the next release."));
  }
  const ask = manifest.rescue
    ? L("Repair: only the boot files of Cheip OS are rewritten (kernel, device tree, boot menu). Your apps and data stay. Continue?")
    : (document.documentElement.lang === "it" ? `Tutto quello che c'è sulla microSD da ${human(sd.bytes)} del telefono verrà cancellato e sostituito da Cheip OS ${manifest.version}. Continuare?` : `Everything on the ${human(sd.bytes)} microSD inside the phone will be erased and replaced by Cheip OS ${manifest.version}. Continue?`);
  if (!auto && !confirm(ask)) return;
  busy = true; setConnected(true, L("Installing…"));
  phone("busy", "3 of 4 · Writing Cheip OS to the microSD", L("Keep the cable connected and don't touch the phone."));
  const total = manifest.data;
  let done = 0;
  const t0 = performance.now();
  try {
    let next = getChunk(manifest.chunks[0]);
    for (let i = 0; i < manifest.chunks.length; i++) {
      const c = manifest.chunks[i];
      const buf = await next;
      if (i + 1 < manifest.chunks.length) next = getChunk(manifest.chunks[i + 1]); // download ahead while writing
      await dev.upload("sd", fdtFix(buf, c), (p) => progress((done + p * c.length) / total));
      await dev.runCommand(`oem sd-write ${(c.offset / sd.bs).toString(16)}`);
      done += c.length;
      progress(done / total);
      const mbs = done / 1048576 / ((performance.now() - t0) / 1000);
      $("#usb-state").textContent = `${L("Installing…")} ${Math.round((done / total) * 100)}% · ${mbs.toFixed(1)} MB/s`;
      $("#ps-title").textContent = `${L("Installing Cheip OS…")} ${Math.round((done / total) * 100)}%`;
    }
    log((document.documentElement.lang === "it" ? `Cheip OS ${manifest.version} scritto in ${Math.round((performance.now() - t0) / 1000)} s.` : `Cheip OS ${manifest.version} written in ${Math.round((performance.now() - t0) / 1000)} s.`));
    busy = false;
    setConnected(true, L("Installed"));
    markStep(4);
    log(L("Restarting into Cheip OS…"));
    phone("ok", "4 of 4 · Done, Cheip OS is starting", L("Cheip OS starts by itself. Wait a couple of minutes and look at its screen."));
    // "continue" boots Cheip OS straight from the bootloader. A reset instead
    // goes back through the Nokia UEFI, which on the Lumia stops and waits for
    // Power + Volume down.
    try {
      await dev.runCommand("continue");
    } catch {
      await dev.reboot().catch(() => {});
    }
    setConnected(false, L("Restarting"));
  } catch (e) {
    busy = false;
    setConnected(!!dev, L("Install stopped"));
    log(L("Install stopped: ") + (e.message || e) + "\nNothing is broken: Windows Phone still starts. Reconnect and press Install again.");
    phone("error", L("Install stopped"), L("Nothing is broken. Restart the phone (Power + Volume down), wait for this box to turn green, then press Install again."));
  }
}

$("#usb-reboot").addEventListener("click", async () => { await dev.reboot().catch(() => {}); setConnected(false, L("Restarting")); });

$("#usb-info").addEventListener("click", async () => {
  for (const v of ["product", "version-bootloader", "serialno", "max-download-size", "unlocked"]) {
    const val = await dev.getVariable(v).catch(() => "");
    log(`${v}: ${val || "?"}`);
  }
});

$("#usb-log").addEventListener("click", async () => {
  try {
    log("---- bootloader log ----\n" + (await fetchStaged(dev, "oem log")) + "\n------------------------");
  } catch (e) {
    log("Log failed: " + (e.message || e));
  }
});

$("#usb-klog").addEventListener("click", async () => {
  try {
    const t = await fetchStaged(dev, "oem ramoops console");
    log("---- last Linux log ----\n" + (t || "(empty: Linux did not start or the memory was cleared)") + "\n------------------------");
  } catch (e) {
    log("Linux log failed: " + (e.message || e));
  }
});

// Windows partitions on the internal memory, read raw with lk2nd's "fetch:".
// Panel, audio and battery data live there (UEFI ACPI tables, PLAT, DPP).
// Read only: nothing on the phone is changed.
async function fetchPartition(d, name) {
  const enc = new TextEncoder();
  await d.device.transferOut(d.epOut, enc.encode("fetch:" + name));
  let head = "";
  for (;;) {
    const r = await d.device.transferIn(d.epIn, 64);
    head = new TextDecoder().decode(r.data);
    if (head.startsWith("INFO")) continue;
    break;
  }
  if (head.startsWith("FAIL")) return null;
  if (!head.startsWith("DATA")) throw new Error("unexpected reply " + head);
  const size = parseInt(head.slice(4, 12), 16);
  const out = new Uint8Array(size);
  let got = 0;
  while (got < size) {
    const r = await d.device.transferIn(d.epIn, Math.min(1 << 20, size - got));
    out.set(new Uint8Array(r.data.buffer, r.data.byteOffset, r.data.byteLength), got);
    got += r.data.byteLength;
    progress(got / size);
  }
  await d.device.transferIn(d.epIn, 64); // OKAY
  return out;
}
$("#usb-windows").addEventListener("click", async () => {
  if (!dev || busy) return;
  busy = true;
  setConnected(true, "Reading Windows data");
  let n = 0;
  for (const name of ["UEFI", "PLAT", "DPP", "EFIESP", "UEFI_BS_NV", "UEFI_NV"]) {
    try {
      log(`Reading ${name}…`);
      const data = await fetchPartition(dev, name);
      if (!data) { log(`${name}: not on this phone`); continue; }
      saveCopy(`lumia-${name}.bin`, data);
      log(`${name}: ${human(data.length)} saved`);
      n++;
    } catch (e) {
      log(`${name} failed: ${e.message || e}`);
      break;
    }
  }
  busy = false;
  setConnected(true, n ? `${n} Windows partitions saved` : "No Windows partition read");
});

$("#usb-boot").addEventListener("click", () => $("#boot-file").click());
$("#boot-file").addEventListener("change", async (ev) => {
  const file = ev.target.files[0];
  if (!file || !dev) return;
  log(`Sending ${file.name} (${human(file.size)})…`);
  try {
    await dev.bootBlob(file, progress);
    log(L("Started from RAM: the phone disconnects now."));
    setConnected(false, "Booting");
  } catch (e) {
    log("Boot failed: " + (e.message || e));
  } finally {
    ev.target.value = "";
  }
});

// lk2nd "oem log" / "oem ramoops ..." stage their output: fetch it with "upload"
async function fetchStaged(d, cmd) {
  await d.runCommand(cmd);
  const enc = new TextEncoder();
  await d.device.transferOut(d.epOut, enc.encode("upload"));
  let head = "";
  for (;;) {
    const r = await d.device.transferIn(d.epIn, 64);
    head = new TextDecoder().decode(r.data);
    if (head.startsWith("INFO")) continue;
    break;
  }
  if (head.startsWith("FAIL")) return "";
  if (!head.startsWith("DATA")) throw new Error("unexpected reply " + head);
  const size = parseInt(head.slice(4, 12), 16);
  const out = new Uint8Array(size);
  let got = 0;
  while (got < size) {
    const r = await d.device.transferIn(d.epIn, Math.min(16384, size - got));
    out.set(new Uint8Array(r.data.buffer, r.data.byteOffset, r.data.byteLength), got);
    got += r.data.byteLength;
  }
  await d.device.transferIn(d.epIn, 64); // OKAY
  return new TextDecoder("utf-8", { fatal: false }).decode(out).replace(/\0+/g, "");
}

// Debug watch: the Cheip bootloader waits a few seconds for a host before
// booting. A phone this page already knows connects without a click.
async function captureLogs() {
  if (busy) return;
  busy = true;
  try {
    setDebugLevel(0);
    dev = new FastbootDevice();
    await connectRetry(dev);
    const product = await dev.getVariable("product").catch(() => "");
    log(`Phone caught in the bootloader${product ? " (" + product + ")" : ""}.`);
    if ($("#auto-install").checked) {
      try {
        const r = await dev.runCommand("oem sd-info");
        const [blocks, bs] = r.text.trim().split(/\s+/).map(Number);
        if (blocks && bs) sd = { blocks, bs, bytes: blocks * bs };
      } catch {}
      await loadManifest();
      busy = false;
      $("#auto-install").checked = false;
      return installOs(true);
    }
    log(L("Reading logs…"));
    let all = "";
    for (const [title, cmd] of [["bootloader log", "oem log"], ["last Linux log", "oem ramoops console"]]) {
      try {
        const t = await fetchStaged(dev, cmd);
        all += `==== ${title} ====\n${t || "(empty)"}\n\n`;
        log(`---- ${title} ----\n${(t || "(empty)").slice(-6000)}\n------------------------`);
      } catch (e) {
        log(`${title} failed: ${e.message || e}`);
      }
    }
    if (all) saveCopy("cheip-logs.txt", new TextEncoder().encode(all));
    sd = null;
    try {
      const r = await dev.runCommand("oem sd-info");
      const [blocks, bs] = r.text.trim().split(/\s+/).map(Number);
      if (blocks && bs) sd = { blocks, bs, bytes: blocks * bs };
    } catch {}
    const test = $("#test-img").files[0];
    if (test) {
      log(`Booting ${test.name} (${human(test.size)}) from RAM…`);
      await dev.bootBlob(test, progress);
      log(L("Test image started: watch the phone screen."));
      busy = false;
      setConnected(false, "Test image booting");
      return;
    }
    busy = false;
    setConnected(true, "Held in the bootloader (debug)");
    // The bootloader's USB goes to sleep when idle: keep talking to it
    clearInterval(window.cheipKeep);
    window.cheipKeep = setInterval(() => { if (!busy && dev) dev.getVariable("product").catch(() => clearInterval(window.cheipKeep)); }, 1500);
  } catch (e) {
    busy = false;
    log("Debug capture failed: " + (e.message || e));
  }
}
if ("usb" in navigator) {
  $("#usb-watch").checked = store.get("cheip-watch", false);
  $("#usb-watch").addEventListener("change", (e) => store.set("cheip-watch", e.target.checked));
  navigator.usb.addEventListener("connect", () => {
    if (store.get("cheip-pending", false)) return autoInstall();
    if ($("#usb-watch").checked) return captureLogs();
    // Once Cheip OS is installed, holding the bootloader would stop it from starting:
    // only grab the phone if the install is not done yet
    if (store.get("cheip-steps", {})[4]) {
      phone("ok", L("Cheip bootloader detected"), L("Cheip OS starts in a few seconds. To reinstall or update instead, press Connect phone now."));
      return;
    }
    phone("busy", L("Phone found · connecting…"), "The Cheip bootloader is starting.");
    connectPhone(true);
  });
  navigator.usb.addEventListener("disconnect", () => {
    if (busy) return;
    setConnected(false, L("Not connected"));
    phone("idle", "Phone not connected to the bootloader", "Normal while it is in Windows Phone, in Mass Storage or starting Cheip OS. To install or update, restart it (Power + Volume down): this box turns green when it's ready.");
  });
  // Phone already sitting in the bootloader when the page loads
  navigator.usb.getDevices().then((ds) => { if (ds.length === 1 && ds[0].opened === false) (store.get("cheip-pending", false) ? autoInstall() : $("#usb-watch").checked ? captureLogs() : (!store.get("cheip-steps", {})[4] && connectPhone(true))); });
}

// Debug kernels print their console on a USB serial port (a COM port on Windows).
// After the port has been allowed once, it is opened by itself on every boot.
let serialText = "";
async function readSerial(port) {
  try {
    await port.open({ baudRate: 115200 });
  } catch (e) { return; }
  phone("busy", "Reading the Linux console…", "Leave the phone as it is. The text appears below and is saved to Downloads as cheip-console.txt.");
  log("---- Linux console ----");
  const reader = port.readable.getReader();
  const dec = new TextDecoder();
  // Cheip OS prints a full report every 15 s: keep a fresh copy in Downloads every minute
  let lastSave = Date.now();
  try {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      const t = dec.decode(value);
      serialText += t;
      $("#usb-out").textContent = ($("#usb-out").textContent + t).slice(-20000); $("#usb-out").scrollTop = $("#usb-out").scrollHeight;
      if (Date.now() - lastSave > 180000) {
        lastSave = Date.now();
        saveCopy("cheip-console.txt", new TextEncoder().encode(serialText.slice(-400000)));
        phone("ok", "Cheip OS connected over USB", "The phone report is saved to Downloads as cheip-console.txt every 3 minutes.");
      }
    }
  } catch (e) {
    log("\nConsole ended: " + (e.message || e));
  }
  if (serialText) saveCopy("cheip-console.txt", new TextEncoder().encode(serialText));
}
$("#serial-btn").addEventListener("click", async () => {
  if (!("serial" in navigator)) return log("This browser has no Web Serial. Use Chrome or Edge.");
  try {
    // Only the Linux USB serial gadget (Linux Foundation, g_serial / ACM)
    const port = await navigator.serial.requestPort({ filters: [{ usbVendorId: 0x0525 }, { usbVendorId: 0x1d6b }] });
    readSerial(port);
  } catch (e) {
    log("No Linux serial port picked: " + (e.message || e));
  }
});
if ("serial" in navigator) {
  navigator.serial.addEventListener("connect", (e) => readSerial(e.target));
  navigator.serial.getPorts().then((ps) => ps.forEach(readSerial));
}

renderDevices();
renderSteps();
renderModel();
loadRelease();
loadManifest();

// ---------- One click for the fastboot ports (OnePlus 6T, LG G8X, Mi MAX 3...) ----------
// The phone in its own fastboot mode, the image in pieces from the "ports"
// release (through the bot's worker, which adds CORS). Each group of pieces
// goes to the phone as an Android sparse image that touches only its own
// blocks, so the browser never holds more than one group in memory.
const SPARSE = { RAW: 0xcac1, FILL: 0xcac2, SKIP: 0xcac3 }, BLK = 4096;
function sparseImage(totalBlocks, parts) {
  // parts: [{blk, n, data?}] in order, data = Uint8Array (raw) or undefined (zeros)
  const list = [];
  let at = 0;
  for (const p of parts) { if (p.blk > at) list.push({ t: SPARSE.SKIP, n: p.blk - at }); list.push(p.data ? { t: SPARSE.RAW, n: p.n, data: p.data } : { t: SPARSE.FILL, n: p.n }); at = p.blk + p.n; }
  if (at < totalBlocks) list.push({ t: SPARSE.SKIP, n: totalBlocks - at });
  const size = 28 + list.reduce((s, c) => s + 12 + (c.t === SPARSE.RAW ? c.n * BLK : c.t === SPARSE.FILL ? 4 : 0), 0);
  const out = new Uint8Array(size), v = new DataView(out.buffer);
  v.setUint32(0, 0xed26ff3a, true); v.setUint16(4, 1, true); v.setUint16(6, 0, true); v.setUint16(8, 28, true); v.setUint16(10, 12, true);
  v.setUint32(12, BLK, true); v.setUint32(16, totalBlocks, true); v.setUint32(20, list.length, true); v.setUint32(24, 0, true);
  let o = 28;
  for (const c of list) {
    const body = c.t === SPARSE.RAW ? c.n * BLK : c.t === SPARSE.FILL ? 4 : 0;
    v.setUint16(o, c.t, true); v.setUint16(o + 2, 0, true); v.setUint32(o + 4, c.n, true); v.setUint32(o + 8, 12 + body, true); o += 12;
    if (c.t === SPARSE.RAW) { out.set(c.data, o); o += body; } else if (c.t === SPARSE.FILL) { v.setUint32(o, 0, true); o += 4; }
  }
  return out;
}
async function portPiece(base, c) {
  for (let attempt = 1; ; attempt++) {
    try {
      const r = await fetch(base + c.file);
      if (!r.ok) throw new Error("HTTP " + r.status);
      const buf = await new Response(r.body.pipeThrough(new DecompressionStream("gzip"))).arrayBuffer();
      if (buf.byteLength !== c.length || (await sha256hex(buf)) !== c.sha256) throw new Error("corrupted download");
      return new Uint8Array(buf);
    } catch (e) {
      if (attempt >= 3) throw new Error(`${c.file}: ${e.message || e}`);
    }
  }
}
async function portWriteImage(d, part, base, m, onBytes) {
  const max = Math.min(Number.parseInt(await d.getVariable("max-download-size").catch(() => ""), 16) || 0x10000000, 0x8000000) - (1 << 20);
  const total = Math.ceil(m.size / BLK);
  // the whole image as segments: data pieces and the zeros between them
  const segs = [];
  let at = 0;
  for (const c of [...m.chunks].sort((a, b) => a.offset - b.offset)) {
    if (c.offset > at) segs.push({ off: at, len: c.offset - at });
    segs.push({ off: c.offset, len: c.length, c });
    at = c.offset + c.length;
  }
  if (at < m.size) segs.push({ off: at, len: m.size - at });
  let group = [], bytes = 0;
  const flush = async () => {
    if (!group.length) return;
    const parts = [];
    for (const s of group) {
      const blk = Math.floor(s.off / BLK), n = Math.ceil(s.len / BLK);
      if (!s.c) { parts.push({ blk, n }); continue; }
      const raw = await portPiece(base, s.c);
      const data = new Uint8Array(n * BLK); data.set(raw);
      parts.push({ blk, n, data });
    }
    const img = sparseImage(total, parts);
    await d.upload(part, img, () => {});
    await d.runCommand("flash:" + part);
    onBytes(group.reduce((s, g) => s + (g.c ? g.len : 0), 0));
    group = []; bytes = 0;
  };
  for (const s of segs) {
    if (s.c && bytes + s.len > max) await flush();
    group.push(s); if (s.c) bytes += s.len;
  }
  await flush();
}
window.cheipPortInstall = async (dv, ui) => {
  const say = (t, kind) => ui.status(t, kind || "busy");
  if (!("usb" in navigator)) return say(L("This browser has no WebUSB. Open the page in Chrome or Edge on a PC."), "error");
  const base = ui.base;
  let d;
  try {
    say(L("Loading the image list…"));
    const m = await (await fetch(base + dv.id + "-manifest.json")).json();
    setDebugLevel(0);
    d = new FastbootDevice();
    await connectRetry(d);
    const product = (await d.getVariable("product").catch(() => "")) || "";
    const unlocked = (await d.getVariable("unlocked").catch(() => "")) || "";
    if (unlocked && unlocked !== "yes") return say(L("The bootloader is locked: unlock it first, then try again."), "error");
    const ask = document.documentElement.lang === "it"
      ? `Telefono trovato (${product || "fastboot"}). Cheip OS ${m.version} viene scritto su ${dv.name}: Android e tutti i dati vengono cancellati. Continuare?`
      : `Phone found (${product || "fastboot"}). Cheip OS ${m.version} goes onto the ${dv.name}: Android and all your data are erased. Continue?`;
    if (!confirm(ask)) return say(L("Nothing was written."), "idle");
    let boot = null;
    const getBoot = async () => boot || (boot = new Uint8Array(await (await fetch(base + m.boot.file)).arrayBuffer()));
    const total = m.data + m.boot.size * dv.plan.flash.filter((f) => f.file === "boot").length;
    let done = 0;
    const tick = (n) => { done += n; ui.progress(done / total); say(`${L("Installing Cheip OS…")} ${Math.round((done / total) * 100)}%`); };
    for (const f of dv.plan.flash) {
      if (f.zero) { await d.upload(f.partition, new Uint8Array(f.zero), () => {}); await d.runCommand("flash:" + f.partition); continue; }
      if (f.file === "boot") {
        const b = await getBoot();
        await d.upload(f.partition, b, () => {}); await d.runCommand("flash:" + f.partition); tick(b.length); continue;
      }
      await portWriteImage(d, f.partition, base, m, tick);
    }
    if (dv.plan.active) await d.runCommand("set_active:" + dv.plan.active).catch(() => {});
    if (dv.plan.then === "boot") {
      // LG: the bootloader wants a restart into itself before every boot from the computer
      await d.reboot("bootloader", true).catch(() => {});
      await d.bootBlob(new Blob([await getBoot()]));
    } else {
      await d.reboot().catch(() => {});
    }
    ui.progress(1);
    say(L("Done: Cheip OS is starting. The first start takes a couple of minutes."), "ok");
  } catch (e) {
    say(L("Install stopped: ") + (e.message || e) + " " + L("Restart the phone into fastboot and press Install again."), "error");
  }
};
