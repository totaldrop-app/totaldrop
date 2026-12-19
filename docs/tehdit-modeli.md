# Tehdit modeli

Bu belge TotalDrop'un neyi kimden koruduğunu, hangi saldırılara nasıl karşı
durduğunu ve neyi korumadığını yazar. 1.0 öncesi bağımsız denetimin
başlangıç noktasıdır. Protokolün kendisi v0 taslağında, uygulamadaki
kararlar [protocol-v0.1-notes.md](protocol-v0.1-notes.md) içindedir.

Son gözden geçirme: 4 Kasım 2026 (hesap bölümü, #243).

## Korunan varlıklar

Bugün korunanlar ile henüz yalnızca tasarımda olanlar ayrı yazılır.

| Varlık | Kimden saklanır | Durum |
| --- | --- | --- |
| Dosyaların içeriği, adları ve klasör yapısı | Sunucular, ağdaki herkes, kodu bilmeyen herkes | Var |
| Dosya boyutları | Sunucular ve ağ gözlemcisi şifreli trafiğin toplam boyutunu görür; tek tek dosya boyutları gizli kalır | Kısmen |
| Kullanıcının kimliği | Herkes: hesap gerekmez | Var; isteğe bağlı, sunucuda tutulmayan hesap (Hayalet halka) [tasarımda](hesap.md) |
| Kim kime gönderdi | Sunucular iki cihazın IP adreslerini aynı anda görür | Yok; gizlilik modu ve Tor ile azaltılacak |
| IP adresi | Gizlilik modunda karşı cihaz | Var: komut satırında `--relay-only`, uygulamalarda Ayarlar → "Adresimi karşı cihazdan gizle" |
| Alıcının diski | Kötü niyetli gönderen (yol dışına yazma, üzerine yazma) | Var |

## Saldırganlar

1. **Ağ gözlemcisi ya da aradaki kişi:** trafiği okur, değiştirir, keser
   (kafe Wi-Fi'ı, internet sağlayıcısı, devlet düzeyinde gözetim).
2. **Kötü niyetli ya da ele geçirilmiş sunucu:** rendezvous, STUN, aktarma
   sunucusu ya da Cloudflare'in kendisi.
3. **Kodu tahmin etmeye çalışan:** gönderen ile alıcı arasına girmek ister.
4. **Kötü niyetli karşı taraf:** kodu bilir, ama alıcının cihazına zarar
   vermek ya da gönderenin IP'sini öğrenmek ister.
5. **Kaydedip sonra çözen:** bugünkü trafiği saklar, ileride kuantum
   bilgisayarla çözmeye çalışır.
6. **Tedarik zinciri:** bir bağımlılığa ya da derleme sürecine kötü kod
   sokar.
7. **Oturumdaki başka bir program:** kişinin kendi hesabında çalışır
   (Linux'ta oturum veriyoluna erişir), uygulamanın penceresine istek
   gönderebilir.

## Güven sınırları

- İki cihaz birbirine yalnızca kodu bildikleri için güvenir; güven CPace ve
  Noise el sıkışmasından gelir, sunuculardan değil.
- Sunucular (rendezvous, aktarma, STUN) güvenilmez sayılır: yalnızca
  ulaştırırlar.
- Uygulamanın kendisi ve işletim sistemi güvenilir sayılır.
- Linux'ta oturum veriyolundaki (D-Bus) her süreç, açık pencereye
  `org.freedesktop.Application` üzerinden dosya, bağlantı ya da ekran
  verebilir (#178). Bu süreçler kişinin kendi hesabında çalışır; onun
  dosyalarına zaten erişebilirler. Pencere aynı yolda
  `app.totaldrop.TotalDrop.Instance.Package` ile hangi paketten
  açıldığını da söyler (`flatpak` ya da `system`, #351); bu bilgi
  zararsızdır ve başka bir şey açmaz.
- Flatpak paketi (`packaging/flatpak`, [0014](kararlar/0014-steam-deck.md))
  korumalı alanda çalışır. Erişebildikleri: ağ, `~/Downloads/TotalDrop`,
  dosya seçici portalıyla kişinin seçtiği dosyalar, bildirim servisi ve
  masaüstünün tema dosyaları (yalnızca okuma: `kdeglobals`, Omarchy, GTK
  ayarları ve temaları, Hyprland soketi).
- Snap paketi (`packaging/snap/snapcraft.yaml`, [0015](kararlar/0015-paket-yoneticileri.md))
  katı hapis (`confinement: strict`) altında çalışır. Masaüstü uygulaması
  (`apps.totaldrop`) genel `home` bağlantısı almaz: ağ (`network`,
  `network-bind`), masaüstü arayüzü (`kde-neon-6` uzantısı: `desktop`,
  `desktop-legacy`, `wayland`, `x11`, `opengl`, `unity7`, `audio-playback`),
  tek-pencere D-Bus oturum yuvası (`app.totaldrop.TotalDrop`), dosya seçici
  portali ve yalnızca dar `personal-files` izinleri kullanır (yazma:
  `$HOME/Downloads/TotalDrop`; yalnızca okuma: `kdeglobals`, `gtk-3.0`,
  `gtk-4.0`, `hypr`, `themes`, `omarchy`). Ayrı komut satırı uygulaması
  (`apps.cli`, `totaldrop.cli`) kullanıcı kabuktan dosya yolu verebildiği için
  yalnızca ağ ve `home` alır; grafik/masaüstü bağlantısı yoktur. Sistem
  paketlerinde (`.deb`, `.rpm`, Arch) bu sınır yoktur.
- Android Google Play yayın iş akışı (`.github/workflows/android-release.yml`)
  derleme, imzalama ve yükleme yetkilerini üç ayrı işe ayırır: `build` işi
  hiçbir korumalı ortam yetkisi veya gizli bilgi (`secrets`) olmadan imzasız
  `.aab` üretir; `sign` işi (`play-release` ortamı) depo kodu indirmeden ve
  derleme betiği çalıştırmadan yalnızca `ANDROID_UPLOAD_KEYSTORE` ile
  `ANDROID_UPLOAD_PASSWORD` gizli değerlerini okuyup `jarsigner` ile imzalar
  ve yükleme sertifikasının SHA-256 parmak izini doğrular; `upload` işi
  (`play-release` ortamı) yalnızca dört yükleme/yoklama dosyasını
  (`sparse-checkout`) indirir ve yalnızca `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON`
  gizli değerini okur (imzalama anahtarına erişemez).

## Tehditler ve karşılıkları

| # | Tehdit | Saldırgan | Karşılık | Kalan risk |
| --- | --- | --- | --- | --- |
| T1 | Trafiği okumak | 1, 2 | QUIC/TLS 1.3 içinde Noise XXpsk3; dosyalar ayrıca STREAM ile şifreli | Bilinen yok; bağımsız denetime kadar ([#40](https://github.com/totaldrop-app/totaldrop/issues/40)) doğrulanmadı |
| T2 | Araya girmek (MITM) | 1, 2 | Anahtarlar koddan CPace ile türer; yanlış kod el sıkışmayı bozar; dört doğrulama kelimesi | Kullanıcı kelimeleri karşılaştırmazsa, kodu bilen biri araya girebilir |
| T3 | Kodu tahmin etmek | 3 | CPace: deneme başına tek tahmin, çevrimdışı deneme yok; iki kelimede 2⁻²² olasılık; başarısız deneme iki tarafa "scary" kapanış olarak görünür; saldırı dalgasında yavaşlatma | Çok sayıda koda aynı anda saldırı; üç kelimelik kod (2⁻³³) seçenek olarak var |
| T4 | Kaydedip sonra çözmek | 5 | ML-KEM-768 hibrit adım; oturum anahtarları hem X25519'dan hem ML-KEM'den türer | Kimlik doğrulama v0'da klasik (Ed25519); ML-DSA-65 plan aşamasında ([#42](https://github.com/totaldrop-app/totaldrop/issues/42)) |
| T5 | Aktarımları birbirine bağlamak | 2 | Her aktarımda yeni, tek kullanımlık uç nokta anahtarı; sunucular kayıt tutmaz | Sunucu aynı anda IP ve zamanlamayı görür; yayımlanmış sürümlerde aktarma sunucusu da, doğrudan aktarımlarda bile, her aktarımda iki cihazın IP'sini görür; bir sonraki sürümden itibaren yalnızca doğrudan yol 1,2 saniye içinde açılmazsa, o cihazınkini ([#63](https://github.com/totaldrop-app/totaldrop/issues/63)). Cloudflare, istek kayıtları kapalıyken de `totaldrop.app` alan adlarına gelen isteklerden bir örneklemi (IP, ülke, ağ, zaman, URL) en az 31 gün tutar ve proje panelinde gösterir; buluşma sunucusunun URL'sinde kodun numarası, aktarma sunucusununkinde aktarımın iki anahtarı bulunduğundan örneklem iki IP adresinin aynı aktarıma katıldığını gösterebilir (gizlilik politikası sürüm 8, [#510](https://github.com/totaldrop-app/totaldrop/issues/510)) |
| T6 | IP adresini öğrenmek | 2, 4 | Gizlilik modu: adres bildirilmez, yalnızca aktarma (komut satırında `--relay-only`, uygulamalarda Ayarlar'da) | Varsayılan modda karşı taraf IP'yi görür (IPv4 ve, cihazda varsa, IPv6. IPv6 adresinin ilk 64 biti, genel IPv4 adresi gibi, internet hattını gösterir. Donanım adresinden türetilen, her ağda aynı kalan EUI-64 adresler ne duyurulur ne de karşıya bu adresten bağlanılır, #403. Geçici adresi olmayan Linux'ta duyurulan adres o ağda sabit kalır ve aynı ağdan iki aktarımı birbirine bağlayabilir, #405. Linux'ta ve Android'de yönlendiriciden PCP ya da NAT-PMP ile aktarım süresince açılan port da duyurulur (Android'de yönlendirici adresi `ConnectivityManager` üzerinden okunur, gizlilik modunda kapalıdır, #406); port yalnızca aktarımın QUIC uç noktasına gider, 2 dakikalığına istenip yenilenir ve iş bitince kapatılır; pencere aktarım sürerken kapanırsa ya da hem masaüstü uygulamasına hem komut satırına sonlandırma sinyali (`SIGTERM`, `SIGHUP`, `SIGINT`) gelirse aktarım durdurulur, 1,5 saniyede bitmezse bırakılır ve portun kapanması beklenir (toplam en çok 3,3 saniye, #433, #527), komut satırı bir programlama hatasıyla (panik) dursa da bekler; uygulama çökerse ya da sistem (Android'de arka plan/bellek sonlandırması veya yakalanamayan `SIGKILL` dâhil) süreci öldürürse port yönlendiricinin verdiği süre dolana kadar açık kalır. Yerel ağda ağ geçidinin adresini taklit edip gelen isteği gören biri sahte bir dış adres bildirebilir; karşı taraf o adrese bağlanmayı dener ve böylece IP'si o adrese gider. PCP yanıtı rastgele 12 baytlık nonce taşımak zorunda; NAT-PMP'de nonce yok ve "bu sürümü bilmiyorum" yanıtı nonce taşımadığı için böyle biri PCP'den NAT-PMP'ye düşürmeyi de zorlayabilir, #406. Gizlilik modu dışındaki her aktarımda aynı ağ geçidinin UPnP IGD aygıt tanımı da baştan okunur; PCP ve NAT-PMP 250 ms içinde port vermezse ondan dış adres ve port da istenir. UPnP'de hiç doğrulama yoktur, bu yüzden yerel ağdaki biri SSDP yanıtını da taklit edebilir. Yalnızca ağ geçidinin adresindeki aygıt tanımı kullanılır; ağ geçidi dışındaki bir yerel cihaz SSDP'ye önce yanıt verirse yok sayılır ve süre dolana dek ağ geçidi yeniden aranır (en fazla iki 1 MiB XML GET ile sınırlıdır; başka bir cihaz yanıt verse de SOAP yalnızca ağ geçidine gider). HTTP yanıtı 1 MiB, deneme 1,6 saniyeyle sınırlıdır. Yönlendiricinin yönetim arayüzü ve günlükleri iç IP adresini, iki portu ve `TotalDrop` açıklamasını tutar; bunları görebilen biri uygulamanın ne zaman kullanıldığını öğrenir (#463). Yalnızca kalıcı port verdiğini söyleyen yönlendiriciden (hata 725) port alınmaz; süreyi sessizce yok sayan bir yönlendiricide çökmeden kalan portları temizlemek için yeni port istenmeden önce `GetGenericPortMappingEntry` ile en çok 64 girdi (denemenin en çok 500 ms'lik diliminde; silinecek bir kural bulunduğunda silmeye süre kalsın diye tarama en geç 350 ms'de durur) okunur ve açıklaması `TotalDrop`, protokolü kaynak kısıtsız UDP ve iç adresi kendi IPv4 adresimiz olan, ne bu süreçte canlı tutulan ne de makinede açık bir UDP soketince tutulan kurallar silinir (#462); çökmeden kalan portu TotalDrop bir daha çalışmadan önce başka bir yerel süreç zaten bağlamışsa, kural ilk 64 girdinin ötesindeyse ya da o adreste TotalDrop bir daha çalıştırılmazsa yönlendirici yeniden başlayana dek açık kalabilir. Ağ geçidinin adresini taklit eden biri yine sahte dış adres bildirebilir); gizlilik modunda da buluşma ve aktarma sunucuları IP'yi görür (sınıf 2'ye karşı koruma değildir); gizlilik modundaki taraf, adresini bilen bir karşı tarafın doğrudan bağlantısını reddeder; Tor ve boyut doldurma yok ([#39](https://github.com/totaldrop-app/totaldrop/issues/39)) |
| T7 | Alıcının diskine zarar | 4 | Yol denetimi (NFC, `..`, ayırıcılar, Windows adları, bidi), yalnızca seçilen klasörün altına (hedef klasör aktarım başında bir kez gerçek yoluna çözülür ve tüm yazma/yerleştirme işlemleri o çözülmüş yolun altında yürür, [#92](https://github.com/totaldrop-app/totaldrop/issues/92)), var olanın üzerine asla yazmama, sembolik bağ izlememe, BLAKE3 doğrulamasından sonra yerine koyma | Aynı dosya sistemi yarış koşulları (ör. çözülmüş `canonical_dir` yolunun üst klasörlerinden birinin aktarım sürerken sembolik bağla değiştirilmesi yazmaları yine yönlendirebilir); denetim kapsamında |
| T8 | Bellek ya da disk tüketme | 4 | Sınırlar: 100.000 girdi, 16 MiB manifest, yol uzunlukları; reddedilen teklif | 16 MiB manifest çözülürken yaklaşık 1 GiB bellek; v0.1'de akış biçimine geçilecek |
| T9 | Sunucuyu kötüye kullanmak | 2, 3 | İki sunucu da `Origin` başlığı taşıyan, yani bir web sayfasının açtığı WebSocket'i 403 ile reddeder; uygulamalar ve komut satırı bu başlığı göndermez, böylece bir sayfa ziyaretçilerinin tarayıcısından bağlantı açıp onların hız sınırını harcayamaz ([#450](https://github.com/totaldrop-app/totaldrop/issues/450)); reddedilen bağlantı sınıra sayılmaz. Rendezvous: kutu başına mesaj ve boyut sınırları, süreler; istemci başına hız sınırı: bir IPv4 adresi ya da bir IPv6 /64'ü bir istemci sayılır, numara ayırma ve kutu açma birlikte, aynı anda 60, sonra saniyede bir; sınırı aşan `too many requests` hatasını alır ve bağlantısı kapanır ([#46](https://github.com/totaldrop-app/totaldrop/issues/46)). Sayaçlar yalnızca bellektedir, adresle değil sunucu açılırken rastgele seçilen bir anahtarla özetlenmiş hâliyle tutulur, diske ve günlüğe yazılmaz; istemci yeniden tam hakka ulaşınca (yaklaşık bir dakika) unutulur: Rust sunucusunda 5 saniyelik temizlikte, Worker'da bir sonraki istekte ya da dakikalık alarmda; alarm, sayılan bir istemci kaldıkça kurulu kalır, böylece sayaç son istekten sonra en geç yaklaşık iki dakikada silinir ([#393](https://github.com/totaldrop-app/totaldrop/issues/393)). Cloudflare'de sayaçlar dizin nesnesindedir (Durable Object), bütün hizmet için tek sayımdır; Rust sunucusu ve Worker aynı uçtan uca testle sınanır. Aktarma: aktarım başına iki anahtar, yeniden bağlantılar boyunca anahtar başına 32 GiB ve ilk girişten itibaren çift başına 6 saat ([#190](https://github.com/totaldrop-app/totaldrop/issues/190)); `relay.totaldrop.app` önünde bir Cloudflare kuralı, 10 saniyede 30'dan fazla bağlantı açan IP adresini 10 saniye HTTP 429 ile geri çevirir ([#510](https://github.com/totaldrop-app/totaldrop/issues/510)) | Origin denetimi yalnızca bir web sayfasının ziyaretçilerini kullanmasını önler; tarayıcı olmayan bir istemci başlığı göndermez, onu hız sınırı karşılar. Rendezvous'un hız sınırı adres başınadır: çok sayıda adresi olan biri (bot ağı, geniş bir IPv6 bloğu) onu aşar, bu durumda yalnızca toplam sınırlar (100.000 numara, saldırı dalgasında yavaşlatma) korur. Aynı adresi paylaşan çok sayıda kişi (taşıyıcı NAT'ı, büyük bir ofis) aynı sayacı paylaşır. Sayaç sayısı 100.000 ile sınırlıdır; bu doluyken yeni bir istemci sayılmadan geçer. Rust sunucusunda aynı anda en çok 10.000 bağlantı açık kalabilir ve adres başına açık bağlantı sınırı yoktur: tek bir adres, yavaş el sıkışmalarla (10 saniyeye kadar) ya da reddedilen bağlantılarla (ret gönderilip istemcinin kapatması 2 saniye beklendiği için, [#442](https://github.com/totaldrop-app/totaldrop/issues/442)) bu yerleri bir süre doldurabilir. Rust sunucusu varsayılan olarak TCP karşı ucunun adresini sayar: başka bir adresteki bir TLS sonlandırıcısının ya da vekilin arkasında bütün istemciler tek istemci görünür; `--trusted-proxy` / `TOTALDROP_TRUSTED_PROXIES` ile açıkça güvenilir vekil IP'si verildiğinde yalnızca o vekilden gelen isteklerde `X-Forwarded-For` başlığının sağdan ilk güvenilmeyen adresi okunur (`X-Real-IP` ve RFC 7239 `Forwarded` kasıtlı olarak yok sayılır; başlık yoksa, bozuksa ya da 32 atlamayı aşarsa TCP karşı ucuna güvenli biçimde geri düşer, [#814](https://github.com/totaldrop-app/totaldrop/issues/814)). Geri döngü adresine (`127.0.0.1` / `::1`) güvenmek aynı makinedeki herhangi bir yerel sürecin `X-Forwarded-For` ile hız sınırı kovasını seçmesine izin verir ve yalnızca tek kiracılı sunucular içindir; operatörün ters vekilde istemciden gelen `X-Forwarded-For` başlığını temizlemesi ya da gerçek istemci IP'sini sağa eklemesi gerekir. İki aktarma sunucusu da anahtar başına 32 GiB ve çift başına 6 saatlik sınırı ilk girişten itibaren yeniden bağlantılar boyunca sayar (Cloudflare'de Pair nesnesinin deposunda 6 saatlik alarm silene dek, Rust sunucusunda rastgele anahtarlı özet altında bellekte en çok 100.000 çift için tutulur, dolduğunda etkin olmayan en eski çift silinir ve bütün yerler canlı çiftlerle doluysa yeni giriş reddedilir); bu sınırlar dürüst aktarımları sınırlar, yeni uç nokta anahtarları ya da tek kullanımlık çiftler üreterek kötüye kullanmaya çalışan bir istemciyi engellemez (bunu kenar hız sınırı ve ters vekil sınırları karşılar); Cloudflare aktarma sunucusu gönderme tamponunu göremez; her bağlantıya 4 MiB'ta bir yoklama koyar, son yanıtlanan yoklamadan sonra 32 MiB'ı (bir anahtarın bütün bağlantılarında 64 MiB'ı) geçen veriyi düşürür. Bu sınır aktarım başınadır: bir istemcinin açabileceği aktarım sayısı sınırlı değildir, birçok aktarım birlikte bir yalıtımın (isolate) belleğini hâlâ doldurabilir. Yoklamayı yanıtlamayan eski istemciler (0.3.0-beta.4 öncesi) bu sunucu üzerinden bağlantı başına en fazla 32 MiB alabilir; gönderirken de onay iletileri bu sınıra sayılır. Aynı anahtarla yeni bir giriş eski bağlantının yerini alır; bunu yalnızca anahtarın sahibi yapabilir. İki ortak anahtarı (aktarım adresini) bilen biri, giriş bekleyen iki yeri sürekli doldurarak bir tarafın yeniden bağlanmasını engelleyebilir; adresi iki cihaz ve aktarma sunucusu bilir ([#190](https://github.com/totaldrop-app/totaldrop/issues/190)), ayrıca `relay.totaldrop.app`'te URL her iki ortak anahtarı taşıdığı için Cloudflare'in istek örneklemine girerse en az 31 gün saklanır. Aktarma sunucusunun kenar sınırı Cloudflare veri merkezi başına sayılır, aynı adresi paylaşan herkes (taşıyıcı NAT'ı) aynı sayacı paylaşır ve çok adresli bir istemciyi durdurmaz; geri çevrilen istekler IP adresleriyle en az 31 gün Cloudflare'in güvenlik olaylarında kalır; kendi sunucusunda `server/totaldrop-relay` çalıştıranların adres başına bağlantı sınırını ters vekilinde koyması gerekir |
| T10 | Aktarma sunucusuna başka bir anahtarla girmek | 2, 4 | Aktarım adresi iki anahtarı taşır; sunucu yalnızca bu iki anahtarı, imzalı bir meydan okumayla kabul eder | Bilinen yok; bağımsız denetime kadar doğrulanmadı |
| T11 | Tedarik zinciri | 6 | `cargo-deny` (lisans, güvenlik ilanları), Dependabot, kilitli bağımlılıklar, SHA'ya sabitli CI eylemleri, CI'da derleme ve derleme kaynağı kanıtı, CodeQL kod taraması, OpenSSF Scorecard | Sabitlenen sürümün kendisi kötü niyetliyse korumaz; her güncelleme PR olarak gelir ve incelenir. Arch kapsayıcısı özete, Flutter sürüme (3.47.8) sabit. CI'daki Node tek bir ana sürüme (24) sabit ve `@types/node` ile birlikte denetleniyor ([süreç, "Node"](surec.md#node)); 24.x içinde hangi sürümün kurulacağını `setup-node` belirler (önce runner imajındaki önbelleğe bakar), Flatpak işinin Node'u Flathub imajıyla gelir. Fuzz için Rust nightly hâlâ değişebilen etiketle çağrılıyor |
| T12 | Sahte uygulama ya da paket | 6 | Yalnızca Google Play, GitHub sürümleri ve totaldrop.app; SHA-256 sağlama toplamları; Linux paketlerinde derleme kaynağı kanıtı | Play paketini Google yeniden imzalar, kullanıcı kanıtı doğrulayamaz; macOS ve iOS için Apple imzası bağışları bekliyor |
| T13 | Açık pencereye istenmeyen dosya ya da kod vermek (Linux) | 7 | Hiçbir şey kendiliğinden gönderilmez ya da alınmaz: gönderme "Kod oluştur", alma teklifin kabulünü ister. Bir çağrı en çok 1.024 öğe ve 1 MiB taşıyabilir; yalnızca yerel `file://` yolları ve bilinen ekranlar alınır; etkinleştirme belirteci denetlenir; aktarım sürerken gelen istek beklemeye alınır | Gönderilecekler listesine eklenen dosya ayrıca işaretlenmez; bu süreç kişinin dosyalarını zaten okuyabilir |
| T14 | Aktarımı aktarma sunucusuna zorlamak ya da orada tutmamak | 1, 2 | Doğrudan yol 8 saniye susunca bağlantı aktarma sunucusuna geçer, doğrudan adresten yeniden paket gelince döner ([#185](https://github.com/totaldrop-app/totaldrop/issues/185)); içerik iki yolda da aynı uçtan uca şifreyle korunur | Yolun üzerindeki biri doğrudan paketleri düşürerek aktarımı aktarma sunucusuna taşıyabilir; bu da aktarma sunucusunun cihazların IP adresini görmesi demektir (bağlantı kurulurken de aynı yolla yapılabiliyordu). Karşı tarafın IP ve bağlantı noktasını bilen biri, o adresten sahte paket göndererek geçişi geciktirebilir ya da bağlantıyı ölü doğrudan yola geri döndürebilir: paketler QUIC şifresi çözülmeden önce sayılıyor. Böyle bir geri dönüşte cihaz, aktarma sunucusuna gönderdiği son en çok 4 QUIC paketini bir kez daha, yalnızca bağlantının doğrudan adresine yollar ([#435](https://github.com/totaldrop-app/totaldrop/issues/435)): bunlar zaten şifreli, aynı paketlerdir, yeni bilgi taşımaz. Bu yalnızca hizmet kesintisidir, içeriğe erişim değildir |
| T15 | Flatpak ya da Snap'te gereğinden geniş izin veya sahte paket | 4, 6 | İzinler en az olanla sınırlı (yukarıdaki güven sınırı); iki katı hapiste de GUI genel ev klasörü izni almaz, gönderilecek dosyalar portaldan gelir, yalnızca `~/Downloads/TotalDrop` yazılabilir ve tema dosyalarına yalnızca okuma verilir; Flatpak manifestini `flatpak-builder-lint`, Snap reçetesini ve SquashFS içeriğini `check-versions.sh` ile `check-package-contents.sh --snap` denetler; bizim CI'da derlenen Flatpak ve Snap paketleri diğer Linux paketleriyle aynı derleme kaynağı kanıtını alır | Flatpak'te Hyprland soketine erişen uygulama ona komut da gönderebilir (TotalDrop yalnızca köşe yuvarlaklığını sorar); bildirim servisine doğrudan erişim portaldan geniştir; canlı KDE tema değişikliği ve sistem GTK temaları görünmez (#299). Snap'te `kde-neon-6` uzantısı `x11`, `unity7` ve `audio-playback` bağlantılarını kendiliğinden ekler; `personal-files` bağlantıları Snap Store onayından önce yerel `--dangerous` kurulumda elle bağlanmadıkça devre dışı kalır ve `apps.cli` (`totaldrop.cli`) kabuktan verilen dosya yolları için `home` bağlantısı taşır. Flathub'ın derlediği paket Flathub'ın anahtarıyla imzalanır, bizim kanıtımızı taşımaz. Uygulama kimliği `app.totaldrop.TotalDrop` ve Snap adı `totaldrop` projeye aittir ([0012](kararlar/0012-ad-ve-isaret.md)) |
| T16 | Paylaşım menüsü ya da çoklu pencere sürükle-bırakla TotalDrop'a kendi gizli dosyalarını gönderttirmek (Android) | 7 | Herhangi bir uygulama paylaşım isteğine ya da sürükle-bırak verisine her adresi koyabilir; yalnızca `content://` adresleri okunur ve adresin sağlayıcısı sistemin çözdüğü biçimde aranır: TotalDrop'un kendi paketine ya da kendi kullanıcı kimliğine (UID) ait bir sağlayıcı (cihaz anahtarının bulunduğu özel klasörü gösterebilecek olanlar), hiçbir uygulamanın sunmadığı bir adres, `file://` adresleri ve `0@sağlayıcı` gibi kullanıcı önekli adresler reddedilir (`SharedFiles.acceptable`); okuma izni kalıcı yapılmaz; kopyanın adı klasör ayırıcısı, gizli karakter ve `..` içeremez; hiçbir şey kendiliğinden gönderilmez, "Kod oluştur" gerekir; kopyalar yedeğe girmeyen uygulama klasöründe tutulur, seçim temizlenince, paylaşım alınmayınca ya da iptal edilince, en geç de uygulama yeniden açılınca silinir; bir paylaşımdan en çok 10.000 öğe ve diskte en az 256 MiB boş yer kalacak kadar kopyalanır; çoklu pencere / katlanabilir ekranda başka uygulamadan sürükle-bırak (`MainActivity.kt`, `SharedFiles.kt`, [#632](https://github.com/totaldrop-app/totaldrop/issues/632)) yalnızca dış sürüklemeleri (`localState == null`) ve `SharedFiles.acceptsDragMimeTypes` süzgecinden geçen MIME türlerini (yalnızca `text/vnd.android.intent` ya da `application/vnd.android.*` taşıyan sürüklemeler reddedilir; intent öğeleri hiçbir zaman okunmaz) kabul eder, `SharedFiles.dragPayloadOf` keyfî `content://` adreslerini açabilecek `coerceToText` yerine doğrudan `item.uri` ve `item.text` okur, URI öğelerini aynı `ShareCopier` / `SharedFiles.acceptable` sınırından geçirir ve `requestDragAndDropPermissions` iznini kopyalama biter ya da düşer düşmez `finally` bloğunda (`AtomicBoolean` korumasıyla) bırakır; `LaunchRouter` aktarım sürerken, teklif yanıt beklerken ya da kaydedilmemiş bir alınan metin ekrandayken gelen paylaşım ve sürükle-bırakları reddeder ([#53](https://github.com/totaldrop-app/totaldrop/issues/53), [#632](https://github.com/totaldrop-app/totaldrop/issues/632)) | Paylaşan ya da sürükleyen uygulamanın verdiği dosya adı ve içerik gösterildiği gibidir; kişi listeyi görmeden "Kod oluştur"a basarsa istemediği bir dosyayı gönderebilir; başka bir uygulamanın sağlayıcısı kendi erişebildiği her şeyi sunabilir (bu, o uygulamanın verisidir, TotalDrop'unki değil) |
| T17 | Gönderilen metinle aldatmak ya da uçbirimi ele geçirmek | 2, 4, 7 | Metin yalnızca kodu bilen gönderenden gelir ve doğrulama kelimeleri gösterilir; metin bellekte alınır, diske yazılmaz; özeti tutmayan ya da geçerli UTF-8 olmayan metin gösterilmez, kaydedilmez, başarısız sayılır; alıcı metni veri olarak gösterir, bağlantıyı kendiliğinden açmaz; metnin tamamı tek bir `http://`/`https://` web bağlantısıysa (`totaldrop_proto::single_web_url`, en çok 2 048 bayt, yalnızca `http`/`https`, kimlik bilgisi `user@`, gizli karakter, ters eğik çizgi, gizlenmiş IPv4 ve IPv4-eşlemeli IPv6 reddedilir, uluslararası alan adları ASCII Punycode biçimine çevrilir), uygulama bağlantıyı yalnızca hedef alan adını ayrı vurgulu satırda ve normalleştirilmiş tam adresi altında gösteren onay penceresinden sonra tarayıcıda açar (Android'de `WebLinks` yalnızca `http(s)` tarayıcı seçicisini hedefler, böylece TotalDrop bağlantıları uygulamaya geri dönmez; [#53](https://github.com/totaldrop-app/totaldrop/issues/53)); Android'de "Metni paylaş" düğmesi yalnızca kişi bastığında en çok 128 Ki UTF-16 kod birimini bellekte Android paylaşım sayfasına verir (diske yazmaz); komut satırı uçbirime yazarken ve uygulamalar ekranda gösterirken denetim, biçim ve ayırıcı karakterleri (`U+202E`, `U+001B`, satır içindeki `\r` gibi) adlarıyla gösterir (`totaldrop_l10n::reveal_text`), komut satırı boru ya da dosyaya, uygulamaların "Metni kopyala" düğmesi panoya metni olduğu gibi verir; uygulama çok uzun bir metnin yalnızca başını (16 384 karakter) gösterir, kopyalama ve gönderme yine metnin tamamıdır; panodan yapıştırılan metin olduğu gibi gönderilir, kutuya yazılan ya da düzeltilen metin kutuda göründüğü gibi (satır sonları `\n`) gönderilir; uygulamalar metni zengin metin olarak yorumlamaz ve bildirime koymaz; Android'de başka bir uygulamanın paylaştığı, seçim menüsünden gönderdiği ya da çoklu pencerede düz metin olarak sürükleyip bıraktığı (`SharedFiles.dragPayloadOf`, yalnızca URI yoksa ve `coerceToText` çağrılmadan; `LaunchRouter` aktarım sürerken, teklif beklerken ya da alınan metin ekrandayken engeller, [#632](https://github.com/totaldrop-app/totaldrop/issues/632)) metin yalnızca Gönder ekranını doldurur, kod kişi bakıp onaylayınca oluşur, o uygulamaya hiçbir şey geri verilmez; Gönder ekranı gönderilecek metindeki gizli karakterleri bildirir; "Panodakini gönder" kısayolunu (`app.totaldrop.action.SEND_CLIPBOARD`) herhangi bir uygulama tetikleyebilir, bu da yalnızca panodaki metni Gönder ekranına koyar, kod yine kişi onaylayınca oluşur ([#326](https://github.com/totaldrop-app/totaldrop/issues/326)); bir hatanın İngilizce ayrıntısı, karşı tarafın iptal gerekçesini, QUIC kapanış nedenini ya da bir sunucunun iletisini taşıyabildiği için, nereye yazılırsa yazılsın bu karakterleri adlarıyla gösterir (GHSA-c6jh-7p7q-8gg4); metin en çok 1 MiB'tır ([#313](https://github.com/totaldrop-app/totaldrop/issues/313)) | Metnin içeriği, bir bağlantının gittiği yer, gönderenin sorumluluğundadır; kişi bağlantıyı kendisi açarsa ya da "Metni paylaş" ile seçtiği bir üçüncü taraf uygulamasına verirse o sunucunun ya da uygulamanın metinle ne yapacağı TotalDrop'un dışındadır. Onaylanan bir bağlantıyı tarayıcıda açmak kullanıcının IP adresini, yolunu ve sorgu dizgesini hedef sunucuya gönderir; `#` parçası sunucuya gitmez ancak açılan sayfadaki betikler tarafından okunabilir. `localhost` ve özel/yerel ağ adresleri engellenmediğinden (onay penceresi hedef alan adını kendi satırında vurgular), onaylanan bir bağlantı tarayıcı üzerinden yerel ağdaki bir cihaza ya da yönlendiriciye erişebilir (CSRF). Birbirine benzeyen harfler (ör. Kiril `а` ile Latin `a`) ve yazılar için gereken birleştiriciler (`U+200C`/`U+200D`) yakalanmaz. `--text` ile verilen metin, gönderen bilgisayardaki başkalarına işlem listesinde görünebilir; yardım metni gizli metin için `-` önerir |
| T18 | Uyku kilidinden aktarımı öğrenmek ya da kilidi uzun tutturmak (Linux) | 4, 7 | Aktarım sürerken (hazırlıktan son bayta, kod ve teklif beklenirken de) sistem paketinde systemd-logind'den `sleep` kilidi, Flatpak'te ya da logind yanıt vermezse masaüstü portalının `Inhibit` isteği alınır (#340); Flathub logind'e erişime izin vermez. Kilit aktarım bitince, başarısız olunca ya da reddedilince bırakılır; uygulama kapanınca çekirdek ve portal kendiliğinden bırakır. Kilit gerekçe metninden başka bilgi taşımaz | logind'in kilit listesini (`ListInhibitors`) bilgisayardaki her yerel hesap okuyabilir: "TotalDrop" ve gerekçe metni, bir aktarımın sürdüğünü gösterir. Kod ya da teklif beklerken kilit kişi iptal edene ya da süre dolana dek sürer (eşleşmeyen kod 15 dakika, kutu 1 saat); bayt damlatan bir karşı taraf aktarımı ve kilidi uzatabilir. Flatpak'te Hyprland/Omarchy portalı kilidi tutmayabilir |
| T19 | Bağlantıyla ya da QR kodla alıcıya başka bir kod verdirmek ya da kodu ele geçirmek (Android) | 3, 4, 7 | `totaldrop://r/<kod>` bağlantısını herhangi bir web sayfası ya da uygulama açabilir. Bağlantı yalnızca Al ekranındaki kod kutusunu doldurur; karşı tarafa ancak kişi "Bağlan"a basınca bağlanılır ve bu kodla gelen her şey, yazılan kodla aynı güvendedir: anahtarlar CPace ile türer, doğrulama kelimeleri gösterilir, teklif kabul edilmeden hiçbir şey yazılmaz. Kod Rust'ta katı okunur (Android bağlantısı için `TransferCode::classify_link`, Linux ile ortak `TransferCode::from_link` tabanı ve QR taraması için `TransferCode::from_qr`): önekten sonra geri kalanın tamamı kod olmalıdır, `%XX` tam bir kez çözülür, 1.024 bayttan uzun metin okunmaz; fuzz hedefi `fuzz/fuzz_targets/code.rs`. Uygulama yalnızca `totaldrop://r/` ve `https://totaldrop.app/r` adreslerini alır, açıkça gönderilen başka bir adresi okumaz. `https` bağlantısını Android, sitedeki `.well-known/assetlinks.json` dosyasını Play imza anahtarının parmak iziyle karşılaştırarak doğrular (App Links): doğrulama geçtiyse bu bağlantıyı başka bir uygulama üstlenemez; kod adresin `#` sonrasında olduğu için siteye de gitmez. Dosyanın paketle ve manifestle uyumu `site/tools/test-assetlinks.mjs` ile sınanır. Sayfa tarayıcıda açıldığında (App Links doğrulaması geçmediyse, uygulama Play dışından kurulduysa ya da "desteklenen bağlantılar" kapatıldıysa) Android tarayıcılarında "TotalDrop'ta aç" düğmesi `totaldrop://` yerine `intent://r/<kod>#Intent;scheme=totaldrop;package=app.totaldrop;end` adresini kullanır ([#507](https://github.com/totaldrop-app/totaldrop/issues/507), `site/tools/test-receive-link.mjs`): Android 11 (`API 30`) emülatöründe **Chrome 83** (`83.0.4103.106`) ve **Firefox for Android 160** (`160.0`) üzerinde doğrulandığı üzere bu bağlantı kodu seçim penceresi göstermeden yalnızca `app.totaldrop` paketine verir (uygulama kurulu değilse rakip `totaldrop://` uygulamasına gitmez; Firefox `market://` açar, Play Store olmayan çıplak görüntüde Chrome sayfada kalır). Diğer Chromium tabanlı tarayıcıların (Samsung Internet, Edge, Brave, Opera, Vivaldi), Chrome Custom Tabs'ın ve `Intent.parseUri` uygulayan WebView tabanlı tarayıcıların (ör. DuckDuckGo) da aynı şekilde davranması beklenir (cihazda henüz doğrulanmadı). Tablet masaüstü kipinde ve "Masaüstü sitesi" açıkken Android algılaması `navigator.userAgentData.platform` ile Blink/Gecko'nun `"Linux armv81"` `navigator.platform` değerini de kontrol eder (birim testleriyle sınandı; fiziksel ARM Android cihazlarda doğrulanmadı). Aktarım sürerken, teklif yanıt beklerken ya da alınan bir metin ekrandayken gelen bağlantı kutuya dokunmaz; kişiye söylenir. Kodun yerinde kod olmayan bir şey taşıyan bağlantı da kutuyu boş bırakır ve kişiye söylenir ([#445](https://github.com/totaldrop-app/totaldrop/issues/445)). Gönder ekranı kod beklerken `https://totaldrop.app/r#<kod>` adresini cihazda Rust `qrcode` ile QR kod olarak çizer (`TransferCode::qr_link`); büyütülmüş QR penceresi bekleme aşaması biter bitmez kendiliğinden kapanır. Al ekranında isteğe bağlı kamera izni (`android.permission.CAMERA`; `android.hardware.camera` ve `android.hardware.camera.any` için `android:required="false"`) yalnızca "QR kodu tara" açıldığında dışa kapalı `QrScanActivity` içinde istenir (Jetpack CameraX + `zxing-cpp`, karar 0023, [#29](https://github.com/totaldrop-app/totaldrop/issues/29)); Play Services ya da ağ çağrısı yoktur, kamera kareleri yalnızca bellekte okunup hemen kapatılır. `zxing-cpp` yalnızca `QR_CODE` ve `TextMode.PLAIN` (`maxNumberOfSymbols = 4`) ile çalışır; görünümdeki ilgisiz QR kodlar yok sayılır, yalnızca 1.024 karakteri aşmayan TotalDrop alım öneki (`https://totaldrop.app/r#…`, `https://totaldrop.app/r/#…` ya da `totaldrop://r/…`) taşıyan aday Dart'a döner ve Rust'ta `TransferCode::from_qr` ile doğrulanır (`http://` ve çıplak kodlar reddedilir, `fuzz/fuzz_targets/code.rs` kapsamında). Taranan kod da yalnızca kod giriş aşamasındayken kutuyu doldurur, kendiliğinden bağlanmaz | App Links doğrulaması yalnızca Play'in imzaladığı kurulumlar içindir; Play dışından başka anahtarla imzalı kurulumlarda, kurulumda doğrulama başarısız olduğunda (site o an erişilemezse ya da dosya yanlışsa) ya da kişi "desteklenen bağlantıları" kapattığında `https://totaldrop.app/r` önce tarayıcıda açılır, ancak düğme `intent://` ile paketi sabitlediği için kodu başka bir uygulamaya vermez (doğrulananlar: API 30 emülatöründe Chrome 83 ve Firefox 160; diğer Android tarayıcıları, Custom Tabs ve WebView'lar beklenir/doğrulanmadı). `intent://` adreslerini çözmeyen gömülü uygulama içi WebView'larda (`Intent.parseUri` desteği eklenmemiş `android.webkit.WebView` kullanan uygulama içi tarayıcılar) ya da Opera Mini'nin aşırı veri tasarrufu kipinde düğme uygulamayı açamaz; bu durumda da kod başka bir uygulamaya gitmez ve kişi sayfadaki "Kodu kopyala" düğmesini kullanır. Hem `userAgent` ve `userAgentData.platform` hem de `navigator.platform` (`"Linux armv81"`) bilgisinin Android'i gizlediği durumda (ör. fiziksel ARM Android cihazlarda `"Linux armv81"` algılaması beklendiği gibi çalışmazsa — henüz fiziksel cihazda doğrulanmadı — ya da ARM dışı bir Android yapısında "Masaüstü sitesi" açılmışsa) sayfa diğer platformlarda olduğu gibi `totaldrop://r/<kod>` adresine düşer; `totaldrop://` şemasını tanımlayan başka bir uygulama böyle bir durumda ya da doğrudan `totaldrop://` bağlantısı açan üçüncü taraf sayfalarda kodu alabilir. Dosyanın yayında olduğunu sitenin dağıtım sonrası denetimi sınar (`server/tools/probe.mjs`). Bağlantıyı açan biri ya da görüş alanındaki sahte bir TotalDrop QR kodu, kişinin yazmakta olduğu kodun yerine kendi kodunu koyabilir; kişi fark etmeden "Bağlan"a basarsa o kişinin teklifini görür (dosyalar yine ancak kabul edince yazılır). Gönderenin ekranında beklerken gösterilen QR kodu yakındaki bir kamerayla ya da gözle okunabilir; bekleme bitince büyütülmüş QR penceresi kapanır, dört doğrulama kelimesi (T2) ve teklif onayı kalır. `zxing-cpp` kamera karelerini JNI arkasında C++ ile çözer (`libzxingcpp_android.so`); kameraya tutulan özel hazırlanmış bir görüntü `zxing-cpp` içinde bellek güvenliği hatası tetiklerse uygulama sürecinde çalışır (`QR_CODE` ve `TextMode.PLAIN` ile sınırlı, sabit sürüm). Gönder ekranında yazılmakta olan bir metin ve kopyalanmakta olan bir paylaşım, bağlantı Al ekranını açarken kapanır (kısayollarda da böyledir). Etkinliğin başlatıldığı adres, kodla birlikte sistem günlüğüne yazılabilir; bunu yalnızca adb ve hata raporları okur |

## Güvence gerekçesi

Bu bölüm, [SECURITY.md](../SECURITY.md)'deki güvenlik gereksinimlerinin
neden karşılandığını savunur. Bağımsız bir denetimin yerini tutmaz; denetçi
için başlangıç noktasıdır.

**Tehdit modeli ve güven sınırları** yukarıda: korunan varlıklar,
saldırganlar, güven sınırları ve T1–T13. Mimari ve sınırların nerede
durduğu [mimari.md](mimari.md) içinde.

**Güvenli tasarım ilkeleri nasıl uygulanıyor:**

- *En az yetki ve en az bilgi:* sunucular yalnızca ulaştırır; içeriği,
  kodu ve anahtarları görmez, kayıt tutmaz. Hesap yoktur. CI iş akışları
  en az yetkiyle çalışır, eylemler SHA'ya sabitlidir.
- *Güven kullanıcıdan gelir, sunucudan değil:* iki cihaz yalnızca kodu
  bildikleri için birbirine güvenir (CPace), araya girme dört doğrulama
  kelimesiyle görünür olur (T2).
- *Hata durumunda güvenli kapanma (fail closed):* yanlış kod, bozuk mesaj, sınır aşımı
  ya da doğrulanmayan parça bağlantıyı kapatır; dosya ancak BLAKE3
  doğrulamasından sonra yerine konur (T7).
- *Derinlemesine savunma:* QUIC/TLS 1.3 içinde Noise, onun içinde dosya
  başına STREAM şifrelemesi (T1); klasik ve kuantum sonrası anahtarların
  ikisinden birden türeyen oturum anahtarları (T4).
- *Basitlik ve tek kaynak:* protokol ve kriptografi tek çekirdekte durur;
  uygulamalar kriptografi yapmaz. Yeni kriptografik yapı icat edilmez:
  yayımlanmış yapılar (CPace, STREAM) bakımlı kütüphanelerin ilkelleri
  üzerine kurulur ve taslakların test vektörleriyle sınanır.
- *Girdiye güvenmeme:* istemcide karşı cihazdan ve sunuculardan gelen her
  kablo mesajı `totaldrop-proto`'da, izin listesiyle ve sınırlarla
  ayrıştırılır (T7, T8); bu ayrıştırıcıların fuzz hedefi vardır. Linux'ta
  oturum veriyolundan gelen istekler `linux/` içinde sınırlanır (T13).

**Yaygın açık sınıflarına karşı:**

| Sınıf | Karşılık |
| --- | --- |
| Bellek güvenliği (taşma, serbest bırakılmış belleği kullanma) | Rust; `crates/` ve `server/` içinde `unsafe_code = "forbid"`. İstisnalar: Linux uygulamasındaki Qt köprüsü bildirimleri ve Qt başlamadan önce ortam değişkeni ayarlayan tek satır, köprünün C++ başlıkları, Android köprüsünün (`app/rust`) üretilmiş kodu ve Android'de yalnızca `QR_CODE` + `TextMode.PLAIN` ile kamera karelerini okuyan `zxing-cpp` C++ JNI kütüphanesi (karar 0023, [#29](https://github.com/totaldrop-app/totaldrop/issues/29)) |
| Yol geçişi, sembolik bağ, üzerine yazma | T7: yol denetimi, yalnızca alma klasörünün altı, var olanın üzerine yazmama |
| Kaynak tüketme | T8, T9: girdi, manifest, mesaj, süre ve bayt sınırları |
| Tekrar oynatma ve sürüm düşürme | Her aktarımda yeni, tek kullanımlık anahtarlar; protokolün tek bir sürümü ve şifre takımı var (TD0; `totaldrop-core/src/pairing.rs` içinde `VERSIONS = [0]`), düşürülecek eski bir sürüm yok |
| Zayıf ya da yanlış kullanılan kriptografi | Protokol katmanında (TD0) yalnızca CPace (ristretto255, SHA-512), Noise XXpsk3 (X25519, ChaCha20-Poly1305, BLAKE2b), ML-KEM-768, Ed25519 ve BLAKE3. Taşıma katmanında QUIC ve WebSocket için TLS 1.3 (rustls, `ring` sağlayıcısı; AES-GCM ve ChaCha20-Poly1305, X25519 ve P-256/P-384). SHA-1, MD5, CBC yok; rastgelelik işletim sisteminden |
| Web açıkları (XSS, tıklama korsanlığı) | Sitede dışarıdan betik yok, sıkı CSP, `frame-ancestors 'none'`, HSTS (`site/public/_headers`) |
| Tedarik zinciri | T11, T12: kilitli bağımlılıklar, `cargo-deny`, Dependabot, CodeQL, CI'da derleme ve imzalı derleme kanıtı |
| Gizli bilgi sızması | Gizli değerler (Play yükleme anahtarı ve parolası, Google Play hizmet hesabı, Cloudflare API belirteci, e-posta hedefleri `MAIL_FORWARD_TO`) yalnızca korumalı CI ortamlarında ve proje liderinde; Android yayınında `ANDROID_UPLOAD_*` yalnızca depo kodu indirmeyen `sign` işinde, `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON` ise yalnızca `upload` işinde okunur (`build` işinde gizli değer yoktur); Linux derleme kanıtı anahtarsız (Sigstore); gizli bilgi taraması ve push koruması açık. Cloudflare belirteci e-posta Worker'ını da dağıtabilir: belirteci ya da dağıtım işini ele geçiren biri Worker'a yönlendirilen adreslere (`hello@`, catch-all) gelen postayı okuyabilir. Bu yüzden `security@` ve `privacy@` doğrudan kuralda kalır (#415) |

**Kanıt:** güvenlik kurallarının testleri depoda durur ve her PR'da
çalışır; ayrıştırıcıların fuzz hedefleri her hafta çalışır. CodeQL her PR'ı
tarar; OpenSSF Scorecard sonucu herkese açıktır (README'deki rozet). Kalan
riskler yukarıdaki tabloda; issue'su olanlar bağlantılıdır, hepsi 1.0
öncesi bağımsız denetimde ayrıca incelenir.

## Bundled Linux runtimes (AppImage and portable tarball)

Unlike native `.deb`, `.rpm`, and Arch packages (which dynamically
link the distribution's system Qt 6 and receive OS security updates
automatically) or Flatpak (whose KDE runtime is updated independently by
Flathub), Universal `.AppImage` and portable desktop `.tar.gz` bundles
(`packaging/appimage/`, [#761](https://github.com/totaldrop-app/totaldrop/issues/761))
ship a self-contained copy of Debian 13's Qt 6.8 libraries, Qt SVG/image
plugins, and a `usr/lib-compat/` glibc/`libstdc++` fallback for older LTS
hosts.

- **Residual risk:** A vulnerability in bundled Qt 6, image/SVG decoders,
  HarfBuzz/ICU/PCRE2, or the `usr/lib-compat/` libraries is not patched by
  the host OS package manager; fixing it requires rebuilding and publishing
  a new TotalDrop Linux release (and users updating the bundle).
- **Mitigation and tracking:**
  - All bundled runtime binaries come from the digest-pinned Debian 13
    container (`packaging/containers/appimage.Dockerfile`, sharing
    `debian.Dockerfile`'s `@sha256` digest) and the pinned `type2-runtime`
    release tag + SHA-256 checksum, verified by `packaging/check-versions.sh`
    and built reproducibly with Sigstore build provenance.
  - `packaging/appimage/bundle_runtime.py` and
    `packaging/check-package-contents.sh` keep host GPU/Mesa/Vulkan, core
    X11/Wayland, D-Bus, fontconfig, and NSS libraries out of `usr/lib/` so
    those continue to receive host OS updates, and `AppRun` hardens
    `LD_LIBRARY_PATH` / `--library-path` against CWD injection.
  - Debian 13's support window is checked weekly by
    `.github/workflows/eol.yml` (`tools/check-eol.mjs`). When a Debian
    Security Advisory (DSA) or upstream Qt 6 CVE affects bundled libraries
    in Debian 13, maintainers refresh the shared Debian 13 `@sha256` base
    digest and cut a `linux-v*` patch release so AppImage and portable
    tarball users receive the patched runtime. Users who want automatic
    OS-managed Qt security updates should prefer their distribution's native
    package or Flatpak.

## Hesap (tasarımda, kod yok)

İsteğe bağlı hesap henüz yalnızca tasarımdır ([hesap.md](hesap.md),
[karar 0013](kararlar/0013-hayalet-halka-hesap.md)). Kod yazılmadan önce bu
iddialar Tamarin modelinde lemma, kodda test olur.

Ek saldırganlar:

8. **Çalınan ya da çıkarılmış cihaz:** bir zamanlar halkanın üyesiydi.
9. **Kurtarma ifadesini ele geçiren.**
10. **Kötü niyetli bilinen kişi:** sizinle eşleşmiş, cihazlarınızı ya da
    öteki kişilerinizi öğrenmek ister.

| # | Tehdit | Saldırgan | Karşılık | Kalan risk |
| --- | --- | --- | --- | --- |
| H1 | Halkaya sahte cihaz eklemek | 2, 8 | Üyeliği yalnızca mevcut cihazın yönetim anahtarı (`AK`) ya da gecikmeli kurtarma anahtarı değiştirir; kişiler her başta işlem türünü, imzayı, sıkı mod ilkesini ve önceki köke karşı Merkle kanıtını denetler; `döndür`de kök değişmez (P1) | Kurtarma yolu: bkz. H4; çıkarılmadan önce kilidi açık ele geçirilen cihaz, `AK` ile cihaz ekleyebilir |
| H2 | Kişiye eski ya da farklı cihaz listesi göstermek (geri alma, çatal, dondurma) | 2 + 8 | Bağımsız tanıklı anonim şeffaflık günlüğü; anahtar başına her geçerli değer saklanır, birden çoğu çataldır; `çıkar`, `döndür`ün önüne geçer; her gönderimden önce en çok 1 saatlik tanıklı kök ve sonraki dönemin yokluk kanıtı (P2, P3) | Yeter sayıda tanık sunucuyla iş birliği yaparsa korumaz; anahtarı bilen biri çöp değerlerle bir dönemi geçici olarak kilitleyebilir |
| H3 | Çıkarılan cihazın yeni dosyaları alması ya da halka adına göndermesi | 2 + 8 | Çıkarmada halka sırrı yenilenir; kişi anahtarları karşı halkanın güncel anahtarına HPKE ile yenilenir; tanıkların dahil etme zorlaması (sansüre karşı); gönderirken ve alırken tazelik denetimi (P3) | Çıkarmaya ve sonraki 2 saate kadar geçen süre; eski başı sabitlemiş kişiler geç bir çatalla kapalı bırakılabilir (hizmet kaybı, `RK` ya da yeniden eşleşme çözer); yeter sayıda tanık iş birliği yaparsa korumaz; tanıklı kök gecikirse gönderim durur (hizmet kaybı) |
| H4 | İfadeyle sessizce cihaz eklemek ya da kişileri öğrenmek | 9, 2 + 9, 8 + 9 | Bekleme (2+ cihazda 72 saat, tek cihazda 7 gün) tanık zamanıyla; kurtarma çatal açmaz, herhangi bir cihazın `AK` reddi her zaman sayılır; `çatal_çöz` sonrası da kişiler yeniden doğrular; aylık kurtarma kaydında yalnızca son baş var, kişi defteri yok; kişilerle doğrulama kelimelerini yeniden karşılaştırma, otomatik kabul yok (P7) | Telefon (ya da çıkarılmış eski bir cihaz) ve ifade birlikte ele geçirilirse korumaz; kişiler yeniden doğrulamada fark edebilir; sunucu ve tanıklar reddi sansürlerse bekleme yalnızca gecikmedir, koruma kişilerin yeniden doğrulamasıdır |
| H5 | Kişi listesini zehirlemek (bir kişinin anahtarını değiştirmek) | 8 | Kişi defteri imzalı ve yalnızca eklenebilir; değişiklik eşleşme dökümüne bağlı; çıkarılan cihazın dokunduğu kişiler yeniden doğrulanır | Çıkarılmadan önceki değişiklikler, yeniden doğrulamaya kadar |
| H6 | Hesapları, cihazları ya da kişi ilişkilerini çıkarmak | 2 | Sunucuda hesap tablosu yok; günlük dönen kutu adları; yön başına kutular; günlük anahtarları ve değerleri yalnızca başı bilenlerce hesaplanır ve açılır (P5) | IP ve zamanlama: aynı NAT'tan bağlanan cihazlar ve kutular ilişkilendirilebilir; tanıklar bir halkanın kayıt bildirimlerini IP ve zamanla ilişkilendirebilir; OHTTP/Tor sonraki aşamada |
| H7 | Cihaz sayınızı ya da halkanızın değişimlerini öğrenmek | 10, 8 | Halka başı 16'ya dolgulu, tuzlu Merkle ağacı; dönem başına tek cihaz döndürür (P6) | Kişi zamanla el sıkışmalarda gördüğü cihazları sayabilir; bir baş bilen (engellenmiş kişi, çıkarılmış cihaz da) ileriki başların zamanlarını ve işlem türünü izleyebilir |
| H8 | Bir kişiyi adla taklit etmek | 10 | Ad yerel; önerilen ad otomatik dolmaz; benzer ad uyarısı; 88 bitlik işaret | Kullanıcı uyarıyı ve işareti yok sayarsa |
| H9 | Kutu açma ile kaynak tüketmek | 1, 10 | ARC jetonu, iş kanıtı, IP sınırı, kutu boyutu ve ömrü | Botnet; operatör NAT'ı arkasındaki kullanıcılar sınıra takılabilir |
| H10 | Her istemciye ayrı ARC anahtarı vererek etiketlemek | 2 | ARC anahtarları şeffaflık günlüğünde yayımlanır (anahtar tutarlılığı) | Kimlik bilgisi alma anında IP görülür |
| H11 | Yeni cihaz eklerken araya girmek | 1 | QR ya da kod (CPace) zorunlu; yerel ağ yalnızca bulma için; kelime seçme | Kullanıcı yanlış kelimeyi seçerse |

## Kapsam dışı

- Ele geçirilmiş bir cihaz: kötü amaçlı yazılım dosyaları gönderilmeden
  önce ya da alındıktan sonra okuyabilir.
- Gönderilen dosyanın içeriği: TotalDrop zararlı bir dosyayı tanımaz;
  alıcı açmadan önce karar verir.
- Trafiğin varlığı ve hacmi: bir gözlemci bir aktarımın olduğunu ve
  büyüklüğünü görebilir (gizlilik modundaki boyut gizleme ileride).

## Açık işler

Bu belgedeki "kalan risk" sütunundaki her madde bir issue ile izlenir ve
1.0 öncesi bağımsız denetimde ayrıca incelenir.
