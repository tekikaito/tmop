# German word list

The words TMOP uses in German, so that the same thing has the same name on every page. It is for everybody who writes or
reads the texts in [`src/i18n/de.txt`](../../src/i18n/de.txt); that file says at its top how it is written.

Rules for the texts:

- The reader is not addressed: no "du" and no "Sie". A question or a button is an infinitive ("Datei löschen?",
  "Abbrechen"), a hint is impersonal.
- Technical error messages of the system stay English, with a translated sentence in front:
  "Löschen fehlgeschlagen: Access is denied."
- "Speicher" is never used alone, as it can mean both memory ("Arbeitsspeicher") and disk space ("Speicherplatz").
- Units, PID, CPU, GPU and VRAM stay. "/s" stays, "{} s ago" is "vor {} s".
- A length of time in a sentence is "Std." and "Min." ("vor 2 Std. 5 Min.", days "Tg." or "Tage"); "h" and "min" stand only in tables, tiles and beside graphs.
- Figures keep the decimal point on every page ("0.5/s", "41.2 Wh"): there is one way to write numbers, for all languages.
- "…" follows the word without a space: "Wird gelesen…", "Durchsuchen…".
- The hint in a filter box is "Filter:" and what it looks at: "Filter: Name, Pfad".
- Where German speakers normally use the English word, the English word stays: "Dark Mode", not "Dunkelmodus".
- "stays English" marks a word that is not translated on purpose.
- The command line, `--dump`, `--json`, the MCP server, the keys of files and what a model is told are never translated.

## Pages and navigation

| English | German | Note |
|---|---|---|
| Summary | Übersicht |  |
| Performance | Leistung | sidebar: Leistung |
| Processes | Prozesse |  |
| Docker | Docker | stays English |
| System Info | Systeminformationen | sidebar: System |
| App history | App-Verlauf | sidebar: Verlauf |
| Startup apps | Autostart |  |
| Users | Benutzer |  |
| Services | Dienste |  |
| Power & Freq | Energie & Takt |  |
| Flight Recorder | Flight Recorder | stays English; sidebar: Recorder |
| Connections | Verbindungen | sidebar: Netzverb. |
| Installed Apps | Installierte Apps | sidebar: Apps |
| Drivers | Treiber |  |
| Kernel modules | Kernelmodule | Linux |
| Kernel extensions | Kernel-Erweiterungen | macOS; sidebar: Kexts |
| Disk Space | Speicherplatz | sidebar: Platz |
| Benchmarks | Benchmarks | stays English; sidebar: Tests |
| Findings | Befunde |  |
| Settings | Einstellungen | sidebar: Einstell. |

## Header, status bar, popout and the icon beside the clock

| English | German | Note |
|---|---|---|
| Open TMOP / Exit | TMOP öffnen / Beenden | menu of the icon |
| Refresh now | Jetzt aktualisieren |  |
| Low power | Energiesparmodus | the same word as the setting |
| Native providers healthy | Datenquellen OK | short, for a window 900 points wide |
| Generation | Messung | the number of the sample |
| Up (status bar) | Betriebszeit |  |
| held | letzter Wert | a reading that is kept from before; „zuletzt“ behind a figure in a small tile |
| 12 s ago / 3 min ago (on an old value) | vor 12 s / vor 3 min | in front of the value's line, so it stays when the line is shortened |
| No new readings | Keine Messwerte | status bar, no longer than "Datenquellen OK"; as a sentence "Seit 30 s keine neuen Messwerte." |
| Last readings 12 s ago. | Stand: vor 12 s. | header of the compact mode |
| Compact mode / Full view | Kompaktmodus / Volle Ansicht |  |
| Memory / Disk (compact mode) | RAM / Disk | where „Arbeitsspeicher“ and „Datenträger“ have no room; the tooltips have the long words |
| DISK | DISK | header and popout only, where "Datenträger" has no room |
| NET / MEM / POWER | NETZ / RAM / ENERGIE | tiles of the popout |
| Skin | Skin | stays English |
| Minimize / Maximize / Restore / Close | Minimieren / Maximieren / Verkleinern / Schließen | window buttons |
| Ctrl / Shift / Del / Enter | Strg / Umschalt / Entf / Eingabe | names of keys; Alt and Esc stay |

