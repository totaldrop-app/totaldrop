// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Dutch Flemish (`nl`).
class AppLocalizationsNl extends AppLocalizations {
  AppLocalizationsNl([String locale = 'nl']) : super(locale);

  @override
  String get appTagline => 'Elk bestand, naar iedereen, overal.';

  @override
  String get homeSendTitle => 'Versturen';

  @override
  String get homeSendBody => 'Kies bestanden en deel een korte code';

  @override
  String get homeReceiveTitle => 'Ontvangen';

  @override
  String get homeReceiveBody => 'Voer een code in en sla de bestanden op';

  @override
  String get homeFooter =>
      'End-to-end versleuteld. Geen account, geen e-mail, geen telefoonnummer.';

  @override
  String get settings => 'Instellingen';

  @override
  String get sendTitle => 'Bestanden versturen';

  @override
  String get sendAddFiles => 'Bestanden toevoegen';

  @override
  String get sendEmpty => 'Nog niets geselecteerd';

  @override
  String get sendEmptyHint =>
      'Voeg de bestanden toe die je wilt versturen. De ontvanger krijgt precies deze, verder niets.';

  @override
  String get sendStrongCode => 'Sterkere code';

  @override
  String get sendStrongCodeHint =>
      'Drie woorden in plaats van twee: veel moeilijker te raden';

  @override
  String get sendCreateCode => 'Code maken';

  @override
  String get sendCounting => 'Tellen…';

  @override
  String get sendRemove => 'Verwijderen';

  @override
  String get sendPreparing => 'Je bestanden worden voorbereid…';

  @override
  String get sendAddFailed =>
      'De bestanden konden niet worden toegevoegd. Probeer het opnieuw. Gebeurt het weer, controleer dan of er genoeg vrije ruimte op dit apparaat is, of kies de bestanden op een andere plek.';

  @override
  String get sendYourCode => 'Je code';

  @override
  String get sendCodeHint =>
      'Open TotalDrop op het andere apparaat, tik op Ontvangen en voer deze code in.';

  @override
  String get sendWaiting => 'Wachten op de ontvanger…';

  @override
  String get sendCopy => 'Kopiëren';

  @override
  String get sendCopied => 'Code gekopieerd';

  @override
  String get sendShare => 'Delen';

  @override
  String sendShareText(String code) {
    return 'Ontvang mijn bestanden met TotalDrop. Code: $code';
  }

  @override
  String get sendSending => 'Versturen';

  @override
  String get sendDone => 'Verstuurd en gecontroleerd';

