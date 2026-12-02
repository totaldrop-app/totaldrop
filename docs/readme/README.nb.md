<!-- Translated from README.md ed2154336f1e. -->
<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../docs/assets/lockup-dark.svg">
  <img src="../../docs/assets/lockup-light.svg" alt="TotalDrop" width="300">
</picture>

### Hvilken som helst fil, til hvem som helst, hvor som helst.

*Gratis og åpen kildekode. Ende-til-ende-kryptert. Ingen e-post, intet telefonnummer, ingen konto.*

**[Nettsted](https://totaldrop.app)** · **[Last ned](https://totaldrop.app/download/)** · [Veikart](https://totaldrop.app/roadmap/) · [Doner](https://totaldrop.app/donate/) · [Utgivelser](https://github.com/totaldrop-app/totaldrop/releases) · [X](https://x.com/totaldropapp) · [Instagram](https://www.instagram.com/totaldropapp/) · [Threads](https://www.threads.com/@totaldropapp)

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
<sub>[العربية](README.ar.md) · [বাংলা](README.bn.md) · [Čeština](README.cs.md) · [Dansk](README.da.md) · [Deutsch](README.de.md) · [Ελληνικά](README.el.md) · [English](../../README.md) · [Español](README.es.md) · [فارسی](README.fa.md) · [Suomi](README.fi.md) · [Français](README.fr.md) · [עברית](README.he.md) · [हिन्दी](README.hi.md) · [Magyar](README.hu.md) · [Bahasa Indonesia](README.id.md) · [Italiano](README.it.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Bahasa Melayu](README.ms.md) · **Norsk bokmål** · [Nederlands](README.nl.md) · [Polski](README.pl.md) · [Português (Brasil)](README.pt-BR.md) · [Português (Portugal)](README.pt-PT.md) · [Română](README.ro.md) · [Русский](README.ru.md) · [Svenska](README.sv.md) · [Kiswahili](README.sw.md) · [ไทย](README.th.md) · [Türkçe](README.tr.md) · [Українська](README.uk.md) · [اردو](README.ur.md) · [Tiếng Việt](README.vi.md) · [简体中文](README.zh-Hans.md) · [繁體中文](README.zh-Hant.md)</sub>
<!-- /languages -->

<br>

<img src="../../docs/assets/android.png" alt="TotalDrop på Android: startskjermen i lyst og mørkt tema, og en overføring som har kommet fram og er bekreftet" width="820">

</div>

> [!NOTE]
> Denne oversettelsen er et utkast og blir gjennomgått. [Den engelske versjonen](../../README.md) er referansen.

---

## Hvorfor TotalDrop

| | |
| :--- | :--- |
| **En kort kode er alt som trengs.** | Velg filer og få en kode som `7-harbor-rocket`. Les den høyt eller vis QR-koden; den andre personen skriver den inn, og filene kommer fram. |
| **Kryptert ende-til-ende, og du kan sjekke det.** | Begge skjermene viser de samme fire ordene før noe overføres. Hvis de er ulike, stopp. |
| **Ingenting å registrere seg for.** | Ingen konto, e-post eller telefonnummer. Valgfrie kontoer planlegges slik at serveren ikke lagrer noen konto i det hele tatt: enhetene dine holder den selv, og du skriver aldri inn en ID ([utforming](../../docs/hesap.md)). |
| **Rett fra enhet til enhet, hvor som helst.** | Møteserveren bare introduserer de to enhetene for hverandre og lagrer ingen egne logger; som enhver server ser den IP-adressene deres, og Cloudflare, som driver den, lagrer et utvalg av forespørslene i minst 31 dager. Enhetene kobler direkte over internett der det er mulig. Når en ruter eller brannmur står i veien, bærer en reléserver trafikken uten å kunne lese den. |
| **Hjemme på systemet ditt.** | Appene følger systemets lyse eller mørke tema, aksentfarge, språk og innstilling for redusert bevegelse. Linux-appen er native Qt 6 på Wayland og henter også skrifter, hjørner og ikoner fra temaer i KDE Plasma, Hyprland og Omarchy fortløpende. |
| **Gratis, for godt.** | Åpen kildekode, finansiert av donasjoner. Ingen reklame, ingen sporing, ikke noe betalt nivå for det grunnleggende. |

<p align="center">
  <img src="../../docs/assets/linux.png" alt="Linux-appen på Omarchy, i skrivebordets farger, skrifttyper og ikoner" width="560">
  <br><sub>Linux-appen på Omarchy: farger, hjørner, skrifttyper og ikoner kommer fra skrivebordet.</sub>
</p>

---

## Last ned

| Plattform | Hent den | Merknader |
| --- | --- | --- |
| **Linux** (x86-64) | [Arch / Omarchy](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst) · [Debian / Ubuntu](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop_0.3.0.beta.7-1_amd64.deb) · [Fedora](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0.beta.7-1.fc44.x86_64.rpm) · [Flatpak](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0-beta.7-x86_64.flatpak) | 0.3.0-beta.7, Qt 6.8 eller nyere |
| **Linux** (ARM64) | [Debian / Ubuntu](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop_0.3.0.beta.7-1_arm64.deb) · [Fedora](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0.beta.7-1.fc44.aarch64.rpm) · [Flatpak](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0-beta.7-aarch64.flatpak) | 0.3.0-beta.7, Qt 6.8 eller nyere |
| **Android** | [Bli med i betaen](mailto:hello@totaldrop.app?subject=TotalDrop%20Android%20beta) | 0.3.0-beta.7, Android 15 eller nyere, Google Play etter invitasjon |
| **Kommandolinje** | `cargo install --git https://github.com/totaldrop-app/totaldrop totaldrop-cli` | Linux, macOS, Windows |
| **Windows, macOS, iOS** | Kommer | Microsoft Store signerer Windows-appen; Apple-signering for macOS og iOS er det donasjonene betaler for først |

Bruk én Linux-pakke om gangen. Flatpak-pakken og .pkg-, .deb- eller .rpm-pakken deler ett navn, så mens den ene er åpen, henter start av den andre det åpne vinduet frem i stedet for å åpne et nytt.

Hver pakke bygges av CI fra en tagget commit, aldri på en utviklers maskin. Hvis du vil sjekke en pakke før du installerer den, sammenlign den med utgivelsens `SHA256SUMS` og bekreft hvor den ble bygget:

```bash
gh attestation verify totaldrop_0.3.0.beta.7-1_amd64.deb --repo totaldrop-app/totaldrop
```

> [!NOTE]
> **Beta.** Koden har ennå ikke vært gjennom en uavhengig sikkerhetsrevisjon, så ikke stol på den for sensitive filer.

---

## Slik fungerer det

```mermaid
flowchart LR
    A["Kort kode<br/>(7-harbor-rocket / QR)"] --> B["Møtetjener<br/>(kun introduksjon)"]
    B --> C["CPace PAKE<br/>(1 gjetning / overføring)"]
    C --> D["Direkte QUIC<br/>(eller kryptert relé)"]
    D --> E["Noise XXpsk3<br/>+ ML-KEM-768"]
    E --> F["4-ords bekreftelse<br/>og STREAM BLAKE3"]
```

1. Avsenderen ber møteserveren om en kort kode. Koden er den eneste hemmeligheten de to personene deler.
2. Begge enhetene gjør koden om til en sterk nøkkel med **CPace**. En angriper får én gjetning per overføring og kan ikke teste koder offline.
3. De kobler direkte over **QUIC** (TLS 1.3 med festede rå offentlige nøkler) og kjører **Noise XXpsk3 med ML-KEM-768**, som er utformet for å stå imot fremtidige kvantedatamaskiner.
4. Filene krypteres i blokker (STREAM), så hver del autentiseres idet den kommer fram.

Protokollen er beskrevet i *TotalDrop Protocol v0*. Beslutninger som ble tatt under implementeringen, står i [docs/protocol-v0.1-notes.md](../../docs/protocol-v0.1-notes.md), og hva hver server kan og ikke kan se, står i [trusselmodellen](../../docs/tehdit-modeli.md) (på tyrkisk) og [personvernerklæringen](https://totaldrop.app/privacy).

---

## På ditt språk

TotalDrop snakker 35 språk og følger tallformatene i regionen din. Engelsk og tyrkisk er gjennomgått; de andre 33 er utkast som morsmålsbrukere sjekker, så appene beholder sikkerhetstekstene (bekreftelse, feil kode, godta og avslå) på engelsk til et språk er gjennomgått. Nettstedet og appene har dem alle, fra Android og Linux 0.3.0-beta.1.

Har du sett en klønete setning? [Hjelp til med å oversette](../../docs/ceviri.md).

---

## Støtt prosjektet

TotalDrop forblir gratis fordi folk bidrar. Donasjonene betaler for reléserveren, Apple Developer Program for kodesignering på macOS og iOS, og en uavhengig sikkerhetsrevisjon før 1.0. Hver kostnad, linje for linje, og hvor mye som er samlet inn så langt: [totaldrop.app/donate](https://totaldrop.app/donate/).

<a href="https://opencollective.com/totaldrop"><img src="https://img.shields.io/badge/Donate%20on%20Open%20Collective-1F87FF?logo=opencollective&logoColor=white&style=flat-square" alt="Doner via Open Collective"></a>

Du kan også hjelpe ved å [rapportere feil](https://github.com/totaldrop-app/totaldrop/issues/new/choose), oversette eller teste på datamaskinen din.

---

## For utviklere

<details>
<summary><strong>Oppbygging av repositoriet</strong></summary>

| Sti | Hva det er | Lisens |
| --- | --- | --- |
| `crates/totaldrop-crypto` | Suite TD0: CPace, nøkkelavledning, kryptering av postkasse og økt, enhetsnøkler, blokkryptering med STREAM | MIT OR Apache-2.0 |
| `crates/totaldrop-proto` | Overføringskoder, grenser, trygge stier, alle protokollmeldinger (CBOR) | MIT OR Apache-2.0 |
| `crates/totaldrop-core` | Klientmotor: kontakt med møteserveren, QUIC med rå offentlige nøkler, Noise XXpsk3 + ML-KEM-768, overføring | MIT OR Apache-2.0 |
| `crates/totaldrop-l10n` | Grensesnittekst for Rust-programmene: språkforhandling, ICU-meldinger, flertallsformer, regionale tallformater | MIT OR Apache-2.0 |
| `crates/totaldrop-cli` | Kommandolinjeklienten `totaldrop` | GPL-3.0-or-later |
| `l10n/` | Alle grensesnittstrenger, delt av Android, Linux og CLI ([oversettelse](../../docs/ceviri.md)) | MIT OR Apache-2.0 |
| `linux/` | Linux-skrivebordsapp: Qt 6 og QML oppå `totaldrop-core`, native Wayland | GPL-3.0-or-later |
| `packaging/` | Linux-pakker, hvert format for seg: Arch (`PKGBUILD`), Debian (`debian/`), RPM (`.spec`) | GPL-3.0-or-later |
| `app/` | Android-app (Flutter); iOS senere | GPL-3.0-or-later |
| `site/` | totaldrop.app, download.totaldrop.app og siden som QR-lenker åpner | GPL-3.0-or-later; fonts SIL OFL 1.1 |
| `fuzz/` | Fuzz-mål for hver parser | MIT OR Apache-2.0 |
| `server/totaldrop-rendezvous` | Møteserver i Rust, for egen drift og tester | AGPL-3.0-or-later |
| `server/rendezvous-worker` | Den samme serveren på Cloudflare Workers, for `rendezvous.totaldrop.app` | AGPL-3.0-or-later |

Bibliotekene har tillatende lisenser slik at alle kan bygge videre på protokollen; appene er GPL og serverne AGPL. Se [LICENSING.md](../../LICENSING.md).

Hver plattform har sin egen versjon, sin egen tag (`linux-v…`, `android-v…`) og sin egen CI-arbeidsflyt, så én kan lanseres uten å røre de andre. Slik fungerer brancher og utgivelser: [docs/gelistirme.md](../../docs/gelistirme.md) (på tyrkisk) og [docs/versioning.md](../../docs/versioning.md). Designregler: [docs/tasarim.md](../../docs/tasarim.md) og arkitekturbeslutninger: [docs/kararlar](../../docs/kararlar/README.md) (på tyrkisk).

</details>

<details>
<summary><strong>Bygg</strong></summary>

```bash
cargo test
cargo build --release
```

Prøv en overføring på én maskin, i tre terminaler:

```bash
# 1. a local rendezvous server
./target/release/totaldrop-rendezvous 127.0.0.1:4000

# 2. the sender prints a code such as 3-harbor-rocket
TOTALDROP_SERVER=ws://127.0.0.1:4000 ./target/release/totaldrop send ./photos

# 3. the receiver
TOTALDROP_SERVER=ws://127.0.0.1:4000 ./target/release/totaldrop receive 3-harbor-rocket
```

Begge sider viser de samme fire bekreftelsesordene. Ukryptert `ws://` godtas bare for en server på samme maskin; alt annet må være `wss://`.

Prosjektet sikter alltid mot den nyeste stabile Rust-versjonen (festet i `rust-toolchain.toml`); rustup installerer den ved første bygg.

**Linux-appen** (krever Qt 6.8 eller nyere: `qt6-base`, `qt6-declarative`, `qt6-wayland`, `qt6-svg`):

```bash
cargo run --release -p totaldrop-linux
packaging/build.sh arch   # or deb, rpm: a package in dist/packages/, built in a container
```

</details>

### Bidrag og sikkerhet

Les [CONTRIBUTING.md](../../CONTRIBUTING.md) før du åpner en pull request, og våre [atferdsregler](../../CODE_OF_CONDUCT.md). Spørsmål hører hjemme i [SUPPORT.md](../../SUPPORT.md). Rapporter sårbarheter privat slik det er beskrevet i [SECURITY.md](../../SECURITY.md), aldri i en offentlig sak.
