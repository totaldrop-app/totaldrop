// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Modern Greek (`el`).
class AppLocalizationsEl extends AppLocalizations {
  AppLocalizationsEl([String locale = 'el']) : super(locale);

  @override
  String get appTagline => 'Οποιοδήποτε αρχείο, σε οποιονδήποτε, οπουδήποτε.';

  @override
  String get homeSendTitle => 'Αποστολή';

  @override
  String get homeSendBody =>
      'Επιλέξτε αρχεία και μοιραστείτε έναν σύντομο κωδικό';

  @override
  String get homeReceiveTitle => 'Λήψη';

  @override
  String get homeReceiveBody =>
      'Εισαγάγετε έναν κωδικό και αποθηκεύστε τα αρχεία';

  @override
  String get homeFooter =>
      'Κρυπτογράφηση από άκρο σε άκρο. Χωρίς λογαριασμό, email ή αριθμό τηλεφώνου.';

  @override
  String get settings => 'Ρυθμίσεις';

  @override
  String get sendTitle => 'Αποστολή αρχείων';

  @override
  String get sendAddFiles => 'Προσθήκη αρχείων';

  @override
  String get sendEmpty => 'Δεν έχει επιλεγεί τίποτα ακόμη';

  @override
  String get sendEmptyHint =>
      'Προσθέστε τα αρχεία που θέλετε να στείλετε. Ο παραλήπτης λαμβάνει ακριβώς αυτά, τίποτε άλλο.';

  @override
  String get sendStrongCode => 'Ισχυρότερος κωδικός';

  @override
  String get sendStrongCodeHint =>
      'Τρεις λέξεις αντί για δύο: πολύ πιο δύσκολο να μαντευτεί';

  @override
  String get sendCreateCode => 'Δημιουργία κωδικού';

  @override
  String get sendCounting => 'Υπολογισμός…';

  @override
  String get sendRemove => 'Αφαίρεση';

  @override
  String get sendPreparing => 'Προετοιμασία αρχείων…';

  @override
  String get sendAddFailed =>
      'Δεν ήταν δυνατή η προσθήκη των αρχείων. Δοκιμάστε ξανά. Αν συμβεί πάλι, ελέγξτε ότι υπάρχει αρκετός ελεύθερος χώρος σε αυτή τη συσκευή ή επιλέξτε τα αρχεία από άλλη τοποθεσία.';

  @override
  String get sendYourCode => 'Ο κωδικός σας';

  @override
  String get sendCodeHint =>
      'Στην άλλη συσκευή, ανοίξτε το TotalDrop, πατήστε Λήψη και εισαγάγετε αυτόν τον κωδικό.';

  @override
  String get sendWaiting => 'Αναμονή για τον παραλήπτη…';

  @override
  String get sendCopy => 'Αντιγραφή';

  @override
  String get sendCopied => 'Ο κωδικός αντιγράφηκε';

  @override
  String get sendShare => 'Κοινοποίηση';

  @override
  String sendShareText(String code) {
    return 'Πάρε τα αρχεία μου με το TotalDrop. Κωδικός: $code';
  }

  @override
  String get sendSending => 'Αποστολή';

  @override
  String get sendDone => 'Στάλθηκε και επαληθεύτηκε';