## Settings

| English | German | Note |
|---|---|---|
| Appearance | Darstellung |  |
| Graphs | Diagramme |  |
| General | Allgemein |  |
| Alerts | Warnungen |  |
| Window management | Fensterverwaltung |  |
| Other options | Weitere Optionen |  |
| Skins and files | Skins und Dateien |  |
| About | Info |  |
| History | Verlauf |  |
| Assistant | Assistent |  |
| Notification area | Infobereich |  |
| Task Manager | Task-Manager | „Windows-Task-Manager“ |
| grouped / separate (GPUs, disks) | gruppiert / einzeln |  |
| built-in (theme, colour) | mitgeliefert |  |
| Theme | Design |  |
| System / Dark / Light | System / Dark / Light | the modes stay English: „Zum Dark Mode wechseln“, never „Dunkelmodus“; a palette is described in German: „Dunkle Farbpalette“ |
| Palette | Farbpalette | their names stay English: „Classic Dark“, „Starry Night“ |
| Plain / With drawings / Your palettes (list of palettes) | Schlicht / Mit Zeichnungen / Eigene Farbpaletten |  |
| Decorations | Dekoration | the small drawings of a theme |
| Keep a history of readings | Messwerte im Verlauf speichern |  |
| Low-power mode | Energiesparmodus |  |
| Popout skin | Popout-Skin |  |
| High frequency visuals | Flüssige Animationen |  |
| Real-time update speed | Aktualisierungsgeschwindigkeit |  |
| Paused (Update speed) | Angehalten |  |
| Default start page | Startseite |  |
| Always on top | Immer im Vordergrund |  |
| Start with Windows | Mit Windows starten |  |
| shortcut (to open TMOP) | Tastenkombination |  |
| notification | Desktopbenachrichtigung |  |
| limit | Grenzwert | of an alert |
| on battery / on mains power | im Akkubetrieb / bei Netzbetrieb |  |
| history multiplier | Länge des Verlaufs |  |
| Compress older history | Älteren Verlauf stauchen |  |
| Highlight | hervorheben |  |
| Update source | Updatequelle |  |
| Release notes / release page | Release Notes / Release-Seite |  |
| Skip this version / Later | Diese Version überspringen / Später |  |
| administrator permission | Administratorberechtigung |  |
| security software | Sicherheitssoftware |  |
| Dismiss | Ausblenden | a banner |
| Reset | Zurücksetzen |  |

## Table columns and measured values

