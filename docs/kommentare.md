# Erklärungen zum Code

Im Code stehen keine Kommentare. Hier steht, was wo passiert.

## Ablauf

`main.rs` → `cli.rs` prüft Startoptionen → `app.rs` öffnet das Fenster → ein Hintergrund-Thread liest alle 2 Sekunden über `snapshot.rs` die Werte → `app.rs` schreibt sie in die Oberfläche.

Der Thread sorgt dafür, dass das Fenster nie hängt, auch wenn ein Sensor langsam antwortet.

## Dateien

| Datei | Aufgabe |
|---|---|
| `src/root.rs` | Dateien lesen. Mit der Variable `DCC_ROOT` liest die App aus einem Testordner statt aus dem echten System. |
| `src/bios/`, `src/bios_page.rs` | BIOS-Helfer: Herstellerabfrage, Prüfung, USB-Stick, Neustart ins BIOS |
| `src/board.rs` | Hersteller, Modell und BIOS aus `/sys/class/dmi/id` |
| `src/hwmon.rs` | Lüfter und Temperaturen aus `/sys/class/hwmon` |
| `src/gpu.rs` | Grafikkarte: AMD über `/sys/class/drm`, NVIDIA über `nvidia-smi` |
| `src/system.rs` | Prozessor-Last, Arbeitsspeicher, Systemlaufwerk |
| `src/snapshot.rs` | fasst alle Werte zu einem Stand zusammen |
| `src/cli.rs` | `--report`, `--version`, `--help` |
| `src/app.rs` | Verbindung zwischen Rust und Oberfläche |
| `src/driver/`, `src/driver_page.rs`, `ui/driver.slint` | Treiber-Hilfe und Lüftertest |
| `src/tray.rs`, `ui/tray.slint` | Symbol in der Taskleiste, Schließen und Öffnen |
| `src/instance.rs` | sorgt dafür, dass die App nur einmal läuft |
| `src/settings.rs` | gespeicherte Schalter der Einstellungen-Seite |
| `src/fans_page.rs` | verbindet die Lüfter-Seite mit dem Rust-Teil |
| `ui/fans-page.slint` | Lüfter-Seite: Karten, Profile, Kurve |
| `ui/dialogs.slint` | Stopp-Abfrage und Programm-Auswahl |
| `ui/settings-page.slint` | Einstellungen: freie Kurven, blockierte Programme |
| `ui/types.slint` | Farben und Datentypen der Oberfläche |
| `ui/parts.slint` | wiederverwendbare Teile: Kasten, Zeile, Ring |

## Knifflige Stellen

- **`hwmon.rs`, `has_writable_pwm`:** Eine `pwm`-Datei mit Schreibrecht für root bedeutet, dass der Treiber Lüfter steuern kann. Ohne Schreibrecht zeigt die App „nur auslesen“.
- **`hwmon.rs`, Lüfter mit 0 U/min:** Die App kann nicht unterscheiden, ob dort nichts steckt oder der Lüfter steht. Deshalb heißt es „Anschlüsse ohne Signal“.
- **`hwmon.rs`, `celsius`:** Nicht angeschlossene Fühler melden oft Unsinn wie -128 °C. Alles außerhalb von 1 bis 125 °C wird ignoriert.
- **`system.rs`, `cpu_load`:** Linux zählt nur die Zeit seit dem Start. Die Last ergibt sich aus dem Unterschied zwischen zwei Messungen.
- **`gpu.rs`, `from_sysfs`:** Bei mehreren Grafikkarten gewinnt die mit dem meisten Speicher, damit nicht die Grafik im Prozessor angezeigt wird.
- **`gpu.rs`, `lookup`:** Der Name kommt aus `pci.ids`. Dort teilen sich manche Karten einen Eintrag, zum Beispiel „RX 9070/9070 XT/9070 GRE“.
- **`app.rs`, `set_xdg_app_id`:** Muss nach `AppWindow::new()` kommen, sonst startet die App nicht.

## Lüfter-Dienst (`src/fand/`)

