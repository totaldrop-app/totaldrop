// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Czech (`cs`).
class AppLocalizationsCs extends AppLocalizations {
  AppLocalizationsCs([String locale = 'cs']) : super(locale);

  @override
  String get appTagline => 'Jakýkoli soubor, komukoli, kamkoli.';

  @override
  String get homeSendTitle => 'Odeslat';

  @override
  String get homeSendBody => 'Vyberte soubory a sdílejte krátký kód';

  @override
  String get homeReceiveTitle => 'Přijmout';

  @override
  String get homeReceiveBody => 'Zadejte kód a uložte soubory';

  @override
  String get homeFooter =>
      'Koncové šifrování. Žádný účet, e-mail ani telefonní číslo.';

  @override
  String get settings => 'Nastavení';

  @override
  String get sendTitle => 'Odeslat soubory';

  @override
  String get sendAddFiles => 'Přidat soubory';

  @override
  String get sendEmpty => 'Zatím nic nevybráno';

  @override
  String get sendEmptyHint =>
      'Přidejte soubory, které chcete odeslat. Příjemce dostane přesně tyto a nic jiného.';

  @override
  String get sendStrongCode => 'Silnější kód';

  @override
  String get sendStrongCodeHint =>
      'Tři slova místo dvou: mnohem těžší uhodnout';

  @override
  String get sendCreateCode => 'Vytvořit kód';

  @override
  String get sendCounting => 'Počítání…';

  @override
  String get sendRemove => 'Odebrat';

  @override
  String get sendPreparing => 'Příprava souborů…';

  @override
  String get sendAddFailed =>
      'Soubory se nepodařilo přidat. Zkuste to znovu. Pokud se to stane znovu, zkontrolujte, zda je v tomto zařízení dost volného místa, nebo vyberte soubory z jiného místa.';

  @override
  String get sendYourCode => 'Váš kód';

  @override
  String get sendCodeHint =>
      'Na druhém zařízení otevřete TotalDrop, klepněte na Přijmout a zadejte tento kód.';

  @override
  String get sendWaiting => 'Čekání na příjemce…';

  @override
  String get sendCopy => 'Kopírovat';

  @override
  String get sendCopied => 'Kód zkopírován';

  @override
  String get sendShare => 'Sdílet';

  @override
  String sendShareText(String code) {
    return 'Přijmi moje soubory v TotalDrop. Kód: $code';
  }

  @override
  String get sendSending => 'Odesílání';

  @override
  String get sendDone => 'Odesláno a ověřeno';

