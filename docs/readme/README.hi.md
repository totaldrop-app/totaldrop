<!-- Translated from README.md ed2154336f1e. -->
<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../docs/assets/lockup-dark.svg">
  <img src="../../docs/assets/lockup-light.svg" alt="TotalDrop" width="300">
</picture>

### कोई भी फ़ाइल, किसी को भी, कहीं भी।

*मुफ़्त और ओपन सोर्स। एंड-टू-एंड एन्क्रिप्टेड। न ईमेल, न फ़ोन नंबर, न खाता।*

**[वेबसाइट](https://totaldrop.app)** · **[डाउनलोड](https://totaldrop.app/download/)** · [रोडमैप](https://totaldrop.app/roadmap/) · [दान करें](https://totaldrop.app/donate/) · [रिलीज़](https://github.com/totaldrop-app/totaldrop/releases) · [X](https://x.com/totaldropapp) · [Instagram](https://www.instagram.com/totaldropapp/) · [Threads](https://www.threads.com/@totaldropapp)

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
<sub>[العربية](README.ar.md) · [বাংলা](README.bn.md) · [Čeština](README.cs.md) · [Dansk](README.da.md) · [Deutsch](README.de.md) · [Ελληνικά](README.el.md) · [English](../../README.md) · [Español](README.es.md) · [فارسی](README.fa.md) · [Suomi](README.fi.md) · [Français](README.fr.md) · [עברית](README.he.md) · **हिन्दी** · [Magyar](README.hu.md) · [Bahasa Indonesia](README.id.md) · [Italiano](README.it.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Bahasa Melayu](README.ms.md) · [Norsk bokmål](README.nb.md) · [Nederlands](README.nl.md) · [Polski](README.pl.md) · [Português (Brasil)](README.pt-BR.md) · [Português (Portugal)](README.pt-PT.md) · [Română](README.ro.md) · [Русский](README.ru.md) · [Svenska](README.sv.md) · [Kiswahili](README.sw.md) · [ไทย](README.th.md) · [Türkçe](README.tr.md) · [Українська](README.uk.md) · [اردو](README.ur.md) · [Tiếng Việt](README.vi.md) · [简体中文](README.zh-Hans.md) · [繁體中文](README.zh-Hant.md)</sub>
<!-- /languages -->

<br>

<img src="../../docs/assets/android.png" alt="Android पर TotalDrop: लाइट और डार्क में होम स्क्रीन, और एक ट्रांसफ़र जो पहुँच गया और सत्यापित हुआ" width="820">

</div>

> [!NOTE]
> यह अनुवाद एक मसौदा है और इसकी समीक्षा की जा रही है। [अंग्रेज़ी](../../README.md) संस्करण ही संदर्भ है।

---

## TotalDrop क्यों

| | |
| :--- | :--- |
| **बस एक छोटा कोड काफ़ी है।** | फ़ाइलें चुनें और `7-harbor-rocket` जैसा कोड पाएँ। उसे बोलकर बताएँ या QR कोड दिखाएँ; दूसरा व्यक्ति उसे टाइप करता है और फ़ाइलें पहुँच जाती हैं। |
| **एंड-टू-एंड एन्क्रिप्टेड, और आप इसे जाँच सकते हैं।** | कुछ भी भेजे जाने से पहले दोनों स्क्रीन पर वही चार शब्द दिखते हैं। अगर वे अलग हों, तो रुक जाएँ। |
| **किसी चीज़ के लिए साइन अप नहीं करना।** | न खाता, न ईमेल, न फ़ोन नंबर। वैकल्पिक खाते इस तरह बनाए जा रहे हैं कि सर्वर कोई खाता रखे ही नहीं: खाता आपके डिवाइस रखते हैं, और आपको कभी कोई पहचान टाइप नहीं करनी पड़ती ([डिज़ाइन](../../docs/hesap.md))। |
| **सीधे एक डिवाइस से दूसरे डिवाइस तक, कहीं भी।** | संपर्क सर्वर सिर्फ़ दोनों डिवाइस का परिचय कराता है और अपना कोई लॉग नहीं रखता; किसी भी सर्वर की तरह, यह उनके IP पते देखता है, और इसे चलाने वाला Cloudflare अनुरोधों का एक नमूना कम से कम 31 दिन रखता है। जहाँ भी संभव हो, डिवाइस इंटरनेट पर सीधे कनेक्ट होते हैं। जब कोई राउटर या फ़ायरवॉल बीच में आता है, तो एक रिले सर्वर ट्रैफ़िक को आगे पहुँचाता है, जिसे वह पढ़ नहीं सकता। |
| **आपके सिस्टम पर घर जैसा।** | ऐप सिस्टम की लाइट या डार्क थीम, एक्सेंट रंग, भाषा और कम मोशन की सेटिंग का पालन करते हैं। Linux ऐप Wayland पर नेटिव Qt 6 है और KDE Plasma, Hyprland और Omarchy की थीम से फ़ॉन्ट, कोने और आइकन भी लाइव लेता है। |
| **मुफ़्त, हमेशा के लिए।** | ओपन सोर्स और दान से चलता है। न विज्ञापन, न ट्रैकिंग, बुनियादी सुविधाओं के लिए कोई पेड प्लान नहीं। |

<p align="center">
  <img src="../../docs/assets/linux.png" alt="Omarchy पर Linux ऐप, डेस्कटॉप के रंगों, फ़ॉन्ट और आइकन में" width="560">
  <br><sub>Omarchy पर Linux ऐप: रंग, कोने, फ़ॉन्ट और आइकन डेस्कटॉप से आते हैं।</sub>
</p>

---

## डाउनलोड

| प्लैटफ़ॉर्म | कहाँ से पाएँ | नोट |
| --- | --- | --- |
| **Linux** (x86-64) | [Arch / Omarchy](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0_beta.7-1-x86_64.pkg.tar.zst) · [Debian / Ubuntu](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop_0.3.0.beta.7-1_amd64.deb) · [Fedora](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0.beta.7-1.fc44.x86_64.rpm) · [Flatpak](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0-beta.7-x86_64.flatpak) | 0.3.0-beta.7, Qt 6.8 या नया |
| **Linux** (ARM64) | [Debian / Ubuntu](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop_0.3.0.beta.7-1_arm64.deb) · [Fedora](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0.beta.7-1.fc44.aarch64.rpm) · [Flatpak](https://github.com/totaldrop-app/totaldrop/releases/download/linux-v0.3.0-beta.7/totaldrop-0.3.0-beta.7-aarch64.flatpak) | 0.3.0-beta.7, Qt 6.8 या नया |
| **Android** | [बीटा में शामिल हों](mailto:hello@totaldrop.app?subject=TotalDrop%20Android%20beta) | 0.3.0-beta.7, Android 15 या नया, Google Play पर आमंत्रण से |
| **कमांड लाइन** | `cargo install --git https://github.com/totaldrop-app/totaldrop totaldrop-cli` | Linux, macOS, Windows |
| **Windows, macOS, iOS** | जल्द आ रहा है | Windows ऐप पर Microsoft Store हस्ताक्षर करता है; दान से सबसे पहले macOS और iOS के लिए Apple साइनिंग का खर्च उठाया जाएगा |

एक समय में एक ही Linux पैकेज इस्तेमाल करें। Flatpak और .pkg, .deb या .rpm पैकेज का नाम एक ही है, इसलिए एक खुला हो तो दूसरा चलाने पर दूसरी विंडो नहीं खुलती, खुली विंडो सामने आ जाती है।

हर पैकेज CI द्वारा एक टैग किए गए कमिट से बनाया जाता है, कभी किसी डेवलपर की मशीन पर नहीं। इंस्टॉल करने से पहले किसी पैकेज को जाँचने के लिए, उसे रिलीज़ की `SHA256SUMS` से मिलाएँ और सत्यापित करें कि वह कहाँ बना था:

```bash
gh attestation verify totaldrop_0.3.0.beta.7-1_amd64.deb --repo totaldrop-app/totaldrop
```

> [!NOTE]
> **बीटा।** कोड की अभी तक कोई स्वतंत्र सुरक्षा समीक्षा नहीं हुई है, इसलिए कृपया संवेदनशील फ़ाइलों के लिए इस पर भरोसा न करें।

---

## यह कैसे काम करता है

```mermaid
flowchart LR
    A["छोटा कोड<br/>(7-harbor-rocket / QR)"] --> B["परिचय सर्वर<br/>(केवल परिचय)"]
    B --> C["CPace PAKE<br/>(प्रति ट्रांसफर 1 प्रयास)"]
    C --> D["सीधा QUIC<br/>(या एन्क्रिप्टेड रिले)"]
    D --> E["Noise XXpsk3<br/>+ ML-KEM-768"]
    E --> F["4 शब्दों का सत्यापन<br/>और STREAM BLAKE3"]
```

1. भेजने वाला संपर्क सर्वर से एक छोटा कोड माँगता है। यह कोड ही वह अकेला रहस्य है जो दोनों लोग साझा करते हैं।
2. दोनों डिवाइस **CPace** से कोड को एक मज़बूत कुंजी में बदलते हैं। हमलावर को हर ट्रांसफ़र में सिर्फ़ एक अनुमान मिलता है और वह कोड को ऑफ़लाइन नहीं परख सकता।
3. वे **QUIC** (पिन की गई raw सार्वजनिक कुंजियों के साथ TLS 1.3) पर सीधे कनेक्ट होते हैं और **ML-KEM-768 के साथ Noise XXpsk3** चलाते हैं, जिसे भविष्य के क्वांटम कंप्यूटरों के सामने भी टिके रहने के लिए डिज़ाइन किया गया है।
4. फ़ाइलें टुकड़ों में एन्क्रिप्ट होती हैं (STREAM), इसलिए हर टुकड़ा पहुँचते ही प्रमाणित होता है।

प्रोटोकॉल का विवरण *TotalDrop Protocol v0* में है। इसे लागू करते समय लिए गए फ़ैसले [docs/protocol-v0.1-notes.md](../../docs/protocol-v0.1-notes.md) में हैं, और हर सर्वर क्या देख सकता है और क्या नहीं, यह [ख़तरा मॉडल](../../docs/tehdit-modeli.md) (तुर्की में) और [निजता नीति](https://totaldrop.app/privacy) में है।

---

## आपकी भाषा में

TotalDrop 35 भाषाएँ बोलता है और आपके क्षेत्र के संख्या प्रारूपों का पालन करता है। अंग्रेज़ी और तुर्की की समीक्षा हो चुकी है; बाकी 33 मसौदे हैं जिन्हें मूल भाषी जाँच रहे हैं, इसलिए जब तक किसी भाषा की समीक्षा नहीं हो जाती, ऐप सुरक्षा से जुड़े पाठ (सत्यापन, गलत कोड, स्वीकार और अस्वीकार) अंग्रेज़ी में रखते हैं। साइट और ऐप, दोनों में सभी भाषाएँ हैं, Android और Linux 0.3.0-beta.1 से।

कोई अटपटा वाक्य दिखा? [अनुवाद में मदद करें](../../docs/ceviri.md)।

---

## प्रोजेक्ट का समर्थन करें

TotalDrop मुफ़्त है क्योंकि लोग योगदान देते हैं। दान से रिले सर्वर, macOS और iOS पर कोड साइनिंग के लिए Apple Developer Program, और 1.0 से पहले एक स्वतंत्र सुरक्षा ऑडिट का खर्च चलता है। हर खर्च, एक-एक पंक्ति में, और अब तक कितना जुटा है: [totaldrop.app/donate](https://totaldrop.app/donate/)।

<a href="https://opencollective.com/totaldrop"><img src="https://img.shields.io/badge/Donate%20on%20Open%20Collective-1F87FF?logo=opencollective&logoColor=white&style=flat-square" alt="Open Collective पर दान करें"></a>

आप [बग रिपोर्ट करके](https://github.com/totaldrop-app/totaldrop/issues/new/choose), अनुवाद करके, या अपने डेस्कटॉप पर टेस्ट करके भी मदद कर सकते हैं।

---

## डेवलपर्स के लिए

<details>
<summary><strong>रिपॉज़िटरी की संरचना</strong></summary>

| पाथ | यह क्या है | लाइसेंस |
| --- | --- | --- |
| `crates/totaldrop-crypto` | Suite TD0: CPace, कुंजी व्युत्पत्ति, मेलबॉक्स और सत्र एन्क्रिप्शन, डिवाइस कुंजियाँ, STREAM टुकड़ा एन्क्रिप्शन | MIT OR Apache-2.0 |
| `crates/totaldrop-proto` | ट्रांसफ़र कोड, सीमाएँ, पाथ सुरक्षा, हर वायर संदेश (CBOR) | MIT OR Apache-2.0 |
| `crates/totaldrop-core` | क्लाइंट इंजन: संपर्क सर्वर, raw सार्वजनिक कुंजियों के साथ QUIC, Noise XXpsk3 + ML-KEM-768, ट्रांसफ़र | MIT OR Apache-2.0 |
| `crates/totaldrop-l10n` | Rust प्रोग्रामों के लिए इंटरफ़ेस पाठ: भाषा चयन, ICU संदेश, बहुवचन, क्षेत्रीय संख्याएँ | MIT OR Apache-2.0 |
| `crates/totaldrop-cli` | `totaldrop` कमांड-लाइन क्लाइंट | GPL-3.0-or-later |
| `l10n/` | हर इंटरफ़ेस स्ट्रिंग, जिसे Android, Linux और CLI साझा करते हैं ([अनुवाद](../../docs/ceviri.md)) | MIT OR Apache-2.0 |
| `linux/` | Linux डेस्कटॉप ऐप: `totaldrop-core` के ऊपर Qt 6 और QML, नेटिव Wayland | GPL-3.0-or-later |
| `packaging/` | Linux पैकेज, हर फ़ॉर्मैट अलग: Arch (`PKGBUILD`), Debian (`debian/`), RPM (`.spec`) | GPL-3.0-or-later |
| `app/` | Android ऐप (Flutter); iOS बाद में | GPL-3.0-or-later |
| `site/` | totaldrop.app, download.totaldrop.app और वह पेज जिसे QR लिंक खोलते हैं | GPL-3.0-or-later; fonts SIL OFL 1.1 |
| `fuzz/` | हर पार्सर के लिए फ़ज़ टारगेट | MIT OR Apache-2.0 |
| `server/totaldrop-rendezvous` | Rust में संपर्क सर्वर, सेल्फ़-होस्टिंग और टेस्ट के लिए | AGPL-3.0-or-later |
| `server/rendezvous-worker` | वही सर्वर Cloudflare Workers पर, `rendezvous.totaldrop.app` के लिए | AGPL-3.0-or-later |

लाइब्रेरी उदार (permissive) लाइसेंस में हैं ताकि कोई भी प्रोटोकॉल पर आगे निर्माण कर सके; ऐप GPL में हैं और सर्वर AGPL में। देखें [LICENSING.md](../../LICENSING.md)।

हर प्लैटफ़ॉर्म का अपना वर्शन, टैग (`linux-v…`, `android-v…`) और CI वर्कफ़्लो है, ताकि कोई एक बाकियों को छुए बिना रिलीज़ हो सके। ब्रांच और रिलीज़ कैसे काम करते हैं: [docs/gelistirme.md](../../docs/gelistirme.md) (तुर्की में) और [docs/versioning.md](../../docs/versioning.md)। डिज़ाइन के नियम: [docs/tasarim.md](../../docs/tasarim.md) और आर्किटेक्चर के फ़ैसले: [docs/kararlar](../../docs/kararlar/README.md) (तुर्की में)।

</details>

<details>
<summary><strong>बिल्ड</strong></summary>

```bash
cargo test
cargo build --release
```

एक ही मशीन पर, तीन टर्मिनल में, एक ट्रांसफ़र आज़माएँ:

```bash
# 1. a local rendezvous server
./target/release/totaldrop-rendezvous 127.0.0.1:4000

# 2. the sender prints a code such as 3-harbor-rocket
TOTALDROP_SERVER=ws://127.0.0.1:4000 ./target/release/totaldrop send ./photos

# 3. the receiver
TOTALDROP_SERVER=ws://127.0.0.1:4000 ./target/release/totaldrop receive 3-harbor-rocket
```

दोनों तरफ़ वही चार सत्यापन शब्द दिखते हैं। बिना एन्क्रिप्शन वाला `ws://` सिर्फ़ उसी मशीन पर चल रहे सर्वर के लिए स्वीकार किया जाता है; बाकी सब कुछ `wss://` होना चाहिए।

प्रोजेक्ट हमेशा नवीनतम स्थिर Rust को लक्ष्य करता है (`rust-toolchain.toml` में पिन किया गया); पहले बिल्ड पर rustup उसे इंस्टॉल कर देता है।

**Linux ऐप** (Qt 6.8 या नया चाहिए: `qt6-base`, `qt6-declarative`, `qt6-wayland`, `qt6-svg`):

```bash
cargo run --release -p totaldrop-linux
packaging/build.sh arch   # or deb, rpm: a package in dist/packages/, built in a container
```

</details>

### योगदान और सुरक्षा

पुल रिक्वेस्ट खोलने से पहले [CONTRIBUTING.md](../../CONTRIBUTING.md) और हमारी [आचार संहिता](../../CODE_OF_CONDUCT.md) पढ़ें। सवालों के लिए [SUPPORT.md](../../SUPPORT.md) देखें। कृपया कमज़ोरियों की जानकारी [SECURITY.md](../../SECURITY.md) में बताए तरीके से निजी तौर पर दें, कभी किसी सार्वजनिक issue में नहीं।