Der Dienst läuft als Root über systemd (`packaging/dream-control-center-fand.service`) und ruft `--fan-daemon` auf. Die Konfiguration liegt in `/etc/dream-control-center/fans.conf` (oder in `DCC_FAN_CONFIG` für Tests).

- **`fand/config.rs`:** Eine Zeile pro Lüfter, zum Beispiel `nct6687 1 gpu 30:20 50:40 70:80`. Das Wort vor den Punkten ist die Temperaturquelle (`cpu`, `gpu`, `board`, `hottest` für CPU + GPU, `cpu+board`, `gpu+board` oder `own=nvme#2/temp1,gpu`, mehrere mit Komma getrennt). Fehlt es, gilt `cpu`. Jeder Punkt ist Temperatur:Prozent. Prozentwerte unter 20 werden auf 20 angehoben, damit kein Lüfter bei Last stehen bleibt.
- **`fand/curve.rs`:** Lineare Interpolation zwischen den Punkten. Unter dem ersten und über dem letzten Punkt bleibt der Wert gleich.
- **`fand/mod.rs`, `take_control`:** Setzt `pwmN_enable` auf `1` (manuell), bevor die Lüftersteuerung schreibt. Ohne diesen Schritt ignoriert der Treiber die Werte.
- **`fand/mod.rs`, `restore_bios`:** Gibt alle beschreibbaren Mainboard-Lüfter an das BIOS zurück. Die Grafikkarte bleibt unberührt. Welcher Wert „BIOS“ bedeutet, hängt vom Chip ab und steht in `bios_modes`: `2` beim nct6687 (ältere Treiber `99`), `5` bei anderen Nuvoton-Chips.
- **`fand/mod.rs`, `run`:** Schleife alle 2 Sekunden. Übernimmt die Lüfter erst, wenn die CPU-Temperatur gelesen wurde. Klappt Lesen oder Schreiben dreimal hintereinander nicht, beendet sich der Dienst. Dann greift `ExecStopPost`.
- **`ExecStopPost` in der Unit-Datei:** Läuft nach jedem Ende des Dienstes, auch nach Absturz oder `kill -9`. So kommen die Lüfter immer zurück zum BIOS.
- **`Restart=on-failure`:** Startet den Dienst nach einem Fehler neu. Bei sauberem Ende (ohne Konfiguration) startet er nicht neu.

## Blockierte Programme (`src/fand/conflict.rs`)

- **`active`:** CoolerControl zählt, sobald der Dienst läuft. Selbst ausgewählte Dienste zählen nur, wenn die Lüfter auch auf manuell stehen. So meldet die App nach einer falschen Auswahl nicht dauernd einen harmlosen Dienst.
- **`stop`:** Ein einziger `pkexec`-Aufruf stoppt den Dienst, gibt die Lüfter zurück und nimmt ihn bei „dauerhaft“ aus dem Autostart. So kommt die Passwortabfrage nur einmal.
- **`Failure::Cancelled`:** `pkexec` meldet 126, wenn die Passwortabfrage abgebrochen wurde. Das ist kein Fehler, der Knopf „Beheben“ bleibt.
- **`PROTECTED`:** Diese Dienste erscheinen nie in der Auswahl. Ohne Anmeldung, Netzwerk oder D-Bus wäre das System nicht mehr bedienbar.
- **`LIKELY`:** Dienste mit solchen Wörtern im Namen stehen in der Auswahl oben.
- **Merkliste:** `~/.config/dream-control-center/stopped-blockers`, eine Zeile pro Programm: Dienst, Art, Name, Datum, getrennt durch Tabulator. „Freigeben“ löscht die Zeile.
- **`app.rs`, `CHECK_NOW`:** Nach einer Aktion prüft der Hintergrund-Thread sofort neu, statt bis zu 10 Sekunden zu warten.

## Lüfter-Seite

