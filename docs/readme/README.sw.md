<!-- Translated from README.md ed2154336f1e. -->
<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../docs/assets/lockup-dark.svg">
  <img src="../../docs/assets/lockup-light.svg" alt="TotalDrop" width="300">
</picture>

### Faili yoyote, kwa mtu yeyote, popote.

*Bure na chanzo huria. Imesimbwa fiche kutoka mwanzo hadi mwisho. Hakuna barua pepe, nambari ya simu wala akaunti.*

**[Tovuti](https://totaldrop.app)** · **[Pakua](https://totaldrop.app/download/)** · [Ramani ya maendeleo](https://totaldrop.app/roadmap/) · [Changia](https://totaldrop.app/donate/) · [Matoleo](https://github.com/totaldrop-app/totaldrop/releases) · [X](https://x.com/totaldropapp) · [Instagram](https://www.instagram.com/totaldropapp/) · [Threads](https://www.threads.com/@totaldropapp)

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
<sub>[العربية](README.ar.md) · [বাংলা](README.bn.md) · [Čeština](README.cs.md) · [Dansk](README.da.md) · [Deutsch](README.de.md) · [Ελληνικά](README.el.md) · [English](../../README.md) · [Español](README.es.md) · [فارسی](README.fa.md) · [Suomi](README.fi.md) · [Français](README.fr.md) · [עברית](README.he.md) · [हिन्दी](README.hi.md) · [Magyar](README.hu.md) · [Bahasa Indonesia](README.id.md) · [Italiano](README.it.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Bahasa Melayu](README.ms.md) · [Norsk bokmål](README.nb.md) · [Nederlands](README.nl.md) · [Polski](README.pl.md) · [Português (Brasil)](README.pt-BR.md) · [Português (Portugal)](README.pt-PT.md) · [Română](README.ro.md) · [Русский](README.ru.md) · [Svenska](README.sv.md) · **Kiswahili** · [ไทย](README.th.md) · [Türkçe](README.tr.md) · [Українська](README.uk.md) · [اردو](README.ur.md) · [Tiếng Việt](README.vi.md) · [简体中文](README.zh-Hans.md) · [繁體中文](README.zh-Hant.md)</sub>
<!-- /languages -->

<br>

<img src="../../docs/assets/android.png" alt="TotalDrop kwenye Android: skrini ya mwanzo katika mwanga na giza, na uhamishaji uliofika na kuthibitishwa" width="820">

</div>

> [!NOTE]
> Tafsiri hii ni rasimu na inakaguliwa. Toleo la [Kiingereza](../../README.md) ndilo marejeleo.

---

## Kwa nini TotalDrop

| | |
| :--- | :--- |
| **Msimbo mfupi unatosha.** | Chagua faili na upate msimbo kama `7-harbor-rocket`. Usome kwa sauti au uonyeshe msimbo wa QR; mtu mwingine anauandika na faili zinafika. |
| **Imesimbwa fiche kutoka mwanzo hadi mwisho, na unaweza kuikagua.** | Skrini zote mbili zinaonyesha maneno manne yale yale kabla chochote hakijatumwa. Yakitofautiana, simama. |
| **Hakuna cha kujisajili.** | Hakuna akaunti, barua pepe wala nambari ya simu. Akaunti za hiari zinapangwa ili seva isihifadhi akaunti yoyote: vifaa vyako ndivyo vinavyoishikilia, na hutawahi kuandika kitambulisho ([muundo](../../docs/hesap.md)). |
| **Moja kwa moja kutoka kifaa hadi kifaa, popote.** | Seva ya kukutanisha hutambulisha vifaa viwili tu na haihifadhi kumbukumbu zake yenyewe; kama seva yoyote, inaona anwani zao za IP, na Cloudflare, inayoiendesha, huhifadhi sampuli ya maombi kwa angalau siku 31. Vifaa huunganishwa moja kwa moja kupitia intaneti popote inapowezekana. Ruta au ngome ikiwa kizuizi, seva ya kati hubeba trafiki ambayo haiwezi kuisoma. |
| **Nyumbani kwenye mfumo wako.** | Programu hufuata mandhari ya mwanga au giza ya mfumo, rangi ya msisitizo, lugha na mpangilio wa kupunguza mwendo. Programu ya Linux ni Qt 6 asilia kwenye Wayland na pia huchukua fonti, pembe na aikoni kutoka kwenye mandhari ya KDE Plasma, Hyprland na Omarchy papo hapo. |
| **Bure, daima.** | Chanzo huria na inafadhiliwa kwa michango. Hakuna matangazo, hakuna ufuatiliaji, hakuna kiwango cha kulipia kwa mambo ya msingi. |

<p align="center">
  <img src="../../docs/assets/linux.png" alt="Programu ya Linux kwenye Omarchy, katika rangi, fonti na aikoni za eneo-kazi" width="560">
  <br><sub>Programu ya Linux kwenye Omarchy: rangi, pembe, fonti na aikoni zinatoka kwenye eneo-kazi.</sub>
</p>

---

## Pakua

| Mfumo | Ipate | Maelezo |
| --- | --- | --- |
| **Linux** (x86-64) | [Arch / Omarchy](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst) · [Debian / Ubuntu](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop_0.3.0.beta.7-1_amd64.deb) · [Fedora](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0.beta.7-1.fc44.x86_64.rpm) · [Flatpak](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0-beta.7-x86_64.flatpak) | 0.3.0-beta.7, Qt 6.8 au mpya zaidi |
| **Linux** (ARM64) | [Debian / Ubuntu](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop_0.3.0.beta.7-1_arm64.deb) · [Fedora](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0.beta.7-1.fc44.aarch64.rpm) · [Flatpak](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0-beta.7-aarch64.flatpak) | 0.3.0-beta.7, Qt 6.8 au mpya zaidi |
| **Android** | [Jiunge na beta](mailto:hello@totaldrop.app?subject=TotalDrop%20Android%20beta) | 0.3.0-beta.7, Android 15 au mpya zaidi, Google Play kwa mwaliko |
| **Mstari wa amri** | `cargo install --git https://github.com/totaldrop-app/totaldrop totaldrop-cli` | Linux, macOS, Windows |
| **Windows, macOS, iOS** | Inakuja | Microsoft Store hutia sahihi programu ya Windows; utiaji sahihi wa Apple kwa macOS na iOS ndicho kitu cha kwanza ambacho michango italipia |

Tumia kifurushi kimoja cha Linux kwa wakati mmoja. Flatpak na kifurushi cha .pkg, .deb au .rpm vinashiriki jina moja, kwa hivyo kimoja kikiwa wazi, kuanzisha kingine huleta dirisha lililo wazi mbele badala ya kufungua dirisha la pili.

Kila kifurushi hujengwa na CI kutoka kwa commit yenye tagi, kamwe si kwenye mashine ya msanidi programu. Ili kukagua kifurushi kabla ya kukisakinisha, kilinganishe na `SHA256SUMS` ya toleo hilo na uthibitishe kilipojengwa:

```bash
gh attestation verify totaldrop_0.3.0.beta.7-1_amd64.deb --repo totaldrop-app/totaldrop
```

> [!NOTE]
> **Beta.** Msimbo bado haujafanyiwa ukaguzi huru wa usalama, kwa hiyo tafadhali usiutegemee kwa faili nyeti.

---

## Jinsi inavyofanya kazi

```mermaid
flowchart LR
    A["Msimbo mfupi<br/>(7-harbor-rocket / QR)"] --> B["Seva ya kukutana<br/>(utambulisho pekee)"]
    B --> C["CPace PAKE<br/>(jaribio 1 / uhamisho)"]
    C --> D["QUIC ya moja kwa moja<br/>(au relay iliyosimbwa)"]
    D --> E["Noise XXpsk3<br/>+ ML-KEM-768"]
    E --> F["Uthibitisho wa maneno 4<br/>na STREAM BLAKE3"]
```

1. Mtumaji anaomba msimbo mfupi kutoka kwa seva ya kukutanisha. Msimbo huo ndiyo siri pekee ambayo watu wawili wanashiriki.
2. Vifaa vyote viwili hugeuza msimbo kuwa ufunguo imara kwa **CPace**. Mshambulizi anapata kukisia mara moja tu kwa kila uhamishaji na hawezi kujaribu misimbo nje ya mtandao.
3. Vinaunganishwa moja kwa moja kupitia **QUIC** (TLS 1.3 pamoja na funguo ghafi za umma zilizobanwa) na huendesha **Noise XXpsk3 pamoja na ML-KEM-768**, ambayo imeundwa kustahimili kompyuta za kwanta za siku zijazo.
4. Faili husimbwa fiche kwa vipande (STREAM), kwa hiyo kila kipande huthibitishwa kinapofika.

Itifaki imeelezwa katika *TotalDrop Protocol v0*. Maamuzi yaliyofanywa wakati wa kuitekeleza yako katika [docs/protocol-v0.1-notes.md](../../docs/protocol-v0.1-notes.md), na kile ambacho kila seva inaweza na isichoweza kuona kiko katika [mfano wa vitisho](../../docs/tehdit-modeli.md) (kwa Kituruki) na [sera ya faragha](https://totaldrop.app/privacy).

---

## Katika lugha yako

TotalDrop inapatikana katika lugha 35 na hufuata miundo ya nambari ya eneo lako. Kiingereza na Kituruki vimekaguliwa; zile 33 nyingine ni rasimu ambazo wazungumzaji asilia wanazikagua, kwa hiyo programu huacha maandishi ya usalama (uthibitishaji, msimbo usio sahihi, kukubali na kukataa) kwa Kiingereza hadi lugha ikaguliwe. Tovuti na programu zina zote, kuanzia Android na Linux 0.3.0-beta.1.

Umeona sentensi isiyokaa vizuri? [Saidia kutafsiri](../../docs/ceviri.md).

---

## Saidia mradi

TotalDrop inabaki bure kwa sababu watu wanachangia. Michango hulipia seva ya kati, Apple Developer Program kwa ajili ya kutia sahihi msimbo kwenye macOS na iOS, na ukaguzi huru wa usalama kabla ya toleo 1.0. Kila gharama, mstari kwa mstari, na kiasi kilichopatikana hadi sasa: [totaldrop.app/donate](https://totaldrop.app/donate/).

<a href="https://opencollective.com/totaldrop"><img src="https://img.shields.io/badge/Donate%20on%20Open%20Collective-1F87FF?logo=opencollective&logoColor=white&style=flat-square" alt="Changia kupitia Open Collective"></a>

Unaweza pia kusaidia kwa [kuripoti hitilafu](https://github.com/totaldrop-app/totaldrop/issues/new/choose), kutafsiri, au kujaribu kwenye kompyuta yako ya mezani.

---

## Kwa wasanidi programu

<details>
<summary><strong>Mpangilio wa hazina</strong></summary>

| Njia | Ni nini | Leseni |
| --- | --- | --- |
| `crates/totaldrop-crypto` | Suite TD0: CPace, utoaji wa funguo, usimbaji fiche wa sanduku la barua na kipindi, funguo za kifaa, usimbaji fiche wa vipande kwa STREAM | MIT OR Apache-2.0 |
| `crates/totaldrop-proto` | Misimbo ya uhamishaji, mipaka, usalama wa njia, kila ujumbe wa mtandao (CBOR) | MIT OR Apache-2.0 |
| `crates/totaldrop-core` | Injini ya mteja: seva ya kukutanisha, QUIC yenye funguo ghafi za umma, Noise XXpsk3 + ML-KEM-768, uhamishaji | MIT OR Apache-2.0 |
| `crates/totaldrop-l10n` | Maandishi ya kiolesura kwa programu za Rust: uchaguzi wa lugha, jumbe za ICU, wingi, nambari za kieneo | MIT OR Apache-2.0 |
| `crates/totaldrop-cli` | Mteja wa mstari wa amri `totaldrop` | GPL-3.0-or-later |
| `l10n/` | Kila mfuatano wa kiolesura, unaoshirikiwa na Android, Linux na CLI ([kutafsiri](../../docs/ceviri.md)) | MIT OR Apache-2.0 |
| `linux/` | Programu ya Linux ya eneo-kazi: Qt 6 na QML juu ya `totaldrop-core`, Wayland asilia | GPL-3.0-or-later |
| `packaging/` | Vifurushi vya Linux, kila muundo peke yake: Arch (`PKGBUILD`), Debian (`debian/`), RPM (`.spec`) | GPL-3.0-or-later |
| `app/` | Programu ya Android (Flutter); iOS baadaye | GPL-3.0-or-later |
| `site/` | totaldrop.app, download.totaldrop.app na ukurasa ambao viungo vya QR hufungua | GPL-3.0-or-later; fonts SIL OFL 1.1 |
| `fuzz/` | Malengo ya fuzz kwa kila kichanganuzi | MIT OR Apache-2.0 |
| `server/totaldrop-rendezvous` | Seva ya kukutanisha kwa Rust, kwa kujiendeshea mwenyewe na majaribio | AGPL-3.0-or-later |
| `server/rendezvous-worker` | Seva hiyo hiyo kwenye Cloudflare Workers, kwa `rendezvous.totaldrop.app` | AGPL-3.0-or-later |

Maktaba zina leseni huru ili mtu yeyote aweze kujenga juu ya itifaki; programu ni GPL na seva ni AGPL. Tazama [LICENSING.md](../../LICENSING.md).

Kila mfumo una toleo lake, tagi (`linux-v…`, `android-v…`) na mtiririko wa kazi wa CI, kwa hiyo mmoja unaweza kutolewa bila kugusa mingine. Jinsi matawi na matoleo yanavyofanya kazi: [docs/gelistirme.md](../../docs/gelistirme.md) (kwa Kituruki) na [docs/versioning.md](../../docs/versioning.md). Kanuni za muundo: [docs/tasarim.md](../../docs/tasarim.md) na maamuzi ya usanifu: [docs/kararlar](../../docs/kararlar/README.md) (kwa Kituruki).

</details>

<details>
<summary><strong>Kujenga</strong></summary>

```bash
cargo test
cargo build --release
```

Jaribu uhamishaji kwenye mashine moja, katika vituo vitatu vya amri:

```bash
# 1. a local rendezvous server
./target/release/totaldrop-rendezvous 127.0.0.1:4000

# 2. the sender prints a code such as 3-harbor-rocket
TOTALDROP_SERVER=ws://127.0.0.1:4000 ./target/release/totaldrop send ./photos

# 3. the receiver
TOTALDROP_SERVER=ws://127.0.0.1:4000 ./target/release/totaldrop receive 3-harbor-rocket
```

Pande zote mbili zinaonyesha maneno manne yale yale ya uthibitishaji. `ws://` isiyosimbwa fiche inakubaliwa tu kwa seva iliyo kwenye mashine ile ile; vinginevyo lazima iwe `wss://`.

Mradi daima unalenga Rust thabiti mpya zaidi (imebanwa katika `rust-toolchain.toml`); rustup huisakinisha kwenye ujenzi wa kwanza.

**Programu ya Linux** (inahitaji Qt 6.8 au mpya zaidi: `qt6-base`, `qt6-declarative`, `qt6-wayland`, `qt6-svg`):

```bash
cargo run --release -p totaldrop-linux
packaging/build.sh arch   # or deb, rpm: a package in dist/packages/, built in a container
```

</details>

### Kuchangia na usalama

Soma [CONTRIBUTING.md](../../CONTRIBUTING.md) kabla ya kufungua pull request, pamoja na [kanuni zetu za maadili](../../CODE_OF_CONDUCT.md). Maswali yaende kwa [SUPPORT.md](../../SUPPORT.md). Tafadhali ripoti udhaifu kwa faragha kama ilivyoelezwa katika [SECURITY.md](../../SECURITY.md), kamwe si katika issue ya umma.
