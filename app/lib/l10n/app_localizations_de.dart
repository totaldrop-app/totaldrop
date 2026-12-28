// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for German (`de`).
class AppLocalizationsDe extends AppLocalizations {
  AppLocalizationsDe([String locale = 'de']) : super(locale);

  @override
  String get appTagline => 'Jede Datei, an jeden, überallhin.';

  @override
  String get homeSendTitle => 'Senden';

  @override
  String get homeSendBody => 'Dateien auswählen und einen kurzen Code teilen';

  @override
  String get homeReceiveTitle => 'Empfangen';

  @override
  String get homeReceiveBody => 'Code eingeben und Dateien speichern';

  @override
  String get homeFooter =>
      'Ende-zu-Ende-verschlüsselt. Kein Konto, keine E-Mail, keine Telefonnummer.';

  @override
  String get settings => 'Einstellungen';

  @override
  String get sendTitle => 'Dateien senden';

  @override
  String get sendAddFiles => 'Dateien hinzufügen';

  @override
  String get sendEmpty => 'Noch nichts ausgewählt';

  @override
  String get sendEmptyHint =>
      'Fügen Sie die Dateien hinzu, die Sie senden möchten. Der Empfänger erhält genau diese, sonst nichts.';

  @override
  String get sendStrongCode => 'Stärkerer Code';

  @override
  String get sendStrongCodeHint =>
      'Drei Wörter statt zwei: viel schwerer zu erraten';

  @override
  String get sendCreateCode => 'Code erstellen';

  @override
  String get sendCounting => 'Wird gezählt…';

  @override
  String get sendRemove => 'Entfernen';

  @override
  String get sendPreparing => 'Dateien werden vorbereitet…';

  @override
  String get sendAddFailed =>
      'Die Dateien konnten nicht hinzugefügt werden. Versuchen Sie es erneut. Wenn es wieder passiert, prüfen Sie, ob auf diesem Gerät genügend Speicherplatz frei ist, oder wählen Sie die Dateien an einem anderen Ort aus.';

  @override
  String get sendYourCode => 'Ihr Code';

  @override
  String get sendCodeHint =>
      'Öffnen Sie auf dem anderen Gerät TotalDrop, tippen Sie auf Empfangen und geben Sie diesen Code ein.';

  @override
  String get sendWaiting => 'Warten auf den Empfänger…';

  @override
  String get sendCopy => 'Kopieren';

  @override
  String get sendCopied => 'Code kopiert';

  @override
  String get sendShare => 'Teilen';

  @override
  String sendShareText(String code) {
    return 'Meine Dateien mit TotalDrop empfangen. Code: $code';
  }

  @override
  String get sendSending => 'Wird gesendet';

  @override
  String get sendDone => 'Gesendet und überprüft';