- **Entwurf und Übernommen:** `Draft` in `fand/profile.rs` ist das, was du gerade einstellst. `applied` in `fand/service.rs` liest, was der Dienst wirklich benutzt. Sind beide verschieden, wird „Übernehmen“ aktiv.
- **`Source`:** Steuern ja/nein, Profil und eigene Kurve. Jeder Lüfter und jede Gruppe hat eine eigene. Ist ein Lüfter in einer Gruppe, zählt die der Gruppe (`source_of`), seine eigene bleibt aber gespeichert und gilt wieder, wenn er die Gruppe verlässt.
- **`Draft::pick`:** Beim ersten Wechsel auf „Eigene“ wird die gerade gezeigte Kurve als Startpunkt kopiert.
- **`Limits::around`:** Bestimmt, wie weit ein Punkt darf. Nachbarn überholt er nie. Normal darf er auch nicht über den nächsten Punkt steigen, ein Lüfter wird bei mehr Hitze also nie langsamer. Mit „Freie Kurven erlauben“ fällt nur diese zweite Regel weg.
- **Merkdatei:** `~/.config/dream-control-center/fan-profile`, erste Zeile `v2`, danach Gruppen und Lüfter. Dateien der ersten Fassung liest `parse_first_version`. Gespeichert wird höchstens alle 2 Sekunden und beim Schließen.
- **`service.rs`, `APPLY`:** Kopiert das Programm nach `/usr/local/lib/dream-control-center/`, damit root nie eine Datei startet, die ein normales Programm ändern könnte. Das Programm wird über die Standardeingabe übergeben, so sollte es auch beim AppImage klappen. Startet der Dienst nicht, wird er gleich wieder entfernt.
- **`service.rs`, `packaged`:** Kommt die App aus einem Paket (`/usr/bin`), wird nichts kopiert, sondern die Unit aus dem Paket benutzt.
- **`fans_page.rs`, `sync`:** Ändert nur Zeilen, die sich unterscheiden. Würde die Liste jedes Mal ersetzt, bräche das Ziehen eines Punktes alle 2 Sekunden ab.
- **`temps.rs`, `smooth`:** Temperaturen springen kurz um viele Grad. Die Glättung verhindert, dass die Lüfter dauernd auf- und abdrehen. Ab 95 °C gilt immer der echte Wert.
- **`mod.rs`, `take_control` in jeder Runde:** Nach dem Standby stellen manche Chips auf BIOS zurück. So holt sich der Dienst die Lüfter wieder.
- **Feste Grenzen:** mindestens 20 %, bei Pumpen 60 %. Der Dienst prüft das selbst noch einmal.
- **`fans_page.rs`, `line`:** Baut die Linie als Text für Slint, weil die Zahl der Punkte jetzt frei ist. `revision` zählt hoch, damit Slint die Linie neu abfragt.
- **`fans_page.rs`, Haken in der Gruppe:** Die Liste wird bei einer Änderung komplett ersetzt. Ein angeklickter Haken vergisst sonst, dass er sich nach der Liste richten soll, und bleibt beim Wechsel der Gruppe stehen.
- **`src/settings.rs`:** Schalter der Einstellungen-Seite, Datei `~/.config/dream-control-center/settings`.
- **`temps.rs`, `for_fan`:** Sucht die passende Temperatur für einen Lüfter. CPU-Lüfter und Pumpe nehmen immer mindestens den Prozessor-Wert, auch in einer Gruppe mit anderer Quelle. Fehlt eine Quelle (zum Beispiel weil die Grafikkarte schläft), gilt der Prozessor. Die Oberfläche benutzt dieselbe Funktion für die gelbe Linie.
- **`temps.rs`, `too_hot`:** Ab 95 °C bei Prozessor oder Grafikkarte laufen alle gesteuerten Lüfter voll.
- **`mod.rs`, `with_gpu`:** Die Grafikkarte wird nur gelesen, wenn ein Lüfter sie braucht. Bei NVIDIA startet das jedes Mal `nvidia-smi`.
- **`hwmon.rs`, `readings`:** Alle Temperatursensoren mit einem Schlüssel wie `nvme#2/temp1`: Chip-Name, der wievielte Chip mit diesem Namen, Nummer des Fühlers. Die Ordner `hwmon0`, `hwmon1` … eignen sich nicht, weil sie sich beim Neustart ändern können. Bei mehreren gleichen Chips (zwei SSDs) kann auch die Reihenfolge wechseln, das lässt sich so nicht ganz ausschließen.