  @override
  String sendDoneBody(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Alle $countString bestanden zijn ongeschonden aangekomen.',
      one: 'Het bestand is ongeschonden aangekomen.',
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
      other:
          '$countString bestanden zijn niet ongeschonden aangekomen en zijn verwijderd.',
      one: 'Eén bestand is niet ongeschonden aangekomen en is verwijderd.',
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
      other: '$countString items',
      one: '$countString item',
    );
    return '$_temp0 · $size';
  }

  @override
  String get receiveTitle => 'Bestanden ontvangen';

  @override
  String get receiveCodeLabel => 'Code';

  @override
  String get receiveCodeHint => '7-harbor-rocket';

  @override
  String get receiveCodeHelp => 'Vraag de afzender om de code.';

  @override
  String get receiveCodeInvalid =>
      'Dat lijkt geen code. Een code begint met een getal, gevolgd door twee of drie woorden.';

  @override
  String get receivePaste => 'Plakken';

  @override
  String get receiveConnect => 'Verbinden';

  @override
  String get receiveConnecting => 'Veilige verbinding maken…';

  @override
  String get receiveOffer => 'Inkomende bestanden';

  @override
  String receiveOfferSummary(int files, String size) {
    final intl.NumberFormat filesNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String filesString = filesNumberFormat.format(files);

    String _temp0 = intl.Intl.pluralLogic(
      files,
      locale: localeName,
      other: '$filesString bestanden',
      one: '$filesString bestand',
    );
    return '$_temp0 · $size';
  }

  @override
  String receiveAndMore(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return 'en nog $countString';
  }

  @override
  String receiveSaveTo(String folder) {
    return 'Opgeslagen in $folder';
  }

  @override
  String get receiveAccept => 'Accepteren';

  @override
  String get receiveDecline => 'Weigeren';

  @override
  String get receiveDeclined => 'Je hebt de bestanden geweigerd.';

  @override
  String get receiveReceiving => 'Ontvangen';

  @override
  String get receiveDone => 'Ontvangen en gecontroleerd';

  @override
  String get verificationTitle => 'Verificatiewoorden';

  @override
  String get verificationHint =>
      'De ander ziet dezelfde vier woorden. Als ze verschillen, stop dan.';

  @override
  String get sameNetworkNote =>
      'Werkt via het internet. Als de apparaten elkaar niet rechtstreeks kunnen bereiken, gaat de versleutelde overdracht via de relayserver, die haar niet kan lezen.';

  @override
  String get done => 'Klaar';

  @override
  String get tryAgain => 'Opnieuw proberen';

  @override
  String get cancel => 'Annuleren';

  @override
  String get cancelTransferTitle => 'Deze overdracht stoppen?';

  @override
  String get cancelTransferBody =>
      'De andere kant krijgt te horen dat de overdracht is gestopt.';

  @override
  String get keepGoing => 'Doorgaan';

  @override
  String get stop => 'Stoppen';

  @override
  String get moreInfo => 'Details';

  @override
  String get errorWrongCode =>
      'De code kwam niet overeen. Hij is verkeerd getypt, of iemand heeft geprobeerd de overdracht te onderscheppen. Er is niets verstuurd. Begin opnieuw met een nieuwe code.';

  @override
  String get errorPeerLeft =>
      'De andere kant is vertrokken voordat de overdracht klaar was.';

  @override
  String get errorDeclined => 'De ontvanger heeft de bestanden geweigerd.';

  @override
  String get errorCancelled => 'De andere kant heeft de overdracht gestopt.';

  @override
  String get errorStopped => 'Gestopt op dit apparaat.';

  @override
  String get errorInvalidCode => 'Die code is niet geldig.';

  @override
  String get errorServer =>
      'Kan de TotalDrop-server niet bereiken. Controleer je internetverbinding.';

  @override
  String get errorCodeNotInUse =>
      'Die code is niet in gebruik: hij is verkeerd getypt, verlopen of al gebruikt. Vraag de afzender om een nieuwe.';

  @override
  String get errorCodeExpired =>
      'De code is verlopen voordat iemand hem gebruikte. Verstuur opnieuw voor een nieuwe code.';

  @override
  String get errorBadServer =>
      'Het serveradres is niet geldig. Het moet beginnen met wss://.';

  @override
  String get errorRateLimited =>
      'Te vaak achter elkaar geprobeerd; wacht even en probeer het opnieuw.';

  @override
  String get errorConnect =>
      'Kan geen verbinding maken met het andere apparaat. Controleer of beide apparaten online zijn en probeer het opnieuw.';

  @override
  String get errorInvalidOffer =>
      'Het aanbod overtrad een veiligheidsregel en is daarom geweigerd.';

  @override
  String get errorStorage =>
      'Een bestand kon niet worden gelezen of opgeslagen.';

  @override
  String get errorOther => 'Er is iets misgegaan.';

  @override
  String get causeTimedOut =>
      'De verbinding reageert niet meer. Een van de apparaten is misschien zijn netwerk kwijt of in slaapstand gegaan.';

  @override
  String get causeConnectionLost =>
      'De verbinding met het andere apparaat is verbroken.';

  @override
  String get causeNoRoute =>
      'Het andere apparaat was niet bereikbaar, niet rechtstreeks en niet via de relayserver.';

  @override
  String get causeRelay =>
      'De relayserver was niet bereikbaar of is niet ingesteld, of de twee apparaten gebruiken niet dezelfde.';

  @override
  String get causeProtocol =>
      'Het andere apparaat stuurde iets wat deze versie niet begrijpt. TotalDrop op beide apparaten bijwerken kan helpen.';

  @override
  String get causeDiskFull => 'Er is niet genoeg vrije ruimte op dit apparaat.';

  @override
  String get causeNoPermission =>
      'TotalDrop mag een bestand of map die het nodig heeft niet lezen of schrijven.';

  @override
  String get causeNotFound =>
      'Een bestand of map is niet gevonden. Misschien is die verplaatst of verwijderd.';

  @override
  String get causeReadOnly =>
      'De map staat op een schijf waarop niet geschreven kan worden.';

  @override
  String get causeFileChanged =>
      'Een bestand veranderde terwijl het werd verstuurd. Stuur het opnieuw zodra het is opgeslagen.';

  @override
  String get technicalDetail =>
      'Technisch bericht in het Engels, om mee te sturen als je een probleem meldt:';

  @override
  String get settingsServer => 'Ontmoetingsserver';

  @override
  String get settingsServerHelp =>
      'Helpt twee apparaten met dezelfde code elkaar te vinden. Hij ziet nooit je bestanden of sleutels.';

  @override
  String get settingsServerReset => 'Standaard gebruiken';

  @override
  String get settingsServerInvalid => 'Moet beginnen met wss://';

  @override
  String get settingsSave => 'Opslaan';

  @override
  String get settingsAbout => 'Over';

  @override
  String get settingsAboutBody =>
      'TotalDrop is gratis en open source, gefinancierd met donaties. Licentie: GPL-3.0-or-later.';

  @override
  String get settingsPrivacy => 'Privacy';

  @override
  String get settingsPrivacyBody =>
      'De ontmoetingsserver, de relayserver en de STUN-server van Cloudflare zien je IP-adres, en het andere apparaat ook bij een rechtstreekse verbinding (tenzij de privacymodus aan staat). Geen van hen ziet bestandsnamen, inhoud of sleutels. Onze servers houden zelf geen logboeken bij, maar Cloudflare, dat ze draait, bewaart minstens 31 dagen een steekproef van de verzoeken met IP-adressen. Bestanden gaan waar mogelijk rechtstreeks tussen de apparaten, anders via de relayserver; in beide gevallen zijn ze end-to-end versleuteld.';

  @override
  String get privacyMode => 'Mijn adres verbergen voor het andere apparaat';

  @override
  String get privacyModeHint =>
      'Privacymodus: alles gaat via de relayserver, zodat het andere apparaat je IP-adres nooit te weten komt. Langzamer, en het andere apparaat moet dezelfde relayserver gebruiken (de standaardserver doet dat).';

  @override
  String get privacyModeConfirmTitle => 'Privacymodus aanzetten?';

  @override
  String get privacyModeConfirmBody =>
      'Overdrachten worden langzamer, omdat niets rechtstreeks tussen de apparaten gaat. De ontmoetingsserver en de relayserver zien je IP-adres nog steeds; je bestanden of sleutels zien ze nooit.';

  @override
  String get privacyModeTurnOn => 'Aanzetten';

  @override
  String settingsVersion(String version) {
    return 'Versie $version';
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
      'Deze vertaling wordt nagekeken. Help haar te verbeteren op GitHub.';

  @override
  String get settingsWordsEnglish =>
      'Codes en verificatiewoorden zijn in elke taal Engels, zodat twee apparaten in verschillende talen dezelfde woorden tonen.';

  @override
  String get sendDropHere => 'Zet bestanden hier neer';

  @override
  String get sendDropHint => 'Je kunt bestanden ook naar dit venster slepen.';

  @override
  String get keepAwakeReason => 'TotalDrop verstuurt of ontvangt bestanden';

  @override
  String get sendQrHint =>
      'Of scan deze code met de camera van het andere apparaat.';

  @override
  String get sendWaitingAccept =>
      'Controleer de woorden en wacht tot de ontvanger accepteert.';

  @override
  String get receiveFromImage => 'QR-code uit afbeelding lezen';

  @override
  String get receiveQrNotFound =>
      'Er staat geen TotalDrop-code in die afbeelding.';

  @override
  String get pickTitle => 'Kies bestanden om te versturen';

  @override
  String get pickImageTitle => 'Kies een afbeelding met een QR-code';

  @override
  String get openFolder => 'Map openen';

  @override
  String get back => 'Terug';

  @override
  String get codeSuggestions => 'Suggesties';

  @override
  String progressPercent(int percent) {
    final intl.NumberFormat percentNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String percentString = percentNumberFormat.format(percent);

    return '$percentString%';
  }

  @override
  String get editUndo => 'Ongedaan maken';

  @override
  String get editRedo => 'Opnieuw';

  @override
  String get editCut => 'Knippen';

  @override
  String get editCopy => 'Kopiëren';

  @override
  String get editPaste => 'Plakken';

  @override
  String get editDelete => 'Verwijderen';

  @override
  String get editSelectAll => 'Alles selecteren';

  @override
  String get transferNoticeChannel => 'Overdrachten';

  @override
  String get transferNoticeSending => 'Verzenden met TotalDrop';

  @override
  String get transferNoticeReceiving => 'Ontvangen met TotalDrop';

  @override
  String get transferNoticeBody => 'Gaat door terwijl je andere apps gebruikt.';

  @override
  String get shareBusy =>
      'Er loopt nog een overdracht. Wacht tot die klaar is of stop hem, en deel dan opnieuw.';

  @override
  String get linkBusy =>
      'Rond af of stop wat op het scherm staat en open de link dan opnieuw.';

  @override
  String shareSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other:
          '$count gedeelde items konden niet worden gelezen en zijn weggelaten.',
      one: 'Eén gedeeld item kon niet worden gelezen en is weggelaten.',
    );
    return '$_temp0';
  }

  @override
  String get desktopGenericName => 'Bestandsoverdracht';

  @override
  String get desktopComment =>
      'Stuur bestanden rechtstreeks naar een ander apparaat, end-to-end versleuteld';

  @override
  String get desktopKeywords =>
      'versturen;ontvangen;delen;overdragen;bestanden;';

  @override
  String get desktopSendWith => 'Versturen met TotalDrop';

  @override
  String get metainfoSummary =>
      'Stuur bestanden rechtstreeks naar een ander apparaat';

  @override
  String get metainfoAbout =>
      'TotalDrop stuurt bestanden en mappen van het ene apparaat naar het andere, end-to-end versleuteld. Kies de bestanden, deel een korte code of een QR-code, en het andere apparaat ontvangt ze. Geen account, geen e-mail, geen telefoonnummer.';

  @override
  String get metainfoVerified =>
      'Elk bestand wordt bij aankomst gecontroleerd; beschadigde bestanden worden weggegooid';

  @override
  String get metainfoWords =>
      'Vier verificatiewoorden laten zien dat er niemand tussen zit';

  @override
  String get metainfoTheme =>
      'Volgt het thema van je bureaublad: Plasma, Hyprland, Omarchy, GNOME';

  @override
  String get metainfoOnePackage =>
      'Gebruik één Linux-pakket tegelijk. Het Flatpak-pakket en het .pkg-, .deb- of .rpm-pakket delen één naam, dus terwijl het ene open is, haalt het starten van het andere het open venster naar voren in plaats van een tweede te openen.';

  @override
  String get otherPackageFlatpak =>
      'TotalDrop is al geopend vanuit de Flatpak, dus dat venster is naar voren gehaald. Gebruik één pakket tegelijk: sluit dat venster om dit te openen.';

  @override
  String get otherPackageSystem =>
      'TotalDrop is al geopend vanuit het .pkg-, .deb- of .rpm-pakket, dus dat venster is naar voren gehaald. Gebruik één pakket tegelijk: sluit dat venster om dit te openen.';

  @override
  String get sendFlatpakUnreadable =>
      'Sommige items kunnen niet vanuit de Flatpak worden gelezen. Kies ze met Bestanden toevoegen, of sluit dit venster en probeer het opnieuw.';

  @override
  String get sendText => 'Tekst versturen';

  @override
  String get sendTextHint => 'Typ of plak de tekst die je wilt versturen';

  @override
  String sendTextTooLong(String size) {
    return 'Een tekst mag hoogstens $size zijn. Verstuur een langere tekst als bestand.';
  }

  @override
  String get sendTextDone => 'De tekst is ongeschonden aangekomen.';

  @override
  String get sendClipboard => 'Klembord versturen';

  @override
  String get sendClipboardEmpty => 'Het klembord bevat geen tekst.';

  @override
  String get receiveOfferText => 'Inkomende tekst';

  @override
  String get receiveOfferTextNote =>
      'De tekst wordt hier getoond, niet opgeslagen.';

  @override
  String get receiveTextDone => 'Tekst ontvangen en gecontroleerd';

  @override
  String get receiveTextDeclined => 'Je hebt de tekst geweigerd.';

  @override
  String get receiveTextHidden =>
      'De tekst bevat verborgen tekens, getoond als U+…. Bij kopiëren krijg je de tekst precies zoals hij aankwam.';

  @override
  String get sendTextHidden =>
      'De tekst bevat verborgen tekens, zoals richtingstekens. Die worden meegestuurd.';

  @override
  String get sendClipboardKept =>
      'De al getypte tekst is bewaard; het klembord is niet gebruikt.';

  @override
  String get sendClipboardFilesKept =>
      'De al geselecteerde bestanden zijn bewaard; het klembord is niet gebruikt.';

  @override
  String get sendTextShortened =>
      'Alleen het begin van de tekst wordt getoond; de hele tekst wordt verzonden.';

  @override
  String get receiveTextShortened =>
      'Alleen het begin van de tekst wordt getoond. Tekst kopiëren kopieert alles.';

  @override
  String get copyText => 'Tekst kopiëren';

  @override
  String get textCopied => 'Tekst gekopieerd';

  @override
  String get errorTextDamaged =>
      'De tekst is niet ongeschonden aangekomen en wordt daarom niet getoond.';

  @override
  String get setupBackgroundTitle =>
      'Overdrachten op de achtergrond laten doorgaan';

  @override
  String get setupBackgroundBody =>
      'Zodat een overdracht doorgaat als je van app wisselt of het scherm vergrendelt, laat je TotalDrop zonder batterijbeperkingen werken. TotalDrop werkt alleen op de achtergrond zolang een overdracht loopt die jij hebt gestart.';

  @override
  String get setupBackgroundAllowed =>
      'De batterijoptimalisatie van Android staat uit voor TotalDrop.';

  @override
  String get setupBackgroundRestricted =>
      'De batterijoptimalisatie van Android staat aan voor TotalDrop: een overdracht kan stoppen als je van app wisselt.';

  @override
  String get setupBackgroundBattery => 'Batterij-instellingen openen';

  @override
  String get setupBackgroundBatteryHint =>
      'Open op de app-infopagina van TotalDrop Batterij en sta onbeperkt gebruik toe. De namen van deze instellingen verschillen per telefoon.';

  @override
  String setupBackgroundMaker(String maker) {
    return '$maker-telefoons hebben een eigen batterijbesparing';
  }

  @override
  String get setupBackgroundMakerBody =>
      'Open ook de batterijbesparing van TotalDrop en kies \'Geen beperkingen\'. Heeft de telefoon Autostart, zet het dan aan voor TotalDrop.';

  @override
  String get setupBackgroundMakerOpen =>
      'Batterijbesparing van TotalDrop openen';

  @override
  String get setupBackgroundAutostart => 'Autostart openen';

  @override
  String get setupBackgroundSkip => 'Niet nu';

  @override
  String get settingsBackground => 'Overdrachten op de achtergrond';

  @override
  String get settingsBackgroundOpen => 'Batterij-instellingen';

  @override
  String get receiveScanQr => 'QR-code scannen';

  @override
  String get receiveScanQrHint =>
      'Richt de camera op de QR-code op het scherm van de verzender.';

  @override
  String get receiveCameraDenied =>
      'Cameratoegang is niet toegestaan. U kunt de code nog steeds typen of plakken.';

  @override
  String get receiveCameraUnavailable =>
      'Er is geen camera beschikbaar op dit apparaat. Typ of plak in plaats daarvan de code.';

  @override
  String get receiveWith => 'Ontvangen met TotalDrop';

  @override
  String get shareText => 'Tekst delen';

  @override
  String get openLink => 'Link openen';

  @override
  String get openLinkTitle => 'Deze link openen?';

  @override
  String get openLinkBody =>
      'Het onderstaande adres wordt geopend in uw browser.';

  @override
  String get openLinkConfirm => 'Openen';

  @override
  String get openLinkFailed =>
      'Geen enkele app op dit apparaat kon de link openen.';

  @override
  String get settingsShortcut => 'Sneltoets';

  @override
  String get settingsShortcutBody =>
      'Open TotalDrop overal met de tekst van het klembord klaar om te versturen. Er wordt niets verstuurd totdat je een code aanmaakt.';

  @override
  String get settingsShortcutUnset => 'Niet ingesteld';

  @override
  String get settingsShortcutSet => 'Sneltoets instellen';

  @override
  String get settingsShortcutChange => 'Sneltoets wijzigen';

  @override
  String get settingsShortcutManual =>
      'Deze werkomgeving stelt hier geen programmasneltoetsen in. Koppel in de instellingen van je werkomgeving of vensterbeheerder een toets aan:';

  @override
  String get errorRelayLimitExceeded =>
      'Deze overdracht overschrijdt de groottelimiet van de gehoste relay. Schakel de privacymodus uit voor een directe overdracht of gebruik een zelfgehoste relay.';

  @override
  String get settingsLicenses => 'Open-sourcelicenties';
}
