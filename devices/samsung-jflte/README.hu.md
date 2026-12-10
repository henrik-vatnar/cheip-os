# Samsung Galaxy S4 (`samsung-jflte`)

[English](README.md)

> **Ez egy alap, amire lehet építeni.** A port elindul, és a Cheip OS
> használható rajta, de nem lesz aktívan karbantartva. Rendszeres
> frissítésekre ne számíts. Ha szeretnéd továbbvinni, nyugodtan folytasd:
> forkold, javítsd ki, ami hiányzik, és küldj pull requestet.

A GT-I9505 típusról van szó, vagyis az S4 Snapdragonos változatáról:
APQ8064 (Snapdragon 600, négy Krait mag, legfeljebb 1,89 GHz), 2 GB RAM,
Adreno 320, 1080×1920-as Super AMOLED kijelző, BCM4335 Wi-Fi. Az Exynos
processzoros S4 (GT-I9500) másik telefon, arra ez a port nem jó.

## Telepítés

A Cheip OS a telefon belső tárhelyéről (userdata) fut, az Android lekerül
a telefonról. Előtte ments le mindent, és másold át a gépre az `efs`, a
`modemst1` és a `modemst2` partíciót is, mert ezekben van az IMEI. A
részletes lépések az [`install.json`](install.json) fájlban vannak
(angolul és olaszul). Röviden:

1. Kell egy feloldott bootloader és a TWRP. Ha a telefonodon egyedi ROM
   (például crDroid vagy LineageOS) van, ez a kettő már megvan.
2. A TWRP-ben írd fel az `lk2nd.img` fájlt (`lk2nd-msm8960`) a `boot`
   partícióra.
3. A TWRP-ben írd fel a Cheip OS rendszerképét (`samsung-jflte.img`) a
   `userdata` partícióra, például így:
   `cat samsung-jflte.img | adb shell -T "dd of=/dev/block/platform/msm_sdcc.1/by-name/userdata bs=4M"`
4. Indítsd újra a telefont. Az lk2nd magától elindítja a rendszert.
   `fastboot flash boot` nem kell: a kernel 22 MB-os, és amúgy sem férne
   el a 10 MB-os boot partíción.

Vissza Androidra: indítsd el a TWRP-t (Hangerő fel + Home +
bekapcsológomb), és állítsd vissza a mentést, vagy telepíts egy Android
ROM-ot.

## Mi működik

GT-I9505-ön kipróbálva (2026. december).

Működik: kijelző (60 Hz), érintés, grafikus gyorsítás (GPU), Wi-Fi, hang
(hangszóró, egyszerre több program is szólhat), a fülhallgató
csatlakoztatásának érzékelése, Bluetooth (bekapcsolás, keresés), töltés
és akkumulátor, USB-hálózat, bekapcsoló-, hangerő- és Home gomb, a
Menü és a Vissza érintőgomb (a világításukkal együtt), a zseblámpa
(a gyorsbeállításokból), a processzor órajelének szabályozása
(legfeljebb 1,89 GHz), böngésző, YouTube a böngészőben (360p).

Részben működik: a videó akadozik (kb. 15 képkocka/s; nem a processzor
kevés, hanem a képkockák kijelzőre jutásán kell még dolgozni); csak
könnyű alvás van; az értesítési LED a rendszerben megvan, de a felület
még nem használja; a felület saját képernyőképei feketék.

Még nem működik: automatikus forgatás, fény- és közelségérzékelő (a
kernel még nem ismeri őket), a kameraalkalmazás (maga a hátsó kamera
már ad képet, de az alkalmazás a Lumiára készült), rezgés, mobilhálózat
(hívás, SMS, mobilnet), GPS, mély alvás.

## Mit javít ez a mappa

- **Wi-Fi:** az S4 2013-as Wi-Fi-firmware-e nem tudja végigvinni a
  jelszavas kézfogást azokkal a WPA2-es routerekkel, amelyek még a régi
  TKIP-titkosítást is felkínálják (sok szolgáltatói router ilyen). Ilyenkor
  a rendszer hibás jelszót jelez, pedig a jelszó jó. A javítás a
  kézfogást a firmware helyett a rendszerre bízza.
- **Kijelző:** a Cheip OS a Lumia kijelzővezérlőjének címére írná a képet.
  Az S4-en ott más hardver van, ezért a képernyő elsötétült. Itt a
  szabványos Linux-kijelzőkezelés (KMS) fut, GPU-gyorsítással, 60 Hz-en.
- **Videó és hang:** a hangkártya csak 48 kHz-es hangot fogad el, a
  YouTube viszont 44,1 kHz-eset küld, ezért a videó el sem indult. Most a
  rendszer lejátszás előtt átalakítja a hangot. A kísérleti hardveres
  videódekódert kikapcsoltuk, mert nem működött; a processzor bírja
  helyette.
- **Melegedés:** a Cheip OS alapbeállításával a processzor mind a négy
  magja akkor is maximális sebességen pörgött, amikor a telefon semmit sem
  csinált, ezért a telefon kellemetlenül felmelegedett. Itt egy másik
  szabályozó fut, amely pihenéskor a legkisebb sebességre vált, és csak
  valódi terhelésnél gyorsít.
- **Háttérvilágítás:** indulás után magától nem kapcsolt be, ezt egy kis
  indítószkript pótolja, amíg nincs rá rendes javítás.
- **Kernel:** az [apq8064-mainline](https://github.com/apq8064-mainline/linux)
  `s4_staging` ága. Ebben benne van a processzor órajelének szabályozása,
  a hang és a töltésvezérlő. A postmarketOS-es alapkernellel is elindul a
  telefon, de azzal a processzor 384–918 MHz-en ragad, és nincs hang.