## Tray (`src/tray.rs`)

- **Schließen:** Das Fenster wird nur versteckt, wenn der Schalter an ist und es wirklich ein Tray gibt (`desktop_has_tray` fragt über `busctl`). GNOME hat ohne Erweiterung keins, dort beendet sich die App normal.
- **`is_visible`:** Ist das Fenster versteckt, liest der Hintergrund-Thread keine Sensoren. Die Lüfter regelt sowieso der eigene Dienst.
- **`run_event_loop_until_quit`:** Mit dem normalen `run` würde sich die App beenden, sobald das letzte Fenster zu ist.
- **`instance.rs`:** Die erste App lauscht auf einer Datei in `XDG_RUNTIME_DIR`. Startest du die App noch einmal, meldet sich die zweite dort und beendet sich, die erste zeigt ihr Fenster.

## Eigene Sensoren und Gruppen in der Liste

- **`temps.rs`, `Sensor::Own`:** Eine Liste von Schlüsseln. Von allen, die gerade einen Wert liefern, zählt der wärmste. Erst wenn alle fehlen, gilt der Prozessor.
- **`temps.rs`, `GPU_KEY`:** NVIDIA-Karten tauchen nicht in `/sys/class/hwmon` auf. Dafür gibt es den Schlüssel `gpu`, der Wert kommt dann aus `gpu.rs`.
- **`fans_page.rs`, `chosen`:** Die Haken im Sensor-Fenster. Sie landen erst mit „Auswahl benutzen“ im Entwurf.
- **`FanCard.group`:** -1 heißt, der Lüfter ist in keiner Gruppe. Sonst zeigt die Seite das Schloss und statt der Kurve den Knopf zur Gruppe.
- **`temps.rs`, `board`:** „Mainboard“ ist der wärmste Wert von System, Spannungswandlern und Chipsatz. SSDs zählen nicht dazu. Der Chipsatz ist oft auch im Leerlauf recht warm und bestimmt dann den Wert. Wer das nicht will, wählt unter „Eigener“ nur „System“.
- **`fans-page.slint`, `PairButton`:** Der Knopf „Beide“ mit Auswahlmenü. Ist ein Paar gewählt, zeigt er dessen Namen.
- **`profile.rs`, `set_hidden`:** Ein ausgeblendeter Anschluss verlässt seine Gruppe und wird nicht mehr gesteuert. Meldet er später eine Drehzahl, holt `add_missing` ihn automatisch zurück.

## Treiber-Hilfe (`src/driver/`)

- **`plan.rs`, `diagnose`:** Entscheidet, was gezeigt wird. Lüfter steuerbar: nichts. Chip NCT668x nur lesbar: Treiber einrichten (Arch) oder Befehle zeigen. Gar kein Chip: erst suchen. Sonst: Hinweis auf eine Hilfeseite.
- **`plan.rs`, `signed_only`:** Prüft, ob der Kernel wirklich nur signierte Treiber lädt. Secure Boot allein sagt das nicht.
- **`setup.sh`:** Läuft als root über einen einzigen `pkexec`-Aufruf. Zeilen mit `@step`, `@fan` und `@result` liest `run.rs`, alles andere landet im Protokoll für die Fehleranzeige.
- **`setup.sh`, `as_user`:** Der Paketbau läuft als normaler Nutzer, `makepkg` verweigert root. Erst `pacman -U` läuft wieder als root.
- **`setup.sh`, `reboot`:** Fehlt der Ordner des laufenden Kernels, wurde der Kernel aktualisiert, aber noch nicht neu gestartet. Dann lässt sich kein Treiber dafür bauen.
- **`setup.sh`, `undo`:** Lädt der neue Treiber nicht, werden Sperre und Autostart gelöscht und der alte Treiber geladen. Das installierte Paket bleibt.
- **`setup.sh`, `test_fans`:** Stellt alle drehenden Lüfter außer der Pumpe 7 Sekunden auf 45 % und 7 Sekunden auf 100 %. Steigt die Drehzahl um mindestens 15 %, reagieren sie. Läuft der eigene Dienst, wird er dafür angehalten. `restore` stellt über `trap` alles zurück, auch bei einem Abbruch.
- **`setup.sh`, `boost`:** `msi_fan_brute_force=1` für neuere MSI-Boards. Hilft es nicht, wird es wieder entfernt.
- **`app.rs`, `while_changing_fans`:** Während die App selbst an den Lüftern arbeitet (Übernehmen, Zurücksetzen, Test, Treiber), pausiert die Suche nach blockierenden Programmen. Sonst hält sie sich kurz selbst für ein unbekanntes Programm.