| English | German | Note |
|---|---|---|
| Status | Status |  |
| Memory | Arbeitsspeicher | never „Speicher“ alone |
| Disk | Datenträger |  |
| Network | Netzwerk |  |
| Disk read / Disk write | Gelesen / Geschrieben (Datenträger) |  |
| Peak memory | Höchster Arbeitsspeicher |  |
| Page faults | Seitenfehler |  |
| Command line | Befehlszeile |  |
| Threads | Threads | stays English |
| Handles | Handles | stays English |
| Session | Sitzung |  |
| Priority | Priorität |  |
| Parent PID | Übergeordnete PID | PID stays |
| Parent | Übergeordneter Prozess |  |
| Commit size | Zugesicherter Speicher |  |
| Working set | Arbeitssatz |  |
| Image path | Abbildpfad |  |
| Power (est.) | Energie (geschätzt) | „Leistung“ is the page Performance |
| Publisher | Herausgeber |  |
| Size | Größe |  |
| Modified | Geändert |  |
| Location | Speicherort |  |
| Process | Prozess |  |
| Protocol | Protokoll | for event logs write „Ereignisprotokoll“ |
| Local address | Lokale Adresse |  |
| Remote address | Remoteadresse |  |
| endpoint | Endpunkt | Connections |
| Throughput | Durchsatz |  |
| State | Status | „Zustand“ where State and Status are in one table |
| Scope | Bereich | connections; for installed apps: „Gilt für“ |
| Image | Image | Docker only; stays English |
| Container / Containers | Container | stays English |
| Stack / Stacks | Stack / Stacks | stays English |
| Volumes | Volumes | stays English |
| Networks | Netzwerke |  |
| Active time | Aktive Zeit |  |
| Utilization | Auslastung |  |
| Clock speed | Takt |  |
| Base speed | Basisgeschwindigkeit |  |
| Cores / Logical processors | Kerne / Logische Prozessoren |  |
| Up time | Betriebszeit |  |
| In use | In Verwendung |  |
| Available | Verfügbar |  |
| Committed | Zugesichert | short in a narrow table: VRAM / RAM |
| Cached | Im Cache |  |
| Dedicated memory / Shared memory | Dedizierter / Gemeinsam genutzter Speicher |  |
| Receive / Send | Empfangen / Senden |  |
| Thermals | Temperaturen |  |
| Mem / Memory (small tiles, trend) | RAM | where „Arbeitsspeicher“ has no room |
| last {} (time shown) | Zeitraum {} |  |
| now (end of a graph) | jetzt |  |
| Speed (memory) | Geschwindigkeit |  |
| Boost speed / Fastest core | Boost-Geschwindigkeit / Schnellster Kern | „Boost“ stays |
| Physical cores | Physische Kerne |  |
| socket (of a CPU) | Sockel |  |
| Kernel time | Kernelzeit |  |
| Virtual machine / Virtualization | Virtueller Computer / Virtualisierung |  |
| Page file / Swap | Auslagerungsdatei / Swap | Windows / Linux, macOS |
| Hard faults / Page-ins | Harte Seitenfehler / Page-ins | Windows, Linux / macOS |
| Pages read | Gelesene Seiten |  |
| Unified memory | Gemeinsamer Arbeitsspeicher | one memory for CPU and GPU; „Gemeinsamer RAM“ in a column |
| Engine (of a GPU) | Modul | the names of the engines stay; a Docker engine is „Engine“ |
| Power (of a GPU) | Leistungsaufnahme | „Watt“ in a column |
| Hot spot / Memory junction | Hotspot / VRAM-Sperrschicht | temperatures of a GPU |
| Read / Write (a rate) | Lesen / Schreiben | „Lesegeschwindigkeit“, „Schreibgeschwindigkeit“ |
| Link speed / of link | Verbindungsgeschwindigkeit / der Verbindung |  |
| Thermal zone | Temperaturzone |  |
| Storage used | Belegter Speicherplatz |  |
| Power plan / Power profile / Energy mode | Energiesparplan / Energieprofil / Energiemodus | Windows / Linux / macOS |
| Disk 0 | Datenträger 0 |  |
| 2 / 5 running (a count of containers) | 2 / 5 aktiv | one container „wird ausgeführt“ |
| N/A | k. A. |  |
| solid / dashed (line of a graph) | Linie / Striche |  |
| sample | Messwert |  |
| peak | Höchstwert | „max.“ in brackets behind a figure |
| idle level | Leerlaufwert | of the CPU power |
| scope: Local / Link-local | Lokal / Link-lokal | LAN, Loopback, Multicast and Internet stay |

## Buttons and actions

| English | German | Note |
|---|---|---|
| End task | Task beenden |  |
| End task tree… | Prozessstruktur beenden… |  |
| Force quit | Sofort beenden |  |
| Suspend / Resume | Anhalten / Fortsetzen | „Anhalten“ is not used for Stop |
| Run new task | Neuen Task ausführen |  |
| Run as administrator | Als Administrator ausführen |  |
| Open file location | Dateipfad öffnen |  |
| Properties | Eigenschaften |  |
| Search online | Online suchen |  |
| Create dump file | Dump-Datei erstellen |  |
| Set priority | Priorität festlegen |  |
| Set affinity… | Zugehörigkeit festlegen… |  |
| View details | Details anzeigen |  |
| Find what's using a file… | Dateinutzung ermitteln… |  |
| Group by app | Nach App gruppieren |  |
| Tree view | Strukturansicht |  |
| Refresh | Aktualisieren |  |
| Cancel | Abbrechen |  |
| Delete | Löschen |  |
| Remove | Entfernen |  |
| Delete permanently | Endgültig löschen |  |
| Move to {} | In den {} verschieben | {} = Papierkorb |
| Restart | Neu starten |  |
| Start / Stop | Starten / Beenden |  |
| Enable / Disable | Aktivieren / Deaktivieren |  |
| Send | Senden |  |
| Test | Testen |  |
| Scan / Stop scan | Scannen / Scan abbrechen |  |
| Clean up | Aufräumen |  |
| Browse… | Durchsuchen… |  |
| Don't ask again | Nicht mehr nachfragen |  |
| {mode}: turn off | {mode}: deaktivieren |  |
| Send signal | Signal senden | Linux, macOS; the names of the signals stay |
| Go to services | Zu den Diensten |  |
| Continue | Fortfahren |  |
| Retry as {who} | Als {who} wiederholen |  |
| memory dump | Memory Dump | masculine; „Speicherabbild“ only in the names German Windows gives its own files |
| I know what I'm doing | Risiko verstanden |  |

