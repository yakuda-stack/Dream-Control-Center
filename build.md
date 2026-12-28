# Build status / Baufortschritt

## English

**Done**
- [x] Project skeleton (Rust + Slint, EN/DE)
- [x] Mainboard detection
- [x] Overview page (read only)
- [x] `--report` for testers
- [x] Overview tested on real hardware (MAG X870 Tomahawk WiFi)

**Next**
- [x] Own fan service (root, systemd): curves from a config file, back to BIOS control on stop, crash or missing sensor (`--fan-daemon`, `--fan-restore`, unit file in `packaging/`)
- [x] Install the fan service from the app (one password prompt via polkit), first test on real hardware worked
- [x] Detect other fan control (CoolerControl) and stop it on request (`--fan-blockers`, `--fan-stop-blockers`, polkit via pkexec)
- [x] Warning banner in the app (red line, Fix button, stop prompt, name only if it cannot be stopped). Whole flow clicked through in a virtual display with fake services; stopping CoolerControl works on the real system
- [x] Settings page with the list of blocked programs (bottom of the sidebar, above the mainboard name): stopped by us → button Start again; unknown manual fans → entry without name. Stop also hands the fans back to the BIOS
- [x] Gear icon for the settings (position may still change)
- [x] Stop until restart or disable permanently, release from the settings
- [x] Pick an unknown program from the running services
- [ ] Pick programs that are not a service (idea)
- [ ] Corsair devices, see OpenLinkHub in `docs/notizen.md`
- [x] Fan control without an open window
- [x] App in the tray
- [x] Own temperature sensor
- [x] Hide unused fan connectors
- [x] Fans page: Quiet / Normal / Fast, own curve
- [x] Fans page: groups, profile per fan, add and remove points, free curves (setting)
- [x] Fans page: processor, graphics card, both or mainboard as temperature source
- [x] Driver help for NCT6687 (Arch automatic, others with commands), fan test. Only tested with a simulated system
- [ ] Driver help: Debian, Ubuntu and Fedora automatic, it87 for Gigabyte
- [ ] Naming fans
- [ ] Updates page with two tabs: system and drivers / BIOS and UEFI
- [ ] Drivers: find missing ones and install them the distro's way (pacman + AUR, apt, dnf)
- [x] BIOS helper: copy a file to a USB stick (all vendors)
- [x] BIOS helper: format the stick to FAT32 after a confirmation
- [x] BIOS helper: automatic download with checksum (MSI, ASUS)
- [x] BIOS helper: shared list on GitHub with reports by GitHub issue or without account (Discord)
- [ ] BIOS list: check reports automatically on GitHub
- [ ] BIOS helper: real test with MSI and ASUS, automatic download for Gigabyte and ASRock
- [ ] Profile import / export
- [ ] Lighting page via OpenRGB: same effects on all devices (RAM first)
- [ ] Lighting: add more effects as files
- [ ] Lighting (idea): read the effect stored in the device where possible and turn it into an own editable effect
- [x] Reset button: hand all fans back to the BIOS
- [ ] Packaging: AUR, AppImage, install script, release_launcher.py

## Deutsch

**Fertig**
- [x] Grundgerüst (Rust + Slint, EN/DE)
- [x] Mainboard-Erkennung
- [x] Übersicht (nur lesend)
- [x] `--report` für Tester
- [x] Übersicht auf echter Hardware getestet (MAG X870 Tomahawk WiFi)

**Offen**
- [x] Eigener Lüfter-Dienst (Root, systemd): Kurven aus einer Konfigurationsdatei, zurück zur BIOS-Steuerung bei Stopp, Absturz oder fehlendem Sensor (`--fan-daemon`, `--fan-restore`, Unit-Datei in `packaging/`)
- [x] Lüfter-Dienst aus der App installieren (eine Passwortabfrage über polkit), erster Test auf echter Hardware klappt
- [x] Andere Lüftersteuerung (CoolerControl) erkennen und auf Wunsch stoppen (`--fan-blockers`, `--fan-stop-blockers`, polkit über pkexec)
- [x] Warnzeile in der App (rote Zeile, Knopf Beheben, Stopp-Abfrage, nur Name wenn es nicht gestoppt werden kann). Ganzer Ablauf im virtuellen Bildschirm mit Dienst-Attrappen durchgeklickt, CoolerControl stoppen klappt am echten System
- [x] Einstellungen-Seite mit Liste der blockierten Programme (unten in der Seitenleiste, über dem Mainboard-Namen): von uns gestoppt → Knopf Wieder starten; unbekannte manuelle Lüfter → Eintrag ohne Namen. Stoppen gibt die Lüfter außerdem ans BIOS zurück
- [x] Zahnrad-Symbol für die Einstellungen (Position kann sich noch ändern)
- [x] Bis zum Neustart stoppen oder dauerhaft deaktivieren, Freigeben in den Einstellungen
- [x] Unbekanntes Programm aus den laufenden Diensten auswählen
- [ ] Programme auswählen, die kein Dienst sind (Idee)
- [ ] Corsair-Geräte, siehe OpenLinkHub in `docs/notizen.md`
- [x] Lüftersteuerung ohne offenes Fenster
- [x] App im Tray
- [x] Eigener Temperatursensor
- [x] Unbenutzte Lüfter-Anschlüsse ausblenden
- [x] Lüfter-Seite: Leise / Normal / Schnell, eigene Kurve
- [x] Lüfter-Seite: Gruppen, Profil pro Lüfter, Punkte hinzufügen und löschen, freie Kurven (Einstellung)
- [x] Lüfter-Seite: Prozessor, Grafikkarte, beide oder Mainboard als Temperaturquelle
- [x] Treiber-Hilfe für NCT6687 (Arch automatisch, andere mit Befehlen), Lüftertest. Nur mit nachgebautem System getestet
- [ ] Treiber-Hilfe: Debian, Ubuntu und Fedora automatisch, it87 für Gigabyte
- [ ] Lüfter benennen
- [ ] Updates-Seite mit zwei Tabs: System und Treiber / BIOS und UEFI
- [ ] Treiber: fehlende finden und passend zur Distribution installieren (pacman + AUR, apt, dnf)
- [x] BIOS-Helfer: Datei auf USB-Stick kopieren (alle Hersteller)
- [x] BIOS-Helfer: Stick nach Nachfrage auf FAT32 formatieren
- [x] BIOS-Helfer: automatischer Download mit Prüfsumme (MSI, ASUS)
- [x] BIOS-Helfer: gemeinsame Liste auf GitHub mit Meldungen per GitHub-Issue oder ohne Konto (Discord)
- [ ] BIOS-Liste: Meldungen auf GitHub automatisch prüfen
- [ ] BIOS-Helfer: echter Test mit MSI und ASUS, automatischer Download für Gigabyte und ASRock
- [ ] Profile importieren / exportieren
- [ ] Beleuchtungs-Seite über OpenRGB: gleiche Effekte auf allen Geräten (RAM zuerst)
- [ ] Beleuchtung: weitere Effekte als Datei hinzufügen
- [ ] Beleuchtung (Idee): im Gerät gespeicherten Effekt auslesen, wo möglich, und als eigenen, änderbaren Effekt übernehmen
- [x] Knopf „Alles zurücksetzen“: Lüfter wieder dem BIOS überlassen
- [ ] Pakete: AUR, AppImage, Installationsskript, release_launcher.py