  @override
  String sendDoneBody(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Και τα $countString αρχεία έφτασαν ακέραια.',
      one: 'Το αρχείο έφτασε ακέραιο.',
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
      other: '$countString αρχεία δεν έφτασαν ακέραια και απορρίφθηκαν.',
      one: 'Ένα αρχείο δεν έφτασε ακέραιο και απορρίφθηκε.',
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
      other: '$countString στοιχεία',
      one: '$countString στοιχείο',
    );
    return '$_temp0 · $size';
  }

  @override
  String get receiveTitle => 'Λήψη αρχείων';

  @override
  String get receiveCodeLabel => 'Κωδικός';

  @override
  String get receiveCodeHint => '7-harbor-rocket';

  @override
  String get receiveCodeHelp => 'Ζητήστε τον κωδικό από τον αποστολέα.';

  @override
  String get receiveCodeInvalid =>
      'Αυτό δεν μοιάζει με κωδικό. Ξεκινά με έναν αριθμό και ακολουθούν δύο ή τρεις λέξεις.';

  @override
  String get receivePaste => 'Επικόλληση';

  @override
  String get receiveConnect => 'Σύνδεση';

  @override
  String get receiveConnecting => 'Ασφαλής σύνδεση…';

  @override
  String get receiveOffer => 'Εισερχόμενα αρχεία';

  @override
  String receiveOfferSummary(int files, String size) {
    final intl.NumberFormat filesNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String filesString = filesNumberFormat.format(files);

    String _temp0 = intl.Intl.pluralLogic(
      files,
      locale: localeName,
      other: '$filesString αρχεία',
      one: '$filesString αρχείο',
    );
    return '$_temp0 · $size';
  }

  @override
  String receiveAndMore(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return 'και $countString ακόμη';
  }

  @override
  String receiveSaveTo(String folder) {
    return 'Αποθήκευση σε $folder';
  }

  @override
  String get receiveAccept => 'Αποδοχή';

  @override
  String get receiveDecline => 'Απόρριψη';

  @override
  String get receiveDeclined => 'Απορρίψατε τα αρχεία.';

  @override
  String get receiveReceiving => 'Λήψη';

  @override
  String get receiveDone => 'Λήφθηκε και επαληθεύτηκε';

  @override
  String get verificationTitle => 'Λέξεις επαλήθευσης';

  @override
  String get verificationHint =>
      'Ο άλλος βλέπει τις ίδιες τέσσερις λέξεις. Αν διαφέρουν, σταματήστε.';

  @override
  String get sameNetworkNote =>
      'Λειτουργεί μέσω διαδικτύου. Όταν οι συσκευές δεν μπορούν να συνδεθούν απευθείας, η κρυπτογραφημένη μεταφορά περνά από τον διακομιστή αναμετάδοσης, που δεν μπορεί να τη διαβάσει.';

  @override
  String get done => 'Τέλος';

  @override
  String get tryAgain => 'Δοκιμή ξανά';

  @override
  String get cancel => 'Ακύρωση';

  @override
  String get cancelTransferTitle => 'Διακοπή της μεταφοράς;';

  @override
  String get cancelTransferBody =>
      'Η άλλη πλευρά θα ενημερωθεί ότι η μεταφορά διακόπηκε.';

  @override
  String get keepGoing => 'Συνέχεια';

  @override
  String get stop => 'Διακοπή';

  @override
  String get moreInfo => 'Λεπτομέρειες';

  @override
  String get errorWrongCode =>
      'Ο κωδικός δεν ταίριαξε. Πληκτρολογήθηκε λάθος ή κάποιος προσπάθησε να υποκλέψει τη μεταφορά. Δεν στάλθηκε τίποτα. Ξεκινήστε ξανά με νέο κωδικό.';

  @override
  String get errorPeerLeft =>
      'Η άλλη πλευρά αποχώρησε πριν ολοκληρωθεί η μεταφορά.';

  @override
  String get errorDeclined => 'Ο παραλήπτης απέρριψε τα αρχεία.';

  @override
  String get errorCancelled => 'Η άλλη πλευρά διέκοψε τη μεταφορά.';

  @override
  String get errorStopped => 'Διακόπηκε σε αυτή τη συσκευή.';

  @override
  String get errorInvalidCode => 'Ο κωδικός δεν είναι έγκυρος.';

  @override
  String get errorServer =>
      'Δεν ήταν δυνατή η σύνδεση με τον διακομιστή του TotalDrop. Ελέγξτε τη σύνδεσή σας στο διαδίκτυο.';

  @override
  String get errorCodeNotInUse =>
      'Ο κωδικός δεν χρησιμοποιείται: πληκτρολογήθηκε λάθος, έληξε ή έχει ήδη χρησιμοποιηθεί. Ζητήστε νέο από τον αποστολέα.';

  @override
  String get errorCodeExpired =>
      'Ο κωδικός έληξε πριν τον χρησιμοποιήσει κάποιος. Στείλτε ξανά για να πάρετε νέο κωδικό.';

  @override
  String get errorBadServer =>
      'Η διεύθυνση του διακομιστή δεν είναι έγκυρη. Πρέπει να ξεκινά με wss://.';

  @override
  String get errorRateLimited =>
      'Πάρα πολλές προσπάθειες σε σύντομο χρόνο· περιμένετε λίγο και δοκιμάστε ξανά.';

  @override
  String get errorConnect =>
      'Δεν ήταν δυνατή η σύνδεση με την άλλη συσκευή. Βεβαιωθείτε ότι και οι δύο συσκευές είναι συνδεδεμένες και δοκιμάστε ξανά.';

  @override
  String get errorInvalidOffer =>
      'Η προσφορά παραβίασε έναν κανόνα ασφαλείας και απορρίφθηκε.';

  @override
  String get errorStorage =>
      'Δεν ήταν δυνατή η ανάγνωση ή η αποθήκευση ενός αρχείου.';

  @override
  String get errorOther => 'Κάτι πήγε στραβά.';

  @override
  String get causeTimedOut =>
      'Η σύνδεση σταμάτησε να αποκρίνεται. Μία από τις συσκευές ίσως έχασε το δίκτυο ή μπήκε σε αναστολή.';

  @override
  String get causeConnectionLost => 'Η σύνδεση με την άλλη συσκευή διακόπηκε.';

  @override
  String get causeNoRoute =>
      'Η άλλη συσκευή δεν ήταν προσβάσιμη ούτε απευθείας ούτε μέσω του διακομιστή αναμετάδοσης.';

  @override
  String get causeRelay =>
      'Ο διακομιστής αναμετάδοσης δεν ήταν προσβάσιμος ή δεν έχει ρυθμιστεί, ή οι δύο συσκευές δεν χρησιμοποιούν τον ίδιο.';

  @override
  String get causeProtocol =>
      'Η άλλη συσκευή έστειλε κάτι που αυτή η έκδοση δεν καταλαβαίνει. Μπορεί να βοηθήσει η ενημέρωση του TotalDrop και στις δύο συσκευές.';

  @override
  String get causeDiskFull =>
      'Δεν υπάρχει αρκετός ελεύθερος χώρος σε αυτή τη συσκευή.';

  @override
  String get causeNoPermission =>
      'Το TotalDrop δεν έχει άδεια να διαβάσει ή να γράψει ένα αρχείο ή φάκελο που χρειάζεται.';

  @override
  String get causeNotFound =>
      'Ένα αρχείο ή φάκελος δεν βρέθηκε. Ίσως μετακινήθηκε ή διαγράφηκε.';

  @override
  String get causeReadOnly =>
      'Ο φάκελος βρίσκεται σε δίσκο όπου δεν μπορεί να γίνει εγγραφή.';

  @override
  String get causeFileChanged =>
      'Ένα αρχείο άλλαξε ενώ στελνόταν. Στείλτε το ξανά αφού αποθηκευτεί.';

  @override
  String get technicalDetail =>
      'Τεχνικό μήνυμα στα αγγλικά, για να το επισυνάψετε όταν αναφέρετε ένα πρόβλημα:';

  @override
  String get settingsServer => 'Διακομιστής συνάντησης';

  @override
  String get settingsServerHelp =>
      'Βοηθά δύο συσκευές με τον ίδιο κωδικό να βρουν η μία την άλλη. Δεν βλέπει ποτέ τα αρχεία ή τα κλειδιά σας.';

  @override
  String get settingsServerReset => 'Χρήση προεπιλογής';

  @override
  String get settingsServerInvalid => 'Πρέπει να ξεκινά με wss://';

  @override
  String get settingsSave => 'Αποθήκευση';

  @override
  String get settingsAbout => 'Πληροφορίες';

  @override
  String get settingsAboutBody =>
      'Το TotalDrop είναι δωρεάν και ανοιχτού κώδικα, με χρηματοδότηση από δωρεές. Άδεια: GPL-3.0-or-later.';

  @override
  String get settingsPrivacy => 'Απόρρητο';

  @override
  String get settingsPrivacyBody =>
      'Ο διακομιστής συνάντησης, ο διακομιστής αναμετάδοσης και ο διακομιστής STUN της Cloudflare βλέπουν τη διεύθυνση IP σας, όπως και η άλλη συσκευή όταν συνδέεστε απευθείας (εκτός αν η λειτουργία απορρήτου είναι ενεργή). Κανένας τους δεν βλέπει ονόματα αρχείων, περιεχόμενο ή κλειδιά. Οι διακομιστές μας δεν κρατούν δικά τους αρχεία καταγραφής, αλλά η Cloudflare, που τους λειτουργεί, κρατά ένα δείγμα των αιτημάτων με διευθύνσεις IP για τουλάχιστον 31 ημέρες. Τα αρχεία πηγαίνουν απευθείας μεταξύ των συσκευών όταν είναι δυνατό, αλλιώς μέσω του διακομιστή αναμετάδοσης· σε κάθε περίπτωση είναι κρυπτογραφημένα από άκρο σε άκρο.';

  @override
  String get privacyMode => 'Απόκρυψη της διεύθυνσής μου από την άλλη συσκευή';

  @override
  String get privacyModeHint =>
      'Λειτουργία απορρήτου: όλα περνούν από τον διακομιστή αναμετάδοσης, ώστε η άλλη συσκευή να μη μάθει ποτέ τη διεύθυνση IP σας. Πιο αργό, και η άλλη συσκευή πρέπει να χρησιμοποιεί τον ίδιο διακομιστή αναμετάδοσης (ο προεπιλεγμένος το κάνει).';

  @override
  String get privacyModeConfirmTitle => 'Ενεργοποίηση λειτουργίας απορρήτου;';

  @override
  String get privacyModeConfirmBody =>
      'Οι μεταφορές θα είναι πιο αργές, γιατί τίποτα δεν πηγαίνει απευθείας μεταξύ των συσκευών. Ο διακομιστής συνάντησης και ο διακομιστής αναμετάδοσης εξακολουθούν να βλέπουν τη διεύθυνση IP σας· δεν βλέπουν ποτέ τα αρχεία ή τα κλειδιά σας.';

  @override
  String get privacyModeTurnOn => 'Ενεργοποίηση';

  @override
  String settingsVersion(String version) {
    return 'Έκδοση $version';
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
      'Αυτή η μετάφραση βρίσκεται υπό έλεγχο. Βοηθήστε να βελτιωθεί στο GitHub.';

  @override
  String get settingsWordsEnglish =>
      'Οι κωδικοί και οι λέξεις επαλήθευσης είναι πάντα στα αγγλικά, ώστε δύο συσκευές σε διαφορετικές γλώσσες να δείχνουν τις ίδιες λέξεις.';

  @override
  String get sendDropHere => 'Αφήστε αρχεία εδώ';

  @override
  String get sendDropHint =>
      'Μπορείτε επίσης να σύρετε αρχεία σε αυτό το παράθυρο.';

  @override
  String get keepAwakeReason => 'Το TotalDrop στέλνει ή λαμβάνει αρχεία';

  @override
  String get sendQrHint =>
      'Ή σαρώστε αυτόν τον κωδικό με την κάμερα της άλλης συσκευής.';

  @override
  String get sendWaitingAccept =>
      'Ελέγξτε τις λέξεις και περιμένετε να αποδεχτεί ο παραλήπτης.';

  @override
  String get receiveFromImage => 'Ανάγνωση QR από εικόνα';

  @override
  String get receiveQrNotFound =>
      'Δεν υπάρχει κωδικός TotalDrop σε αυτή την εικόνα.';

  @override
  String get pickTitle => 'Επιλέξτε αρχεία για αποστολή';

  @override
  String get pickImageTitle => 'Επιλέξτε εικόνα με κωδικό QR';

  @override
  String get openFolder => 'Άνοιγμα φακέλου';

  @override
  String get back => 'Πίσω';

  @override
  String get codeSuggestions => 'Προτάσεις';

  @override
  String progressPercent(int percent) {
    final intl.NumberFormat percentNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String percentString = percentNumberFormat.format(percent);

    return '$percentString%';
  }

  @override
  String get editUndo => 'Αναίρεση';

  @override
  String get editRedo => 'Επανάληψη';

  @override
  String get editCut => 'Αποκοπή';

  @override
  String get editCopy => 'Αντιγραφή';

  @override
  String get editPaste => 'Επικόλληση';

  @override
  String get editDelete => 'Διαγραφή';

  @override
  String get editSelectAll => 'Επιλογή όλων';

  @override
  String get transferNoticeChannel => 'Μεταφορές';

  @override
  String get transferNoticeSending => 'Αποστολή με το TotalDrop';

  @override
  String get transferNoticeReceiving => 'Λήψη με το TotalDrop';

  @override
  String get transferNoticeBody =>
      'Συνεχίζεται ενώ χρησιμοποιείτε άλλες εφαρμογές.';

  @override
  String get shareBusy =>
      'Μια μεταφορά είναι ακόμη σε εξέλιξη. Περιμένετε να τελειώσει ή σταματήστε την και μοιραστείτε ξανά.';

  @override
  String get linkBusy =>
      'Ολοκληρώστε ή σταματήστε ό,τι είναι στην οθόνη και ανοίξτε ξανά τον σύνδεσμο.';

  @override
  String shareSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other:
          '$count κοινόχρηστα στοιχεία δεν ήταν δυνατό να διαβαστούν και παραλείφθηκαν.',
      one: 'Ένα κοινόχρηστο στοιχείο δεν ήταν δυνατό να διαβαστεί και παραλείφθηκε.',
    );
    return '$_temp0';
  }

  @override
  String get desktopGenericName => 'Μεταφορά αρχείων';

  @override
  String get desktopComment =>
      'Στείλτε αρχεία απευθείας σε άλλη συσκευή, με κρυπτογράφηση από άκρο σε άκρο';

  @override
  String get desktopKeywords => 'αποστολή;λήψη;κοινή χρήση;μεταφορά;αρχεία;';

  @override
  String get desktopSendWith => 'Αποστολή με το TotalDrop';

  @override
  String get metainfoSummary => 'Στείλτε αρχεία απευθείας σε άλλη συσκευή';

  @override
  String get metainfoAbout =>
      'Το TotalDrop στέλνει αρχεία και φακέλους από μια συσκευή σε άλλη, με κρυπτογράφηση από άκρο σε άκρο. Επιλέξτε τα αρχεία, μοιραστείτε έναν σύντομο κωδικό ή έναν κωδικό QR, και η άλλη συσκευή τα λαμβάνει. Χωρίς λογαριασμό, email ή αριθμό τηλεφώνου.';

  @override
  String get metainfoVerified =>
      'Κάθε αρχείο επαληθεύεται όταν φτάνει· τα κατεστραμμένα αρχεία απορρίπτονται';

  @override
  String get metainfoWords =>
      'Τέσσερις λέξεις επαλήθευσης δείχνουν ότι δεν μπήκε κανείς στη μέση';

  @override
  String get metainfoTheme =>
      'Ακολουθεί το θέμα της επιφάνειας εργασίας σας: Plasma, Hyprland, Omarchy, GNOME';

  @override
  String get metainfoOnePackage =>
      'Χρησιμοποιείτε ένα πακέτο Linux τη φορά. Το Flatpak και το πακέτο .pkg, .deb ή .rpm μοιράζονται ένα όνομα, οπότε όσο το ένα είναι ανοιχτό, η εκκίνηση του άλλου φέρνει μπροστά το ανοιχτό παράθυρο αντί να ανοίξει δεύτερο.';

  @override
  String get otherPackageFlatpak =>
      'Το TotalDrop είναι ήδη ανοιχτό από το Flatpak, οπότε εκείνο το παράθυρο ήρθε μπροστά. Χρησιμοποιείτε ένα πακέτο τη φορά: κλείστε εκείνο το παράθυρο για να ανοίξετε αυτό.';

  @override
  String get otherPackageSystem =>
      'Το TotalDrop είναι ήδη ανοιχτό από το πακέτο .pkg, .deb ή .rpm, οπότε εκείνο το παράθυρο ήρθε μπροστά. Χρησιμοποιείτε ένα πακέτο τη φορά: κλείστε εκείνο το παράθυρο για να ανοίξετε αυτό.';

  @override
  String get sendFlatpakUnreadable =>
      'Δεν είναι δυνατή η ανάγνωση ορισμένων στοιχείων από το Flatpak. Επιλέξτε τα με την Προσθήκη αρχείων ή κλείστε αυτό το παράθυρο και δοκιμάστε ξανά.';

  @override
  String get sendText => 'Αποστολή κειμένου';

  @override
  String get sendTextHint =>
      'Πληκτρολογήστε ή επικολλήστε το κείμενο προς αποστολή';

  @override
  String sendTextTooLong(String size) {
    return 'Ένα κείμενο μπορεί να είναι έως $size. Στείλτε ένα μεγαλύτερο ως αρχείο.';
  }

  @override
  String get sendTextDone => 'Το κείμενο έφτασε ακέραιο.';

  @override
  String get sendClipboard => 'Αποστολή προχείρου';

  @override
  String get sendClipboardEmpty => 'Το πρόχειρο δεν περιέχει κείμενο.';

  @override
  String get receiveOfferText => 'Εισερχόμενο κείμενο';

  @override
  String get receiveOfferTextNote =>
      'Το κείμενο εμφανίζεται εδώ, δεν αποθηκεύεται.';

  @override
  String get receiveTextDone => 'Το κείμενο λήφθηκε και επαληθεύτηκε';

  @override
  String get receiveTextDeclined => 'Απορρίψατε το κείμενο.';

  @override
  String get receiveTextHidden =>
      'Το κείμενο περιέχει κρυφούς χαρακτήρες, που εμφανίζονται ως U+…. Η αντιγραφή δίνει το κείμενο ακριβώς όπως ήρθε.';

  @override
  String get sendTextHidden =>
      'Το κείμενο περιέχει κρυφούς χαρακτήρες, όπως σημάδια κατεύθυνσης. Αποστέλλονται μαζί του.';

  @override
  String get sendClipboardKept =>
      'Το κείμενο που έχει ήδη γραφτεί διατηρήθηκε· το πρόχειρο δεν χρησιμοποιήθηκε.';

  @override
  String get sendClipboardFilesKept =>
      'Τα αρχεία που έχουν ήδη επιλεγεί διατηρήθηκαν· το πρόχειρο δεν χρησιμοποιήθηκε.';

  @override
  String get sendTextShortened =>
      'Εμφανίζεται μόνο η αρχή του κειμένου· αποστέλλεται ολόκληρο.';

  @override
  String get receiveTextShortened =>
      'Εμφανίζεται μόνο η αρχή του κειμένου. Η Αντιγραφή κειμένου αντιγράφει ολόκληρο.';

  @override
  String get copyText => 'Αντιγραφή κειμένου';

  @override
  String get textCopied => 'Το κείμενο αντιγράφηκε';

  @override
  String get errorTextDamaged =>
      'Το κείμενο δεν έφτασε ακέραιο, γι’ αυτό δεν εμφανίζεται.';

  @override
  String get setupBackgroundTitle => 'Οι μεταφορές συνεχίζουν στο παρασκήνιο';

  @override
  String get setupBackgroundBody =>
      'Για να συνεχίζει μια μεταφορά όταν αλλάζετε εφαρμογή ή κλειδώνετε την οθόνη, επιτρέψτε στο TotalDrop να εκτελείται χωρίς περιορισμούς μπαταρίας. Το TotalDrop λειτουργεί στο παρασκήνιο μόνο όσο τρέχει μια μεταφορά που ξεκινήσατε εσείς.';

  @override
  String get setupBackgroundAllowed =>
      'Η βελτιστοποίηση μπαταρίας του Android είναι απενεργοποιημένη για το TotalDrop.';

  @override
  String get setupBackgroundRestricted =>
      'Η βελτιστοποίηση μπαταρίας του Android είναι ενεργή για το TotalDrop: μια μεταφορά μπορεί να σταματήσει όταν αλλάζετε εφαρμογή.';

  @override
  String get setupBackgroundBattery => 'Άνοιγμα ρυθμίσεων μπαταρίας';

  @override
  String get setupBackgroundBatteryHint =>
      'Στη σελίδα πληροφοριών εφαρμογής του TotalDrop, ανοίξτε «Μπαταρία» και επιτρέψτε τη χρήση χωρίς περιορισμούς. Τα ονόματα αυτών των ρυθμίσεων διαφέρουν από τηλέφωνο σε τηλέφωνο.';

  @override
  String setupBackgroundMaker(String maker) {
    return 'Τα τηλέφωνα $maker έχουν δική τους εξοικονόμηση μπαταρίας';
  }

  @override
  String get setupBackgroundMakerBody =>
      'Ανοίξτε επίσης την εξοικονόμηση μπαταρίας του TotalDrop και επιλέξτε «Χωρίς περιορισμούς». Αν το τηλέφωνο έχει Αυτόματη εκκίνηση, ενεργοποιήστε την για το TotalDrop.';

  @override
  String get setupBackgroundMakerOpen =>
      'Άνοιγμα εξοικονόμησης μπαταρίας του TotalDrop';

  @override
  String get setupBackgroundAutostart => 'Άνοιγμα Αυτόματης εκκίνησης';

  @override
  String get setupBackgroundSkip => 'Όχι τώρα';

  @override
  String get settingsBackground => 'Μεταφορές στο παρασκήνιο';

  @override
  String get settingsBackgroundOpen => 'Ρυθμίσεις μπαταρίας';

  @override
  String get receiveScanQr => 'Σάρωση κωδικού QR';

  @override
  String get receiveScanQrHint =>
      'Στρέψτε την κάμερα στον κωδικό QR στην οθόνη του αποστολέα.';

  @override
  String get receiveCameraDenied =>
      'Δεν επιτράπηκε η πρόσβαση στην κάμερα. Μπορείτε ακόμη να πληκτρολογήσετε ή να επικολλήσετε τον κωδικό.';

  @override
  String get receiveCameraUnavailable =>
      'Δεν υπάρχει διαθέσιμη κάμερα σε αυτήν τη συσκευή. Πληκτρολογήστε ή επικολλήστε τον κωδικό.';

  @override
  String get receiveWith => 'Λήψη με το TotalDrop';

  @override
  String get shareText => 'Κοινοποίηση κειμένου';

  @override
  String get openLink => 'Άνοιγμα συνδέσμου';

  @override
  String get openLinkTitle => 'Άνοιγμα αυτού του συνδέσμου;';

  @override
  String get openLinkBody =>
      'Η παρακάτω διεύθυνση θα ανοίξει στο πρόγραμμα περιήγησής σας.';

  @override
  String get openLinkConfirm => 'Άνοιγμα';

  @override
  String get openLinkFailed =>
      'Καμία εφαρμογή σε αυτήν τη συσκευή δεν μπόρεσε να ανοίξει τον σύνδεσμο.';

  @override
  String get settingsShortcut => 'Συντόμευση πληκτρολογίου';

  @override
  String get settingsShortcutBody =>
      'Ανοίξτε το TotalDrop από οπουδήποτε με το κείμενο του προχείρου έτοιμο για αποστολή. Τίποτα δεν αποστέλλεται μέχρι να δημιουργήσετε κωδικό.';

  @override
  String get settingsShortcutUnset => 'Δεν έχει οριστεί';

  @override
  String get settingsShortcutSet => 'Ορισμός συντόμευσης';

  @override
  String get settingsShortcutChange => 'Αλλαγή συντόμευσης';

  @override
  String get settingsShortcutManual =>
      'Αυτό το περιβάλλον εργασίας δεν ορίζει συντομεύσεις εφαρμογών από εδώ. Αντιστοιχίστε ένα πλήκτρο στις ρυθμίσεις του περιβάλλοντος ή του διαχειριστή παραθύρων στην εντολή:';

  @override
  String get errorRelayLimitExceeded =>
      'Αυτή η μεταφορά υπερβαίνει το όριο μεγέθους του φιλοξενούμενου αναμεταδότη. Απενεργοποιήστε τη λειτουργία απορρήτου για απευθείας μεταφορά ή χρησιμοποιήστε δικό σας αναμεταδότη.';

  @override
  String get settingsLicenses => 'Άδειες ανοιχτού κώδικα';
}