## States and ratings

| English | German | Note |
|---|---|---|
| Running | Wird ausgeführt |  |
| Suspended | Angehalten |  |
| Not responding | Keine Rückmeldung |  |
| Stopped | Beendet |  |
| Starting / Stopping | Wird gestartet / Wird beendet |  |
| Paused | Angehalten |  |
| Boot / System / Automatic / Manual / Disabled | Systemstart / System / Automatisch / Manuell / Deaktiviert |  |
| Enabled | Aktiviert |  |
| Failed | Fehlgeschlagen |  |
| Apps | Apps | stays English |
| Background processes | Hintergrundprozesse |  |
| Access denied | Zugriff verweigert |  |
| Low / Below normal / Normal / Above normal / High / Realtime | Niedrig / Niedriger als normal / Normal / Höher als normal / Hoch / Echtzeit |  |
| Efficiency mode | Effizienzmodus |  |
| Established | Hergestellt |  |
| Listening | Abhören |  |
| Open / Closed (connection) | Offen / Geschlossen | other states of TCP keep the names of the protocol |
| Exited | Beendet | a process |
| Read-only | Schreibgeschützt |  |
| Asleep | Im Ruhezustand |  |
| Held | Letzter Wert |  |
| not available on this system yet | auf diesem System noch nicht verfügbar |  |
| has no reading | hat keinen Messwert |  |
| Everything looks good. | Alles in Ordnung. |  |
| Elevated / Critical | Erhöht / Kritisch | the PC's health in the popout is „auffällig“: „Zustand auffällig“ |
| Info / Warning / Error / Critical | Info / Warnung / Fehler / Kritisch |  |
| Safe to remove | Unbedenklich entfernbar |  |
| Check first | Erst prüfen |  |
| Your decision | Eigene Entscheidung |  |

## Assistant

| English | German | Note |
|---|---|---|
| Explain these candidates | Diese Kandidaten erklären |  |
| Diagnose these findings | Diese Befunde untersuchen |  |
| What is sent? / What was sent? | Was wird gesendet? / Was wurde gesendet? |  |
| What may be sent | Was gesendet werden darf |  |
| Numbers | Zahlen | name of a privacy level; the same everywhere |
| Names | Namen | name of a privacy level |
| Paths | Pfade | name of a privacy level |
| A model on this PC | Modell auf diesem PC |  |
| A model at another address | Modell unter anderer Adresse | „Modell unter einer anderen Adresse“ has no room beside its neighbours |
| Key | Schlüssel |  |
| your network | eigenes Netzwerk |  |
| Store / Remove (a key) | Speichern / Entfernen |  |
| use of a tool | Verwendung eines Werkzeugs |  |
| with a schema / without a schema | mit Schema / ohne Schema |  |
| token limit | Token-Grenze |  |
| to think (a model) | nachdenken |  |
| key store | Schlüsselspeicher |  |
| service | Anbieter | of the assistant; a Windows service is „Dienst“ |
| Answer from a model. It can be wrong. | Antwort eines Modells. Sie kann falsch sein. |  |
| The model suggests: {word}. | Vorschlag des Modells: {word}. |  |
| remove it / check it first / keep it | entfernen / erst prüfen / behalten |  |
| What the findings can mean | Mögliche Bedeutung der Befunde |  |
| What you can do next | Mögliche nächste Schritte |  |

## Findings and disk space