  @override
  String sendDoneBody(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Všech $countString souborů dorazilo v pořádku.',
      many: 'Všech $countString souboru dorazilo v pořádku.',
      few: 'Všechny $countString soubory dorazily v pořádku.',
      one: 'Soubor dorazil v pořádku.',
    );
    return '$_temp0';
  }

  @override
  String sendSomeFailed(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$countString souborů nedorazilo v pořádku a bylo zahozeno.',
      many: '$countString souboru nedorazilo v pořádku a bylo zahozeno.',
      few: '$countString soubory nedorazily v pořádku a byly zahozeny.',
      one: 'Jeden soubor nedorazil v pořádku a byl zahozen.',
    );
    return '$_temp0';
  }

  @override
  String itemsAndSize(int count, String size) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$countString položek',
      many: '$countString položky',
      few: '$countString položky',
      one: '$countString položka',
    );
    return '$_temp0 · $size';
  }

  @override
  String get receiveTitle => 'Přijmout soubory';

  @override
  String get receiveCodeLabel => 'Kód';

  @override
  String get receiveCodeHint => '7-harbor-rocket';

  @override
  String get receiveCodeHelp => 'Požádejte odesílatele o kód.';

  @override
  String get receiveCodeInvalid =>
      'Tohle nevypadá jako kód. Kód začíná číslem, za kterým následují dvě nebo tři slova.';

  @override
  String get receivePaste => 'Vložit';

  @override
  String get receiveConnect => 'Připojit';

  @override
  String get receiveConnecting => 'Navazování zabezpečeného spojení…';

  @override
  String get receiveOffer => 'Příchozí soubory';

  @override
  String receiveOfferSummary(int files, String size) {
    final intl.NumberFormat filesNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String filesString = filesNumberFormat.format(files);

    String _temp0 = intl.Intl.pluralLogic(
      files,
      locale: localeName,
      other: '$filesString souborů',
      many: '$filesString souboru',
      few: '$filesString soubory',
      one: '$filesString soubor',
    );
    return '$_temp0 · $size';
  }

  @override
  String receiveAndMore(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return 'a $countString dalších';
  }

  @override
  String receiveSaveTo(String folder) {
    return 'Uloženo do $folder';
  }

  @override
  String get receiveAccept => 'Přijmout';

  @override
  String get receiveDecline => 'Odmítnout';

  @override
  String get receiveDeclined => 'Soubory jste odmítli.';

  @override
  String get receiveReceiving => 'Přijímání';

  @override
  String get receiveDone => 'Přijato a ověřeno';

  @override
  String get verificationTitle => 'Ověřovací slova';

  @override
  String get verificationHint =>
      'Druhá osoba vidí stejná čtyři slova. Pokud se liší, přestaňte.';

  @override
  String get sameNetworkNote =>
      'Funguje přes internet. Když se zařízení nemohou spojit přímo, šifrovaný přenos jde přes zprostředkující server, který ho nemůže přečíst.';

  @override
  String get done => 'Hotovo';

  @override
  String get tryAgain => 'Zkusit znovu';

  @override
  String get cancel => 'Zrušit';

  @override
  String get cancelTransferTitle => 'Zastavit tento přenos?';

  @override
  String get cancelTransferBody =>
      'Druhá strana se dozví, že byl přenos zastaven.';

  @override
  String get keepGoing => 'Pokračovat';

  @override
  String get stop => 'Zastavit';

  @override
  String get moreInfo => 'Podrobnosti';

  @override
  String get errorWrongCode =>
      'Kód nesouhlasil. Byl chybně zadán, nebo se někdo pokusil přenos zachytit. Nic nebylo odesláno. Začněte znovu s novým kódem.';

  @override
  String get errorPeerLeft => 'Druhá strana odešla před dokončením přenosu.';

  @override
  String get errorDeclined => 'Příjemce soubory odmítl.';

  @override
  String get errorCancelled => 'Druhá strana přenos zastavila.';

  @override
  String get errorStopped => 'Zastaveno na tomto zařízení.';

  @override
  String get errorInvalidCode => 'Tento kód není platný.';

  @override
  String get errorServer =>
      'Nelze se spojit se serverem TotalDrop. Zkontrolujte připojení k internetu.';

  @override
  String get errorCodeNotInUse =>
      'Tento kód se nepoužívá: byl chybně zadán, vypršel nebo už byl použit. Požádejte odesílatele o nový.';

  @override
  String get errorCodeExpired =>
      'Kód vypršel dřív, než ho někdo použil. Pro nový kód odešlete soubory znovu.';

  @override
  String get errorBadServer =>
      'Adresa serveru není platná. Musí začínat wss://.';

  @override
  String get errorRateLimited =>
      'Příliš mnoho pokusů za sebou; chvíli počkejte a zkuste to znovu.';

  @override
  String get errorConnect =>
      'Nelze se připojit k druhému zařízení. Zkontrolujte, že jsou obě zařízení online, a zkuste to znovu.';

  @override
  String get errorInvalidOffer =>
      'Nabídka porušila bezpečnostní pravidlo, a proto byla odmítnuta.';

  @override
  String get errorStorage => 'Soubor nelze přečíst nebo uložit.';

  @override
  String get errorOther => 'Něco se pokazilo.';

  @override
  String get causeTimedOut =>
      'Spojení přestalo odpovídat. Jedno ze zařízení možná ztratilo síť nebo přešlo do režimu spánku.';

  @override
  String get causeConnectionLost => 'Spojení s druhým zařízením se přerušilo.';

  @override
  String get causeNoRoute =>
      'Druhé zařízení se nepodařilo zastihnout přímo ani přes zprostředkující server.';

  @override
  String get causeRelay =>
      'Zprostředkující server není dostupný nebo není nastaven, případně obě zařízení nepoužívají tentýž.';

  @override
  String get causeProtocol =>
      'Druhé zařízení poslalo něco, čemu tato verze nerozumí. Pomoci může aktualizace TotalDrop na obou zařízeních.';

  @override
  String get causeDiskFull => 'Na tomto zařízení není dost volného místa.';

  @override
  String get causeNoPermission =>
      'TotalDrop nemá oprávnění číst nebo zapisovat potřebný soubor či složku.';

  @override
  String get causeNotFound =>
      'Soubor nebo složku se nepodařilo najít. Možná byly přesunuty nebo smazány.';

  @override
  String get causeReadOnly => 'Složka je na disku, na který nelze zapisovat.';

  @override
  String get causeFileChanged =>
      'Soubor se během odesílání změnil. Až bude uložený, pošlete ho znovu.';

  @override
  String get technicalDetail =>
      'Technická zpráva v angličtině, kterou přiložte při hlášení problému:';

  @override
  String get settingsServer => 'Server pro navázání spojení';

  @override
  String get settingsServerHelp =>
      'Pomáhá dvěma zařízením se stejným kódem najít se navzájem. Nikdy nevidí vaše soubory ani klíče.';

  @override
  String get settingsServerReset => 'Použít výchozí';

  @override
  String get settingsServerInvalid => 'Musí začínat wss://';

  @override
  String get settingsSave => 'Uložit';

  @override
  String get settingsAbout => 'O aplikaci';

  @override
  String get settingsAboutBody =>
      'TotalDrop je zdarma a má otevřený zdrojový kód, financují ho dary. Licence GPL-3.0-or-later.';

  @override
  String get settingsPrivacy => 'Soukromí';

  @override
  String get settingsPrivacyBody =>
      'Server pro navázání spojení, zprostředkující server a STUN server Cloudflare vidí vaši IP adresu, stejně jako druhé zařízení při přímém spojení (pokud není zapnutý režim soukromí). Žádný z nich nevidí názvy souborů, jejich obsah ani klíče. Naše servery samy nevedou záznamy, ale Cloudflare, který je provozuje, uchovává vzorek požadavků s IP adresami nejméně 31 dní. Soubory jdou přímo mezi zařízeními, když to jde, jinak přes zprostředkující server; v obou případech jsou koncově šifrované.';

  @override
  String get privacyMode => 'Skrýt mou adresu před druhým zařízením';

  @override
  String get privacyModeHint =>
      'Režim soukromí: vše jde přes zprostředkující server, takže druhé zařízení se vaši IP adresu nikdy nedozví. Je to pomalejší a druhé zařízení musí používat stejný zprostředkující server (výchozí to splňuje).';

  @override
  String get privacyModeConfirmTitle => 'Zapnout režim soukromí?';

  @override
  String get privacyModeConfirmBody =>
      'Přenosy budou pomalejší, protože nic nepůjde přímo mezi zařízeními. Server pro navázání spojení a zprostředkující server stále vidí vaši IP adresu; vaše soubory ani klíče nikdy nevidí.';

  @override
  String get privacyModeTurnOn => 'Zapnout';

  @override
  String settingsVersion(String version) {
    return 'Verze $version';
  }

  @override
  String sizeBytes(String value) {
    return '$value B';
  }

  @override
  String sizeKB(String value) {
    return '$value kB';
  }

  @override
  String sizeMB(String value) {
    return '$value MB';
  }

  @override
  String sizeGB(String value) {
    return '$value GB';
  }

  @override
  String sizeTB(String value) {
    return '$value TB';
  }

  @override
  String sizePB(String value) {
    return '$value PB';
  }

  @override
  String get draftTranslation =>
      'Tento překlad se kontroluje. Pomozte ho vylepšit na GitHubu.';

  @override
  String get settingsWordsEnglish =>
      'Kódy a ověřovací slova jsou v každém jazyce v angličtině, aby dvě zařízení v různých jazycích zobrazovala stejná slova.';

  @override
  String get sendDropHere => 'Přetáhněte soubory sem';

  @override
  String get sendDropHint => 'Soubory můžete také přetáhnout do tohoto okna.';

  @override
  String get keepAwakeReason => 'TotalDrop odesílá nebo přijímá soubory';

  @override
  String get sendQrHint =>
      'Nebo tento kód naskenujte fotoaparátem druhého zařízení.';

  @override
  String get sendWaitingAccept =>
      'Zkontrolujte slova a počkejte, až příjemce soubory přijme.';

  @override
  String get receiveFromImage => 'Načíst QR kód z obrázku';

  @override
  String get receiveQrNotFound => 'V tomto obrázku není kód TotalDrop.';

  @override
  String get pickTitle => 'Vyberte soubory k odeslání';

  @override
  String get pickImageTitle => 'Vyberte obrázek s QR kódem';

  @override
  String get openFolder => 'Otevřít složku';

  @override
  String get back => 'Zpět';

  @override
  String get codeSuggestions => 'Návrhy';

  @override
  String progressPercent(int percent) {
    final intl.NumberFormat percentNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String percentString = percentNumberFormat.format(percent);

    return '$percentString %';
  }

  @override
  String get editUndo => 'Zpět';

  @override
  String get editRedo => 'Znovu';

  @override
  String get editCut => 'Vyjmout';

  @override
  String get editCopy => 'Kopírovat';

  @override
  String get editPaste => 'Vložit';

  @override
  String get editDelete => 'Smazat';

  @override
  String get editSelectAll => 'Vybrat vše';

  @override
  String get transferNoticeChannel => 'Přenosy';

  @override
  String get transferNoticeSending => 'Odesílání přes TotalDrop';

  @override
  String get transferNoticeReceiving => 'Příjem přes TotalDrop';

  @override
  String get transferNoticeBody => 'Pokračuje, i když používáte jiné aplikace.';

  @override
  String get shareBusy =>
      'Přenos stále probíhá. Počkejte, až skončí, nebo ho zastavte, a pak sdílejte znovu.';

  @override
  String get linkBusy =>
      'Dokončete nebo zastavte to, co je na obrazovce, a pak odkaz otevřete znovu.';

  @override
  String shareSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other:
          '$count sdílených položek nebylo možné přečíst, proto byly vynechány.',
      many:
          '$count sdílené položky nebylo možné přečíst, proto byly vynechány.',
      few: '$count sdílené položky nebylo možné přečíst, proto byly vynechány.',
      one: 'Jednu sdílenou položku nebylo možné přečíst, proto byla vynechána.',
    );
    return '$_temp0';
  }

  @override
  String get desktopGenericName => 'Přenos souborů';

  @override
  String get desktopComment =>
      'Posílejte soubory přímo do jiného zařízení, koncově šifrované';

  @override
  String get desktopKeywords => 'poslat;přijmout;sdílet;přenos;soubory;';

  @override
  String get desktopSendWith => 'Odeslat pomocí TotalDrop';

  @override
  String get metainfoSummary => 'Posílejte soubory přímo do jiného zařízení';

  @override
  String get metainfoAbout =>
      'TotalDrop posílá soubory a složky z jednoho zařízení do druhého, koncově šifrované. Vyberte soubory, sdílejte krátký kód nebo QR kód a druhé zařízení je přijme. Žádný účet, e-mail ani telefonní číslo.';

  @override
  String get metainfoVerified =>
      'Každý soubor se po doručení ověří; poškozené soubory se zahodí';

  @override
  String get metainfoWords =>
      'Čtyři ověřovací slova ukážou, že mezi vámi nikdo není';

  @override
  String get metainfoTheme =>
      'Řídí se motivem vašeho prostředí: Plasma, Hyprland, Omarchy, GNOME';

  @override
  String get metainfoOnePackage =>
      'Používejte vždy jen jeden linuxový balíček. Flatpak a balíček .pkg, .deb nebo .rpm sdílejí jeden název, takže když je jeden otevřený, spuštění druhého jen přenese otevřené okno do popředí, místo aby otevřelo druhé.';

  @override
  String get otherPackageFlatpak =>
      'TotalDrop je už otevřený z Flatpaku, takže se jeho okno přeneslo do popředí. Používejte vždy jen jeden balíček: pro otevření tohoto ukončete to okno.';

  @override
  String get otherPackageSystem =>
      'TotalDrop je už otevřený z balíčku .pkg, .deb nebo .rpm, takže se jeho okno přeneslo do popředí. Používejte vždy jen jeden balíček: pro otevření tohoto ukončete to okno.';

  @override
  String get sendFlatpakUnreadable =>
      'Některé položky nelze z Flatpaku přečíst. Vyberte je pomocí Přidat soubory, nebo toto okno zavřete a zkuste to znovu.';

  @override
  String get sendText => 'Odeslat text';

  @override
  String get sendTextHint => 'Napište nebo vložte text k odeslání';

  @override
  String sendTextTooLong(String size) {
    return 'Text může mít nejvýše $size. Delší text pošlete jako soubor.';
  }

  @override
  String get sendTextDone => 'Text dorazil v pořádku.';

  @override
  String get sendClipboard => 'Odeslat schránku';

  @override
  String get sendClipboardEmpty => 'Ve schránce není žádný text.';

  @override
  String get receiveOfferText => 'Příchozí text';

  @override
  String get receiveOfferTextNote => 'Text se zobrazí zde, neukládá se.';

  @override
  String get receiveTextDone => 'Text přijat a ověřen';

  @override
  String get receiveTextDeclined => 'Text jste odmítli.';

  @override
  String get receiveTextHidden =>
      'Text obsahuje skryté znaky, zobrazené jako U+…. Zkopírováním získáte text přesně tak, jak dorazil.';

  @override
  String get sendTextHidden =>
      'Text obsahuje skryté znaky, například značky směru. Odešlou se spolu s ním.';

  @override
  String get sendClipboardKept =>
      'Napsaný text zůstal, schránka nebyla použita.';

  @override
  String get sendClipboardFilesKept =>
      'Vybrané soubory zůstaly, schránka nebyla použita.';

  @override
  String get sendTextShortened =>
      'Zobrazen je jen začátek textu, odešle se celý.';

  @override
  String get receiveTextShortened =>
      'Zobrazen je jen začátek textu. Kopírovat text zkopíruje celý.';

  @override
  String get copyText => 'Kopírovat text';

  @override
  String get textCopied => 'Text zkopírován';

  @override
  String get errorTextDamaged =>
      'Text nedorazil v pořádku, proto se nezobrazí.';

  @override
  String get setupBackgroundTitle => 'Přenosy pokračují na pozadí';

  @override
  String get setupBackgroundBody =>
      'Aby přenos pokračoval i po přepnutí do jiné aplikace nebo zamknutí obrazovky, povolte TotalDropu běžet bez omezení baterie. TotalDrop pracuje na pozadí jen během přenosu, který jste sami spustili.';

  @override
  String get setupBackgroundAllowed =>
      'Optimalizace baterie systému Android je pro TotalDrop vypnutá.';

  @override
  String get setupBackgroundRestricted =>
      'Optimalizace baterie systému Android je pro TotalDrop zapnutá: po přepnutí do jiné aplikace se přenos může zastavit.';

  @override
  String get setupBackgroundBattery => 'Otevřít nastavení baterie';

  @override
  String get setupBackgroundBatteryHint =>
      'Na stránce informací o aplikaci TotalDrop otevřete Baterii a povolte neomezené používání. Názvy těchto nastavení se v různých telefonech liší.';

  @override
  String setupBackgroundMaker(String maker) {
    return 'Telefony $maker mají vlastní spořič baterie';
  }

  @override
  String get setupBackgroundMakerBody =>
      'Otevřete také spořič baterie pro TotalDrop a zvolte „Bez omezení“. Pokud telefon nabízí Automatické spuštění, zapněte ho pro TotalDrop.';

  @override
  String get setupBackgroundMakerOpen => 'Otevřít spořič baterie TotalDropu';

  @override
  String get setupBackgroundAutostart => 'Otevřít Automatické spuštění';

  @override
  String get setupBackgroundSkip => 'Teď ne';

  @override
  String get settingsBackground => 'Přenosy na pozadí';

  @override
  String get settingsBackgroundOpen => 'Nastavení baterie';

  @override
  String get receiveScanQr => 'Naskenovat QR kód';

  @override
  String get receiveScanQrHint =>
      'Namiřte fotoaparát na QR kód na obrazovce odesílatele.';

  @override
  String get receiveCameraDenied =>
      'Přístup k fotoaparátu nebyl povolen. Kód můžete dál napsat nebo vložit.';

  @override
  String get receiveCameraUnavailable =>
      'Na tomto zařízení není dostupný fotoaparát. Kód napište nebo vložte.';

  @override
  String get receiveWith => 'Přijmout přes TotalDrop';

  @override
  String get shareText => 'Sdílet text';

  @override
  String get openLink => 'Otevřít odkaz';

  @override
  String get openLinkTitle => 'Otevřít tento odkaz?';

  @override
  String get openLinkBody => 'Adresa níže se otevře v prohlížeči.';

  @override
  String get openLinkConfirm => 'Otevřít';

  @override
  String get openLinkFailed =>
      'Žádná aplikace v tomto zařízení nedokázala odkaz otevřít.';

  @override
  String get settingsShortcut => 'Klávesová zkratka';

  @override
  String get settingsShortcutBody =>
      'Otevřete TotalDrop odkudkoli s textem ze schránky připraveným k odeslání. Nic se neodešle, dokud nevytvoříte kód.';

  @override
  String get settingsShortcutUnset => 'Nenastaveno';

  @override
  String get settingsShortcutSet => 'Nastavit zkratku';

  @override
  String get settingsShortcutChange => 'Změnit zkratku';

  @override
  String get settingsShortcutManual =>
      'Toto prostředí nenastavuje zkratky aplikací odtud. Přiřaďte klávesu v nastavení prostředí nebo správce oken příkazu:';

  @override
  String get errorRelayLimitExceeded =>
      'Tento přenos překračuje limit velikosti hostovaného přenašeče. Pro přímý přenos vypněte režim soukromí nebo použijte vlastní přenašeč.';

  @override
  String get settingsLicenses => 'Licence open source';
}