  @override
  String sendDoneBody(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Alle $countString Dateien sind unversehrt angekommen.',
      one: 'Die Datei ist unversehrt angekommen.',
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
          '$countString Dateien sind nicht unversehrt angekommen und wurden verworfen.',
      one: 'Eine Datei ist nicht unversehrt angekommen und wurde verworfen.',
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
      other: '$countString Elemente',
      one: '$countString Element',
    );
    return '$_temp0 · $size';
  }

  @override
  String get receiveTitle => 'Dateien empfangen';

  @override
  String get receiveCodeLabel => 'Code';

  @override
  String get receiveCodeHint => '7-harbor-rocket';

  @override
  String get receiveCodeHelp => 'Bitten Sie den Absender um den Code.';

  @override
  String get receiveCodeInvalid =>
      'Das sieht nicht wie ein Code aus. Er beginnt mit einer Zahl, danach folgen zwei oder drei Wörter.';

  @override
  String get receivePaste => 'Einfügen';

  @override
  String get receiveConnect => 'Verbinden';

  @override
  String get receiveConnecting => 'Sichere Verbindung wird hergestellt…';

  @override
  String get receiveOffer => 'Eingehende Dateien';

  @override
  String receiveOfferSummary(int files, String size) {
    final intl.NumberFormat filesNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String filesString = filesNumberFormat.format(files);

    String _temp0 = intl.Intl.pluralLogic(
      files,
      locale: localeName,
      other: '$filesString Dateien',
      one: '$filesString Datei',
    );
    return '$_temp0 · $size';
  }

  @override
  String receiveAndMore(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return 'und $countString weitere';
  }

  @override
  String receiveSaveTo(String folder) {
    return 'Gespeichert in $folder';
  }

  @override
  String get receiveAccept => 'Annehmen';

  @override
  String get receiveDecline => 'Ablehnen';

  @override
  String get receiveDeclined => 'Sie haben die Dateien abgelehnt.';

  @override
  String get receiveReceiving => 'Wird empfangen';

  @override
  String get receiveDone => 'Empfangen und überprüft';

  @override
  String get verificationTitle => 'Prüfwörter';

  @override
  String get verificationHint =>
      'Die andere Person sieht dieselben vier Wörter. Wenn sie abweichen, brechen Sie ab.';

  @override
  String get sameNetworkNote =>
      'Funktioniert über das Internet. Wenn die Geräte einander nicht direkt erreichen, läuft die verschlüsselte Übertragung über den Relay-Server, der sie nicht lesen kann.';

  @override
  String get done => 'Fertig';

  @override
  String get tryAgain => 'Erneut versuchen';

  @override
  String get cancel => 'Abbrechen';

  @override
  String get cancelTransferTitle => 'Übertragung beenden?';

  @override
  String get cancelTransferBody =>
      'Die Gegenseite erfährt, dass die Übertragung beendet wurde.';

  @override
  String get keepGoing => 'Fortsetzen';

  @override
  String get stop => 'Beenden';

  @override
  String get moreInfo => 'Details';

  @override
  String get errorWrongCode =>
      'Der Code stimmte nicht überein. Er wurde falsch eingegeben, oder jemand hat versucht, die Übertragung abzufangen. Es wurde nichts gesendet. Beginnen Sie neu mit einem neuen Code.';

  @override
  String get errorPeerLeft =>
      'Die Gegenseite hat die Verbindung getrennt, bevor die Übertragung abgeschlossen war.';

  @override
  String get errorDeclined => 'Der Empfänger hat die Dateien abgelehnt.';

  @override
  String get errorCancelled => 'Die Gegenseite hat die Übertragung beendet.';

  @override
  String get errorStopped => 'Auf diesem Gerät beendet.';

  @override
  String get errorInvalidCode => 'Dieser Code ist ungültig.';

  @override
  String get errorServer =>
      'Der TotalDrop-Server ist nicht erreichbar. Prüfen Sie Ihre Internetverbindung.';

  @override
  String get errorCodeNotInUse =>
      'Dieser Code ist nicht in Gebrauch: Er wurde falsch eingegeben, ist abgelaufen oder wurde schon verwendet. Bitten Sie den Absender um einen neuen.';

  @override
  String get errorCodeExpired =>
      'Der Code ist abgelaufen, bevor ihn jemand verwendet hat. Senden Sie erneut, um einen neuen Code zu erhalten.';

  @override
  String get errorBadServer =>
      'Die Serveradresse ist ungültig. Sie muss mit wss:// beginnen.';

  @override
  String get errorRateLimited =>
      'Zu viele Versuche kurz hintereinander; warten Sie einen Moment und versuchen Sie es erneut.';

  @override
  String get errorConnect =>
      'Keine Verbindung zum anderen Gerät möglich. Prüfen Sie, ob beide Geräte online sind, und versuchen Sie es erneut.';

  @override
  String get errorInvalidOffer =>
      'Das Angebot hat gegen eine Sicherheitsregel verstoßen und wurde deshalb abgelehnt.';

  @override
  String get errorStorage =>
      'Eine Datei konnte nicht gelesen oder gespeichert werden.';

  @override
  String get errorOther => 'Etwas ist schiefgelaufen.';

  @override
  String get causeTimedOut =>
      'Die Verbindung reagiert nicht mehr. Eines der Geräte hat vielleicht das Netzwerk verloren oder ist in den Ruhezustand gegangen.';

  @override
  String get causeConnectionLost =>
      'Die Verbindung zum anderen Gerät wurde getrennt.';

  @override
  String get causeNoRoute =>
      'Das andere Gerät war weder direkt noch über den Relay-Server erreichbar.';

  @override
  String get causeRelay =>
      'Der Relay-Server war nicht erreichbar oder ist nicht eingerichtet, oder die beiden Geräte nutzen nicht denselben.';

  @override
  String get causeProtocol =>
      'Das andere Gerät hat etwas gesendet, das diese Version nicht versteht. Ein Update von TotalDrop auf beiden Geräten kann helfen.';

  @override
  String get causeDiskFull =>
      'Auf diesem Gerät ist nicht genug Speicherplatz frei.';

  @override
  String get causeNoPermission =>
      'TotalDrop darf eine benötigte Datei oder einen Ordner nicht lesen oder schreiben.';

  @override
  String get causeNotFound =>
      'Eine Datei oder ein Ordner wurde nicht gefunden. Vielleicht wurde sie verschoben oder gelöscht.';

  @override
  String get causeReadOnly =>
      'Der Ordner liegt auf einem Datenträger, auf den nicht geschrieben werden kann.';

  @override
  String get causeFileChanged =>
      'Eine Datei hat sich während des Sendens geändert. Senden Sie sie erneut, sobald sie gespeichert ist.';

  @override
  String get technicalDetail =>
      'Technische Meldung auf Englisch, zum Beifügen, wenn Sie ein Problem melden:';

  @override
  String get settingsServer => 'Vermittlungsserver';

  @override
  String get settingsServerHelp =>
      'Hilft zwei Geräten mit demselben Code, einander zu finden. Er sieht nie Ihre Dateien oder Schlüssel.';

  @override
  String get settingsServerReset => 'Standard verwenden';

  @override
  String get settingsServerInvalid => 'Muss mit wss:// beginnen';

  @override
  String get settingsSave => 'Speichern';

  @override
  String get settingsAbout => 'Über';

  @override
  String get settingsAboutBody =>
      'TotalDrop ist kostenlos und quelloffen und wird durch Spenden finanziert. Lizenz: GPL-3.0-or-later.';

  @override
  String get settingsPrivacy => 'Datenschutz';

  @override
  String get settingsPrivacyBody =>
      'Der Vermittlungsserver, der Relay-Server und der STUN-Server von Cloudflare sehen Ihre IP-Adresse, bei einer direkten Verbindung auch das andere Gerät (außer im Privatsphäre-Modus). Keiner von ihnen sieht Dateinamen, Inhalte oder Schlüssel. Unsere Server speichern selbst keine Protokolle, aber Cloudflare, das sie betreibt, speichert mindestens 31 Tage lang eine Stichprobe der Anfragen mit IP-Adressen. Dateien gehen nach Möglichkeit direkt zwischen den Geräten, sonst über den Relay-Server; in beiden Fällen sind sie Ende-zu-Ende-verschlüsselt.';

  @override
  String get privacyMode => 'Meine Adresse vor dem anderen Gerät verbergen';

  @override
  String get privacyModeHint =>
      'Privatsphäre-Modus: Alles läuft über den Relay-Server, sodass das andere Gerät Ihre IP-Adresse nie erfährt. Langsamer, und das andere Gerät muss denselben Relay-Server verwenden (beim Standardserver ist das so).';

  @override
  String get privacyModeConfirmTitle => 'Privatsphäre-Modus aktivieren?';

  @override
  String get privacyModeConfirmBody =>
      'Übertragungen werden langsamer, weil nichts direkt zwischen den Geräten läuft. Der Vermittlungsserver und der Relay-Server sehen weiterhin Ihre IP-Adresse, aber nie Ihre Dateien oder Schlüssel.';

  @override
  String get privacyModeTurnOn => 'Aktivieren';

  @override
  String settingsVersion(String version) {
    return 'Version $version';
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
      'Diese Übersetzung wird noch geprüft. Helfen Sie auf GitHub, sie zu verbessern.';

  @override
  String get settingsWordsEnglish =>
      'Codes und Prüfwörter sind in jeder Sprache auf Englisch, damit zwei Geräte mit unterschiedlicher Sprache dieselben Wörter anzeigen.';

  @override
  String get sendDropHere => 'Dateien hier ablegen';

  @override
  String get sendDropHint =>
      'Sie können Dateien auch auf dieses Fenster ziehen.';

  @override
  String get keepAwakeReason => 'TotalDrop sendet oder empfängt Dateien';

  @override
  String get sendQrHint =>
      'Oder scannen Sie diesen Code mit der Kamera des anderen Geräts.';

  @override
  String get sendWaitingAccept =>
      'Prüfen Sie die Wörter und warten Sie, bis der Empfänger annimmt.';

  @override
  String get receiveFromImage => 'QR-Code aus Bild lesen';

  @override
  String get receiveQrNotFound => 'In diesem Bild ist kein TotalDrop-Code.';

  @override
  String get pickTitle => 'Dateien zum Senden auswählen';

  @override
  String get pickImageTitle => 'Bild mit QR-Code auswählen';

  @override
  String get openFolder => 'Ordner öffnen';

  @override
  String get back => 'Zurück';

  @override
  String get codeSuggestions => 'Vorschläge';

  @override
  String progressPercent(int percent) {
    final intl.NumberFormat percentNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String percentString = percentNumberFormat.format(percent);

    return '$percentString %';
  }

  @override
  String get editUndo => 'Rückgängig';

  @override
  String get editRedo => 'Wiederherstellen';

  @override
  String get editCut => 'Ausschneiden';

  @override
  String get editCopy => 'Kopieren';

  @override
  String get editPaste => 'Einfügen';

  @override
  String get editDelete => 'Löschen';

  @override
  String get editSelectAll => 'Alles auswählen';

  @override
  String get transferNoticeChannel => 'Übertragungen';

  @override
  String get transferNoticeSending => 'Senden mit TotalDrop';

  @override
  String get transferNoticeReceiving => 'Empfangen mit TotalDrop';

  @override
  String get transferNoticeBody =>
      'Läuft weiter, während Sie andere Apps verwenden.';

  @override
  String get shareBusy =>
      'Eine Übertragung läuft noch. Warte, bis sie fertig ist, oder stoppe sie, und teile dann erneut.';

  @override
  String get linkBusy =>
      'Schließe ab oder stoppe, was auf dem Bildschirm ist, und öffne dann den Link erneut.';

  @override
  String shareSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other:
          '$count geteilte Elemente konnten nicht gelesen werden und wurden ausgelassen.',
      one: 'Ein geteiltes Element konnte nicht gelesen werden und wurde ausgelassen.',
    );
    return '$_temp0';
  }

  @override
  String get desktopGenericName => 'Dateiübertragung';

  @override
  String get desktopComment =>
      'Dateien direkt an ein anderes Gerät senden, Ende-zu-Ende-verschlüsselt';

  @override
  String get desktopKeywords => 'senden;empfangen;teilen;übertragen;Dateien;';

  @override
  String get desktopSendWith => 'Mit TotalDrop senden';

  @override
  String get metainfoSummary => 'Dateien direkt an ein anderes Gerät senden';

  @override
  String get metainfoAbout =>
      'TotalDrop sendet Dateien und Ordner von einem Gerät zum anderen, Ende-zu-Ende-verschlüsselt. Wählen Sie die Dateien aus, teilen Sie einen kurzen Code oder einen QR-Code, und das andere Gerät empfängt sie. Kein Konto, keine E-Mail, keine Telefonnummer.';

  @override
  String get metainfoVerified =>
      'Jede Datei wird bei der Ankunft geprüft; beschädigte Dateien werden verworfen';

  @override
  String get metainfoWords =>
      'Vier Prüfwörter zeigen, dass niemand dazwischen sitzt';

  @override
  String get metainfoTheme =>
      'Folgt dem Design Ihres Desktops: Plasma, Hyprland, Omarchy, GNOME';

  @override
  String get metainfoOnePackage =>
      'Verwenden Sie unter Linux jeweils nur ein Paket. Das Flatpak und das .pkg-, .deb- oder .rpm-Paket teilen sich einen Namen: Ist eines geöffnet, holt der Start des anderen das offene Fenster nach vorn, statt ein zweites zu öffnen.';

  @override
  String get otherPackageFlatpak =>
      'TotalDrop ist bereits aus dem Flatpak geöffnet, daher wurde das geöffnete Fenster nach vorn geholt. Verwenden Sie jeweils nur ein Paket: Beenden Sie das geöffnete Fenster, um dieses Paket zu öffnen.';

  @override
  String get otherPackageSystem =>
      'TotalDrop ist bereits aus dem .pkg-, .deb- oder .rpm-Paket geöffnet, daher wurde das geöffnete Fenster nach vorn geholt. Verwenden Sie jeweils nur ein Paket: Beenden Sie das geöffnete Fenster, um dieses Paket zu öffnen.';

  @override
  String get sendFlatpakUnreadable =>
      'Einige Elemente können aus dem Flatpak nicht gelesen werden. Wählen Sie sie über Dateien hinzufügen aus, oder schließen Sie dieses Fenster und versuchen Sie es erneut.';

  @override
  String get sendText => 'Text senden';

  @override
  String get sendTextHint => 'Text zum Senden eingeben oder einfügen';

  @override
  String sendTextTooLong(String size) {
    return 'Ein Text darf höchstens $size groß sein. Senden Sie längere Texte als Datei.';
  }

  @override
  String get sendTextDone => 'Der Text ist unversehrt angekommen.';

  @override
  String get sendClipboard => 'Zwischenablage senden';

  @override
  String get sendClipboardEmpty => 'Die Zwischenablage enthält keinen Text.';

  @override
  String get receiveOfferText => 'Eingehender Text';

  @override
  String get receiveOfferTextNote =>
      'Der Text wird hier angezeigt, nicht gespeichert.';

  @override
  String get receiveTextDone => 'Text empfangen und überprüft';

  @override
  String get receiveTextDeclined => 'Sie haben den Text abgelehnt.';

  @override
  String get receiveTextHidden =>
      'Der Text enthält versteckte Zeichen, angezeigt als U+…. Beim Kopieren erhalten Sie den Text genau so, wie er ankam.';

  @override
  String get sendTextHidden =>
      'Der Text enthält versteckte Zeichen, etwa Richtungszeichen. Sie werden mitgesendet.';

  @override
  String get sendClipboardKept =>
      'Der bereits eingegebene Text bleibt erhalten; die Zwischenablage wurde nicht verwendet.';

  @override
  String get sendClipboardFilesKept =>
      'Die bereits ausgewählten Dateien bleiben erhalten; die Zwischenablage wurde nicht verwendet.';

  @override
  String get sendTextShortened =>
      'Nur der Anfang des Textes wird angezeigt; gesendet wird der ganze Text.';

  @override
  String get receiveTextShortened =>
      'Nur der Anfang des Textes wird angezeigt. Text kopieren kopiert den ganzen Text.';

  @override
  String get copyText => 'Text kopieren';

  @override
  String get textCopied => 'Text kopiert';

  @override
  String get errorTextDamaged =>
      'Der Text ist nicht unversehrt angekommen und wird deshalb nicht angezeigt.';

  @override
  String get setupBackgroundTitle => 'Übertragungen im Hintergrund fortsetzen';

  @override
  String get setupBackgroundBody =>
      'Damit eine Übertragung weiterläuft, wenn Sie die App wechseln oder den Bildschirm sperren, erlauben Sie TotalDrop, ohne Akkubeschränkungen zu laufen. TotalDrop arbeitet im Hintergrund nur, solange eine von Ihnen gestartete Übertragung läuft.';

  @override
  String get setupBackgroundAllowed =>
      'Die Akkuoptimierung von Android ist für TotalDrop aus.';

  @override
  String get setupBackgroundRestricted =>
      'Die Akkuoptimierung von Android ist für TotalDrop an: Eine Übertragung kann anhalten, wenn Sie die App wechseln.';

  @override
  String get setupBackgroundBattery => 'Akkueinstellungen öffnen';

  @override
  String get setupBackgroundBatteryHint =>
      'Öffnen Sie in den App-Infos von TotalDrop „Akku“ und erlauben Sie die uneingeschränkte Nutzung. Die Namen dieser Einstellungen sind je nach Telefon verschieden.';

  @override
  String setupBackgroundMaker(String maker) {
    return '$maker-Telefone haben einen eigenen Energiesparmodus';
  }

  @override
  String get setupBackgroundMakerBody =>
      'Öffnen Sie auch den Energiesparmodus für TotalDrop und wählen Sie „Keine Einschränkungen“. Hat das Telefon Autostart, schalten Sie es für TotalDrop ein.';

  @override
  String get setupBackgroundMakerOpen =>
      'Energiesparmodus von TotalDrop öffnen';

  @override
  String get setupBackgroundAutostart => 'Autostart öffnen';

  @override
  String get setupBackgroundSkip => 'Nicht jetzt';

  @override
  String get settingsBackground => 'Übertragungen im Hintergrund';

  @override
  String get settingsBackgroundOpen => 'Akkueinstellungen';

  @override
  String get receiveScanQr => 'QR-Code scannen';

  @override
  String get receiveScanQrHint =>
      'Richten Sie die Kamera auf den QR-Code auf dem Bildschirm des Senders.';

  @override
  String get receiveCameraDenied =>
      'Der Kamerazugriff wurde nicht erlaubt. Sie können den Code weiterhin eingeben oder einfügen.';

  @override
  String get receiveCameraUnavailable =>
      'Auf diesem Gerät ist keine Kamera verfügbar. Geben Sie den Code ein oder fügen Sie ihn ein.';

  @override
  String get receiveWith => 'Mit TotalDrop empfangen';

  @override
  String get shareText => 'Text teilen';

  @override
  String get openLink => 'Link öffnen';

  @override
  String get openLinkTitle => 'Diesen Link öffnen?';

  @override
  String get openLinkBody =>
      'Die Adresse unten wird in Ihrem Browser geöffnet.';

  @override
  String get openLinkConfirm => 'Öffnen';

  @override
  String get openLinkFailed =>
      'Keine App auf diesem Gerät konnte den Link öffnen.';

  @override
  String get settingsShortcut => 'Tastenkürzel';

  @override
  String get settingsShortcutBody =>
      'TotalDrop von überall mit dem Text aus der Zwischenablage versandbereit öffnen. Nichts wird gesendet, bevor Sie einen Code erstellen.';

  @override
  String get settingsShortcutUnset => 'Nicht festgelegt';

  @override
  String get settingsShortcutSet => 'Tastenkürzel festlegen';

  @override
  String get settingsShortcutChange => 'Tastenkürzel ändern';

  @override
  String get settingsShortcutManual =>
      'Diese Arbeitsumgebung richtet App-Tastenkürzel nicht von hier aus ein. Weisen Sie in den Einstellungen Ihrer Arbeitsumgebung oder Ihres Fenstermanagers diesem Befehl eine Taste zu:';

  @override
  String get errorRelayLimitExceeded =>
      'Diese Übertragung überschreitet das Größenlimit des gehosteten Relays. Deaktiviere den Datenschutzmodus für eine direkte Übertragung oder verwende ein selbst gehostetes Relay.';

  @override
  String get settingsLicenses => 'Open-Source-Lizenzen';
}