| English | German | Note |
|---|---|---|
| finding | Befund |  |
| candidate | Kandidat |  |
| Clean-up candidates | Aufräumkandidaten |  |
| Recorded problems | Aufgezeichnete Probleme |  |
| read in part | teilweise gelesen |  |
| Drive health | Laufwerkszustand | the drive is „Laufwerk“ there; „Datenträger 0“ stays as a name |
| Devices (Device Manager) | Geräte (Geräte-Manager) |  |
| Seen {} times | {}-mal aufgetreten |  |
| Keep the list of clean-up candidates | Liste der Aufräumkandidaten speichern | Keep = speichern here |
| kept copy | behaltene Kopie |  |
| Possible leftovers | Mögliche Überreste |  |
| Old installers and archives | Alte Installationsdateien und Archive |  |
| Large files not changed for a year | Große, seit einem Jahr unveränderte Dateien |  |
| Duplicate files | Doppelte Dateien |  |
| Folder map | Ordnerkarte |  |
| Recycle Bin | Papierkorb | also for Trash |
| Windows Disk Cleanup | Datenträgerbereinigung (Windows) |  |
| Clock (frequency) | Takt | Clock history = Taktverlauf, per-core clock = Takt pro Kern |
| CPU package power | CPU-Paketleistung |  |
| Battery / Battery health | Akku / Zustand | macOS calls its settings page „Batterie“ |
| Plugged in / On battery (as a value) | Netzbetrieb / Akkubetrieb |  |
| Power source | Stromquelle |  |
| AC | Netzstrom |  |
| Charging / Discharging | Wird geladen / Wird entladen | with a figure: „Lädt mit“ / „Entlädt mit“ |
| Fully charged | Vollständig geladen |  |
| charge cycles | Zyklen |  |
| power policy | Energierichtlinie | of the processor |
| processor state (minimum, maximum) | Prozessorzustand | „Minimaler“ / „Maximaler“ |
| Sleep after | Standby nach | a setting of the power plan |
| Low Power Mode (macOS) | Stromsparmodus | TMOP's own mode is the „Energiesparmodus“ |
| Balanced / Power saver / Performance (Linux profiles) | Ausgeglichen / Energiesparen / Leistung | as GNOME names them |
| installed (plans) | vorhanden |  |
| offered | verfügbar |  |
| Average | Mittelwert |  |
| Recording (a file) | Aufzeichnung | to record: aufzeichnen |
| Playback / to play back | Wiedergabe / abspielen |  |
| Flight ring | Zwischenspeicher | the last minutes the recorder keeps |
| Sample (a reading taken) | Messwert |  |
| Process event | Prozessereignis |  |
| Note (in the list of events) | Hinweis |  |
| Folder | Ordner | not „Verzeichnis“ |
| File manager | Dateimanager | Explorer and Finder keep their names |
| Source (of findings) | Quelle |  |
| Record (in a log) | Eintrag | in a log of the system; „Aufzeichnung“ is a recording of TMOP |
| Not decoded | nicht dekodierbar |  |
| Read in part | teilweise gelesen |  |
| Not judged | nicht bewertet |  |
| Severity: Info / Warning / Error / Critical | Info / Warnung / Fehler / Kritisch |  |
| Location (of a file) | Speicherort |  |
| Installed (date) | Seit | title of the date column; „Installiert“ does not fit at 900 points |
| Machine (64-bit) / (32-bit) | PC (64 Bit) / (32 Bit) | where an app is registered |
| Desktop entry | Desktopdatei | Linux |
| Uninstall registry keys | Uninstall-Schlüssel der Registrierung |  |
| Run (a test) / Run all | Starten / Alle starten |  |
| Queue | Warteschlange |  |
| Sequential / random read | Sequenziell / zufällig lesen |  |
| Bandwidth / latency | Bandbreite / Latenz |  |
| Unbuffered / buffered | Ungepuffert / gepuffert |  |
| Best (result) | Bestwert |  |
| service (of the system) | Dienst | a systemd unit is „Unit“ |
| Service Control Manager | Dienststeuerungs-Manager |  |
| Start / Stop / Restart (a service) | Starten / Beenden / Neu starten |  |
| Running / Stopped / Paused (state of a service) | Wird ausgeführt / Beendet / Angehalten |  |
| Boot / System / Automatic / Manual / Disabled (start type) | Systemstart / System / Automatisch / Manuell / Deaktiviert |  |
| Startup apps / startup entry | Autostart / Autostarteintrag |  |
| Sign-in | Anmeldung |  |
| Registry | Registrierung |  |
| driver / kernel module / kernel extension | Treiber / Kernelmodul / Kernel-Erweiterung |  |
| Third party | Drittanbieter |  |
| Own process / Shared process (of a service) | Eigenständig / Gemeinsam |  |
| Company | Firma |  |
| Secure Boot | Sicherer Start |  |
| Display adapters | Grafikkarten |  |
| Registered owner | Registriert für |  |
| Domain / workgroup | Domäne / Gruppe |  |
| I/O | E/A |  |
| Up time / last boot | Betriebszeit / Systemstart |  |
| Busiest | Am aktivsten |  |
| top apps | aktivste Apps |  |
| scan | Scan | of a drive or folder |
| Analyze (view of Disk Space) | Analysieren |  |
| Candidates (view of Disk Space) | Kandidaten |  |
| item (file or folder to delete) | Element |  |
| Goes to (where a deleted item ends up) | Ziel |  |
| deleted for good / permanently | endgültig gelöscht | never softer, never only „gelöscht“ |
| freed (disk space) | freigegeben |  |
| Will be skipped | Wird übersprungen |  |
| safety check / delete check | Sicherheitsprüfung / Löschprüfung |  |
| setup file | Installationsdatei |  |
| disk image | Datenträgerabbild |  |
| app data | App-Daten |  |
| home folder | Home-Ordner | Linux, macOS |
| mount point | Einhängepunkt |  |
| drive root | Stammverzeichnis des Laufwerks |  |
| virtual machine disk | Datenträger einer virtuellen Maschine |  |
| keyring / keychain | Schlüsselbund |  |
| credentials | Zugangsdaten | the store of Windows is „Anmeldeinformationsspeicher“ |
| game saves | Spielstände |  |
| Fixed / Removable / Network / Optical (drive) | Fest / Wechseldatenträger / Netzwerk / Optisch | „Wechselbar“ on a card without room, with the whole word in its tooltip |
| File types / Largest files (tabs) | Typen / Größte Dateien |  |
| Modified (a file) | Geändert |  |
| Compare / Compare again | Vergleichen / Erneut vergleichen |  |
| password | Kennwort | also in Kennwortdatenbank, Kennwortspeicher; never „Passwort“ |
| tab | Tab | never „Registerkarte“ |
| CPU package | CPU-Paket |  |
| runtime (container) | Laufzeitumgebung |  |
| cooling policy | Systemkühlungsrichtlinie |  |
| refusing to delete … | … wird nicht gelöscht |  |
| the entries of Windows Disk Cleanup | the names German Windows shows | not checked against Windows: `vol_retail`, `vol_indexer`, `vol_internet`, `vol_offline_pages`, `vol_temporary_sync`, `vol_setup_active`, `vol_versions`, `vol_defender`. `vol_reset_logs` is clearer than the name in Windows on purpose |
| Prune (unused objects) | Prune | on buttons and headings, with what it is about behind a colon: „Prune: beendete…“, „Prune: unbenutzte Images“. The question below says in German what happens: „Entfernt alle …“ |
| dangling (image) | Dangling | on buttons, headings and labels; „verwaist“ in the question, with „Dangling“ in brackets |
| Pull (an image) | Pull | on buttons and headings: „Pull“, „Pull Image“; „herunterladen“ in sentences |
| Compose up | Compose up | stays English; the menu entry is „Mit Compose-Datei starten“ |
| Down (a stack) | Beenden und entfernen |  |
| Kill (a container) | Kill | on a button; „sofort beenden“ in sentences and in what was done |
| Pause / Resume (a container) | Anhalten / Fortsetzen |  |
| Inspect | Inspect |  |
| Stats | Stats |  |
| Logs, Exec | Logs, Exec | stay English |
| Container, Image, Volume, Stack, Host, Engine | the same | nouns of German; the plurals are Container, Images, Volumes, Stacks, Hosts, Engines |
| Net rx / tx | Netz ein / aus |  |
| Block read / write | Lesen / Schreiben |  |
| Mode (of a file) | Rechte |  |
| restart policy | Neustartrichtlinie |  |
| Endpoint | Endpunkt |  |