## BIOS-Helfer (`src/bios/`, `src/bios_page.rs`, `ui/bios-page.slint`)

- **`vendor.rs`, `look_up`:** Fragt MSI oder ASUS nach allen BIOS-Versionen für dieses Modell. Übernommen werden nur fertige Versionen mit Prüfsumme, keine Betas.
- **`vendor.rs`, `msi`:** Drei Dinge müssen passen: der Board-Code (`7E51` aus `MS-7E51`), der Dateiname und das erste Zeichen der Version. Das erste Zeichen ist wichtig, weil sich manche Boards einen Code teilen (B450 Tomahawk `1.…`, B450 Tomahawk MAX `3.…`).
- **`vendor.rs`, `asus`:** Das Modell in der Antwort muss genau dem Mainboard entsprechen. „PRIME X670-P“ und „PRIME X670-P WIFI“ sind verschieden.
- **`vendor.rs`, `page`:** Adresse der Herstellerseite. Bei Gigabyte braucht sie die Revision. Meldet das Board keine (`x.x`), öffnet sich das Download-Center. Unbekannte Hersteller: Websuche.
- **`web.rs`:** Nur HTTPS und nur Adressen des Herstellers, auch nach einer Weiterleitung. Eine Datei ist erst fertig, wenn die SHA-256-Prüfsumme stimmt, vorher heißt sie `.part`. Lehnt der Hersteller ab, wird das nicht umgangen, sondern auf die Herstellerseite verwiesen.
- **`image.rs`, `fit`:** Prüft am Dateinamen, ob ein BIOS zum Board passt: ja, nein oder unklar. Bei „unklar“ muss der Nutzer selbst vergleichen. Gigabyte ist immer unklar, weil die Revision nicht im Namen steht.
- **`list.rs`, `look_up`:** Springt ein, wenn der Hersteller ablehnt oder das Board nicht kennt. Zuerst die Liste von GitHub (Zweig `main`), sonst die eingebaute Kopie von `bios-list.json`.
- **`list.rs`, `fits`:** Hersteller, Modell und Code müssen genau stimmen, bei MSI auch das erste Zeichen der Version, bei Gigabyte die Revision. Ist das installierte BIOS neuer als der Eintrag, wird er ignoriert.
- **`report.rs`, `Report`:** Baut eine Meldung, entweder „Board fehlt“ (`bios_missing`) oder „neue Version“ (`bios_entry`). Nur bei MSI sind Version und Link schon ausgefüllt. `issue_page` öffnet sie als GitHub-Issue, `send` schickt sie an den Cloudflare-Worker `dcb-feedback`, der sie ins Discord-Forum stellt.
- **`report.rs`, `broken`:** Meldung „Eintrag kaputt“ (`bios_broken`). Nur für Dateien aus der Liste, nicht bei fehlendem Internet oder vollem Laufwerk. Der Anfang der Prüfsumme steht im Titel, damit ein reparierter Eintrag später wieder gemeldet werden kann.
- **`report.rs`, `remember`:** Schon Gesendetes steht in `~/.config/dream-control-center/reported` und wird nicht noch einmal geschickt.
- **`bios_page.rs`, `send_report`:** Automatisch läuft das nur, wenn `auto-report` in den Einstellungen an ist. Ohne Zustimmung wird nichts gesendet.
- **Neuen Eintrag übernehmen:** Block aus der Meldung in `bios-list.json` einfügen, mit der Herstellerseite vergleichen, `date` und `reported` ergänzen. `cargo test` prüft, ob alles ausgefüllt ist und der Link zum Hersteller führt. Die Installationen holen sich die neue Liste beim nächsten Öffnen der BIOS-Seite.
- **Alle Einträge prüfen:** `cargo test every_download -- --ignored --nocapture` lädt jede Datei der Liste (je rund 10 bis 20 MB) und vergleicht Prüfsumme und Board. Nur für MSI-Einträge.
- **`downloads.rs`, `Watch`:** Startet mit „Herstellerseite öffnen“ und schaut alle 3 Sekunden in den Download-Ordner. Beachtet werden nur Dateien, die danach dazugekommen sind und deren Größe sich zwischen zwei Blicken nicht mehr ändert. Andere ZIP-Dateien werden ignoriert, weil der Name zum Board passen muss.
- **Prüfsumme bei Browser-Downloads:** Die richtige Prüfsumme kennt das Programm dann nicht. Es zeigt die berechnete an, damit man sie mit der Herstellerseite vergleichen kann.
- **`stick.rs`:** Zeigt nur USB-Laufwerke, auf denen nicht das System liegt. Kopiert erst unter einem Zwischennamen, liest zurück, vergleicht und benennt dann um. Liegt schon eine andere Datei mit dem Namen da, bleibt sie unberührt.
- **`stick.rs`, `COLUMNS`:** Die Spalte `NAME` muss dabei sein. Nur dann stehen Partitionen in der Ausgabe von `lsblk` unter ihrem Laufwerk. Ohne sie werden FAT32-Sticks und Systemlaufwerke nicht erkannt. Ein Test prüft das mit dem echten `lsblk`.
- **`stick.rs`, `sticks`:** Hat ein Stick eine FAT32-Partition ab 64 MB, wird nur sie angeboten. Sonst erscheint der ganze Stick zum Formatieren. Laufwerke über 2 TB werden nicht angeboten, ab 130 GB kommt eine Warnung.
- **`stick.rs`, `format`:** Vergleicht direkt vorher noch einmal Laufwerk, Größe und Seriennummer. Danach läuft `format.sh` über einen `pkexec`-Aufruf.
- **`stick.rs`, `wait_until_formatted`:** Nach dem Formatieren meldet `lsblk` FAT32 erst mit Verzögerung. Deshalb wird bis zu 10 Sekunden gewartet. Kommt die Meldung nie, zählt der Erfolg von `format.sh`.
- **`format.sh`:** Prüft als root alles noch einmal selbst, hängt den Stick aus, legt eine einzige FAT32-Partition mit dem Namen `BIOS` an. Rückgabe: 3 anderer Stick, 4 in Benutzung, 5 Programme fehlen (`dosfstools`), 1 Fehler. Bis einschließlich Aushängen wird nichts gelöscht.
- **`bios_page.rs`, `ask_format`:** Merkt sich den Stick beim Öffnen der Nachfrage. Gelöscht wird genau dieser, auch wenn sich die Liste inzwischen ändert.
- **`firmware.rs`:** `can_restart` liest aus, ob das Mainboard einen Neustart direkt ins BIOS kann. `restart` ruft `systemctl reboot --firmware-setup` auf.
- **Dateien:** Downloads liegen in `~/.cache/dream-control-center/bios`.
- **`DCC_WEB`:** Nur für Tests. Antworten kommen dann aus einem Ordner statt aus dem Internet.
- **Fenster-Icon unter Wayland:** Das Icon kommt dort nicht aus dem Programm, sondern aus dem Startmenü-Eintrag mit dem Namen `dream-control-center`. Ohne Eintrag erscheint das „W“. Bei selbst gebauten Versionen legt `packaging/desktop-entry.sh` ihn an, mit `remove` verschwindet er wieder.
