<!-- Translated from README.md ed2154336f1e. -->
<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../docs/assets/lockup-dark.svg">
  <img src="../../docs/assets/lockup-light.svg" alt="TotalDrop" width="300">
</picture>

### Jede Datei, an jeden, überall.

*Kostenlos und quelloffen. Ende-zu-Ende-verschlüsselt. Keine E-Mail, keine Telefonnummer, kein Konto.*

**[Website](https://totaldrop.app)** · **[Herunterladen](https://totaldrop.app/download/)** · [Roadmap](https://totaldrop.app/roadmap/) · [Spenden](https://totaldrop.app/donate/) · [Releases](https://github.com/totaldrop-app/totaldrop/releases) · [X](https://x.com/totaldropapp) · [Instagram](https://www.instagram.com/totaldropapp/) · [Threads](https://www.threads.com/@totaldropapp)

[![CI](https://img.shields.io/github/actions/workflow/status/totaldrop-app/totaldrop/ci.yml?branch=main&event=push&style=flat-square&label=CI)](https://github.com/totaldrop-app/totaldrop/actions/workflows/ci.yml)
[![Linux](https://img.shields.io/github/v/release/totaldrop-app/totaldrop?filter=linux-v*&include_prereleases&style=flat-square&label=Linux&color=6D4AE0)](https://github.com/totaldrop-app/totaldrop/releases?q=linux&expanded=true)
[![Android](https://img.shields.io/badge/Android-closed%20beta-6D4AE0?style=flat-square)](https://totaldrop.app/download/)
[![Core](https://img.shields.io/badge/Core-Rust%20%7C%20unsafe%20forbidden-dea584?style=flat-square)](../../crates/)
[![Formal Proofs](https://img.shields.io/badge/Tamarin-Formal%20Proofs-00756b?style=flat-square)](../../formal/README.md)
[![Languages](https://img.shields.io/badge/Interface-35%20Languages%20%284%20RTL%29-1E47B8?style=flat-square)](../../l10n/)
[![License](https://img.shields.io/badge/License-GPL--3.0%20%C2%B7%20MIT%2FApache--2.0%20%C2%B7%20AGPL--3.0-22184F?style=flat-square)](../../LICENSING.md)

[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/totaldrop-app/totaldrop/badge)](https://scorecard.dev/viewer/?uri=github.com/totaldrop-app/totaldrop)
[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/16332/badge)](https://www.bestpractices.dev/projects/16332)
[![Open Collective](https://img.shields.io/badge/Open%20Collective-donate-1F87FF?style=flat-square&logo=opencollective&logoColor=white)](https://opencollective.com/totaldrop)

<!-- languages -->
<sub>[العربية](README.ar.md) · [বাংলা](README.bn.md) · [Čeština](README.cs.md) · [Dansk](README.da.md) · **Deutsch** · [Ελληνικά](README.el.md) · [English](../../README.md) · [Español](README.es.md) · [فارسی](README.fa.md) · [Suomi](README.fi.md) · [Français](README.fr.md) · [עברית](README.he.md) · [हिन्दी](README.hi.md) · [Magyar](README.hu.md) · [Bahasa Indonesia](README.id.md) · [Italiano](README.it.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Bahasa Melayu](README.ms.md) · [Norsk bokmål](README.nb.md) · [Nederlands](README.nl.md) · [Polski](README.pl.md) · [Português (Brasil)](README.pt-BR.md) · [Português (Portugal)](README.pt-PT.md) · [Română](README.ro.md) · [Русский](README.ru.md) · [Svenska](README.sv.md) · [Kiswahili](README.sw.md) · [ไทย](README.th.md) · [Türkçe](README.tr.md) · [Українська](README.uk.md) · [اردو](README.ur.md) · [Tiếng Việt](README.vi.md) · [简体中文](README.zh-Hans.md) · [繁體中文](README.zh-Hant.md)</sub>
<!-- /languages -->

<br>

<img src="../../docs/assets/android.png" alt="TotalDrop auf Android: der Startbildschirm hell und dunkel sowie eine Übertragung, die angekommen ist und geprüft wurde" width="820">

</div>

> [!NOTE]
> Diese Übersetzung ist ein Entwurf und wird geprüft. Maßgeblich ist die [englische Fassung](../../README.md).

---

## Warum TotalDrop

| | |
| :--- | :--- |
| **Ein kurzer Code genügt.** | Wählen Sie Dateien aus und Sie erhalten einen Code wie `7-harbor-rocket`. Lesen Sie ihn vor oder zeigen Sie den QR-Code; die andere Person gibt ihn ein, und die Dateien kommen an. |
| **Ende-zu-Ende-verschlüsselt, und Sie können es prüfen.** | Beide Bildschirme zeigen dieselben vier Wörter, bevor etwas übertragen wird. Stimmen sie nicht überein, brechen Sie ab. |
| **Keine Anmeldung.** | Kein Konto, keine E-Mail, keine Telefonnummer. Optionale Konten sind so geplant, dass der Server überhaupt kein Konto speichert: Ihre Geräte halten es selbst, und Sie tippen nie eine Kennung ein ([Konzept](../../docs/hesap.md)). |
| **Direkt von Gerät zu Gerät, überall.** | Der Vermittlungsserver stellt die beiden Geräte nur einander vor und speichert selbst keine Protokolle; wie jeder Server sieht er ihre IP-Adressen, und Cloudflare, das ihn betreibt, speichert mindestens 31 Tage lang eine Stichprobe der Anfragen. Die Geräte verbinden sich über das Internet direkt, wo immer es geht. Steht ein Router oder eine Firewall im Weg, transportiert ein Relay-Server den Verkehr, ohne ihn lesen zu können. |
| **Auf Ihrem System zu Hause.** | Die Apps folgen dem hellen oder dunklen Design des Systems, seiner Akzentfarbe, seiner Sprache und der Einstellung für reduzierte Bewegung. Die Linux-App ist natives Qt 6 unter Wayland und übernimmt außerdem live Schriften, Ecken und Symbole aus den Designs von KDE Plasma, Hyprland und Omarchy. |
| **Kostenlos, für immer.** | Quelloffen und durch Spenden finanziert. Keine Werbung, kein Tracking, kein kostenpflichtiger Tarif für die Grundfunktionen. |

<p align="center">
  <img src="../../docs/assets/linux.png" alt="Die Linux-App unter Omarchy, in den Farben, Schriften und Symbolen des Desktops" width="560">
  <br><sub>Die Linux-App unter Omarchy: Farben, Ecken, Schriften und Symbole kommen vom Desktop.</sub>
</p>

---

## Herunterladen

| Plattform | Bezugsquelle | Hinweise |
| --- | --- | --- |
| **Linux** (x86-64) | [Arch / Omarchy](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst) · [Debian / Ubuntu](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop_0.3.0.beta.7-1_amd64.deb) · [Fedora](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0.beta.7-1.fc44.x86_64.rpm) · [Flatpak](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0-beta.7-x86_64.flatpak) | 0.3.0-beta.7, Qt 6.8 oder neuer |
| **Linux** (ARM64) | [Debian / Ubuntu](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop_0.3.0.beta.7-1_arm64.deb) · [Fedora](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0.beta.7-1.fc44.aarch64.rpm) · [Flatpak](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0-beta.7-aarch64.flatpak) | 0.3.0-beta.7, Qt 6.8 oder neuer |
| **Android** | [An der Beta teilnehmen](mailto:hello@totaldrop.app?subject=TotalDrop%20Android%20beta) | 0.3.0-beta.7, Android 15 oder neuer, Google Play auf Einladung |
| **Kommandozeile** | `cargo install --git https://github.com/totaldrop-app/totaldrop totaldrop-cli` | Linux, macOS, Windows |
| **Windows, macOS, iOS** | In Arbeit | Die Windows-App signiert der Microsoft Store; die Apple-Signatur für macOS und iOS bezahlen Spenden als Erstes |

Verwenden Sie unter Linux jeweils nur ein Paket. Das Flatpak und das .pkg-, .deb- oder .rpm-Paket teilen sich einen Namen: Ist eines geöffnet, holt der Start des anderen das offene Fenster nach vorn, statt ein zweites zu öffnen.

Jedes Paket wird von der CI aus einem getaggten Commit gebaut, nie auf dem Rechner eines Entwicklers. Um ein Paket vor der Installation zu prüfen, vergleichen Sie es mit den `SHA256SUMS` des Releases und prüfen Sie, wo es gebaut wurde:

```bash
gh attestation verify totaldrop_0.3.0.beta.7-1_amd64.deb --repo totaldrop-app/totaldrop
```

> [!NOTE]
> **Beta.** Der Code wurde noch nicht unabhängig auf Sicherheit geprüft. Verlassen Sie sich daher bei sensiblen Dateien bitte nicht darauf.

---

## So funktioniert es

```mermaid
flowchart LR
    A["Kurzer Code<br/>(7-harbor-rocket / QR)"] --> B["Rendezvous<br/>(nur Vermittlung)"]
    B --> C["CPace PAKE<br/>(1 Versuch / Übertragung)"]
    C --> D["Direktes QUIC<br/>(oder verschlüsseltes Relay)"]
    D --> E["Noise XXpsk3<br/>+ ML-KEM-768"]
    E --> F["4-Wort-Prüfung<br/>&amp; STREAM BLAKE3"]
```

1. Der Absender bittet den Vermittlungsserver um einen kurzen Code. Der Code ist das einzige Geheimnis, das die beiden Personen teilen.
2. Beide Geräte machen aus dem Code mit **CPace** einen starken Schlüssel. Ein Angreifer hat pro Übertragung einen Versuch und kann Codes nicht offline testen.
3. Sie verbinden sich direkt über **QUIC** (TLS 1.3 mit fest hinterlegten öffentlichen Rohschlüsseln) und führen **Noise XXpsk3 mit ML-KEM-768** aus, das darauf ausgelegt ist, auch künftigen Quantencomputern standzuhalten.
4. Dateien werden in Blöcken verschlüsselt (STREAM), sodass jedes Stück beim Eintreffen authentifiziert wird.

Das Protokoll ist in *TotalDrop Protocol v0* beschrieben. Entscheidungen, die bei der Implementierung getroffen wurden, stehen in [docs/protocol-v0.1-notes.md](../../docs/protocol-v0.1-notes.md). Was jeder Server sehen kann und was nicht, steht im [Bedrohungsmodell](../../docs/tehdit-modeli.md) (auf Türkisch) und in der [Datenschutzerklärung](https://totaldrop.app/privacy).

---

## In Ihrer Sprache

TotalDrop spricht 35 Sprachen und folgt den Zahlenformaten Ihrer Region. Englisch und Türkisch sind geprüft; die anderen 33 sind Entwürfe, die Muttersprachler gerade prüfen. Deshalb behalten die Apps die Sicherheitstexte (Prüfung, falscher Code, Annehmen und Ablehnen) auf Englisch, bis eine Sprache geprüft ist. Die Website und die Apps haben sie alle, ab Android und Linux 0.3.0-beta.1.

Einen holprigen Satz entdeckt? [Beim Übersetzen helfen](../../docs/ceviri.md).

---

## Das Projekt unterstützen

TotalDrop bleibt kostenlos, weil Menschen etwas beitragen. Spenden bezahlen den Relay-Server, das Apple Developer Program für die Codesignatur unter macOS und iOS und ein unabhängiges Sicherheitsaudit vor 1.0. Alle Kosten, Posten für Posten, und was bisher gesammelt wurde: [totaldrop.app/donate](https://totaldrop.app/donate/).

<a href="https://opencollective.com/totaldrop"><img src="https://img.shields.io/badge/Donate%20on%20Open%20Collective-1F87FF?logo=opencollective&logoColor=white&style=flat-square" alt="Über Open Collective spenden"></a>

Sie können auch helfen, indem Sie [Fehler melden](https://github.com/totaldrop-app/totaldrop/issues/new/choose), übersetzen oder auf Ihrem Desktop testen.

---

## Für Entwickler

<details>
<summary><strong>Aufbau des Repositorys</strong></summary>

| Pfad | Was es ist | Lizenz |
| --- | --- | --- |
| `crates/totaldrop-crypto` | Suite TD0: CPace, Schlüsselableitung, Mailbox- und Sitzungsverschlüsselung, Geräteschlüssel, STREAM-Blockverschlüsselung | MIT OR Apache-2.0 |
| `crates/totaldrop-proto` | Übertragungscodes, Limits, Pfadsicherheit, jede Netzwerknachricht (CBOR) | MIT OR Apache-2.0 |
| `crates/totaldrop-core` | Client-Engine: Vermittlung, QUIC mit öffentlichen Rohschlüsseln, Noise XXpsk3 + ML-KEM-768, Übertragung | MIT OR Apache-2.0 |
| `crates/totaldrop-l10n` | Oberflächentexte für die Rust-Programme: Sprachaushandlung, ICU-Nachrichten, Pluralformen, regionale Zahlenformate | MIT OR Apache-2.0 |
| `crates/totaldrop-cli` | Der Kommandozeilen-Client `totaldrop` | GPL-3.0-or-later |
| `l10n/` | Alle Oberflächentexte, gemeinsam genutzt von Android, Linux und der CLI ([Übersetzen](../../docs/ceviri.md)) | MIT OR Apache-2.0 |
| `linux/` | Linux-Desktop-App: Qt 6 und QML über `totaldrop-core`, natives Wayland | GPL-3.0-or-later |
| `packaging/` | Linux-Pakete, jedes Format für sich: Arch (`PKGBUILD`), Debian (`debian/`), RPM (`.spec`) | GPL-3.0-or-later |
| `app/` | Android-App (Flutter); iOS später | GPL-3.0-or-later |
| `site/` | totaldrop.app, download.totaldrop.app und die Seite, die QR-Links öffnen | GPL-3.0-or-later; fonts SIL OFL 1.1 |
| `fuzz/` | Fuzz-Ziele für jeden Parser | MIT OR Apache-2.0 |
| `server/totaldrop-rendezvous` | Vermittlungsserver in Rust, zum Selbsthosten und für Tests | AGPL-3.0-or-later |
| `server/rendezvous-worker` | Derselbe Server auf Cloudflare Workers, für `rendezvous.totaldrop.app` | AGPL-3.0-or-later |

Die Bibliotheken stehen unter freizügigen Lizenzen, damit jeder auf dem Protokoll aufbauen kann; die Apps stehen unter der GPL, die Server unter der AGPL. Siehe [LICENSING.md](../../LICENSING.md).

Jede Plattform hat ihre eigene Version, ihren eigenen Tag (`linux-v…`, `android-v…`) und ihren eigenen CI-Workflow, sodass eine Plattform veröffentlicht werden kann, ohne die anderen anzufassen. Wie Branches und Releases funktionieren: [docs/gelistirme.md](../../docs/gelistirme.md) (auf Türkisch) und [docs/versioning.md](../../docs/versioning.md). Designregeln: [docs/tasarim.md](../../docs/tasarim.md) und Architekturentscheidungen: [docs/kararlar](../../docs/kararlar/README.md) (auf Türkisch).

</details>

<details>
<summary><strong>Bauen</strong></summary>

```bash
cargo test
cargo build --release
```

Probieren Sie eine Übertragung auf einem einzigen Rechner aus, in drei Terminals:

```bash
# 1. a local rendezvous server
./target/release/totaldrop-rendezvous 127.0.0.1:4000

# 2. the sender prints a code such as 3-harbor-rocket
TOTALDROP_SERVER=ws://127.0.0.1:4000 ./target/release/totaldrop send ./photos

# 3. the receiver
TOTALDROP_SERVER=ws://127.0.0.1:4000 ./target/release/totaldrop receive 3-harbor-rocket
```

Beide Seiten zeigen dieselben vier Prüfwörter. Unverschlüsseltes `ws://` wird nur für einen Server auf demselben Rechner akzeptiert; alles andere muss `wss://` sein.

Das Projekt zielt immer auf die neueste stabile Rust-Version (festgelegt in `rust-toolchain.toml`); rustup installiert sie beim ersten Build.

**Linux-App** (benötigt Qt 6.8 oder neuer: `qt6-base`, `qt6-declarative`, `qt6-wayland`, `qt6-svg`):

```bash
cargo run --release -p totaldrop-linux
packaging/build.sh arch   # or deb, rpm: a package in dist/packages/, built in a container
```

</details>

### Mitwirken und Sicherheit

Lesen Sie [CONTRIBUTING.md](../../CONTRIBUTING.md) und unseren [Verhaltenskodex](../../CODE_OF_CONDUCT.md), bevor Sie einen Pull Request öffnen. Fragen gehören in [SUPPORT.md](../../SUPPORT.md). Bitte melden Sie Sicherheitslücken vertraulich, wie in [SECURITY.md](../../SECURITY.md) beschrieben, und niemals in einem öffentlichen Issue.
