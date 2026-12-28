// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Hebrew (`he`).
class AppLocalizationsHe extends AppLocalizations {
  AppLocalizationsHe([String locale = 'he']) : super(locale);

  @override
  String get appTagline => 'כל קובץ, לכל אחד, לכל מקום.';

  @override
  String get homeSendTitle => 'שליחה';

  @override
  String get homeSendBody => 'בוחרים קבצים ומשתפים קוד קצר';

  @override
  String get homeReceiveTitle => 'קבלה';

  @override
  String get homeReceiveBody => 'מזינים קוד ושומרים את הקבצים';

  @override
  String get homeFooter =>
      'מוצפן מקצה לקצה. בלי חשבון, בלי אימייל, בלי מספר טלפון.';

  @override
  String get settings => 'הגדרות';

  @override
  String get sendTitle => 'שליחת קבצים';

  @override
  String get sendAddFiles => 'הוספת קבצים';

  @override
  String get sendEmpty => 'עדיין לא נבחר דבר';

  @override
  String get sendEmptyHint =>
      'יש להוסיף את הקבצים שברצונך לשלוח. הנמען יקבל בדיוק אותם, ושום דבר אחר.';

  @override
  String get sendStrongCode => 'קוד חזק יותר';

  @override
  String get sendStrongCodeHint => 'שלוש מילים במקום שתיים: הרבה יותר קשה לנחש';

  @override
  String get sendCreateCode => 'יצירת קוד';

  @override
  String get sendCounting => 'מתבצעת ספירה…';

  @override
  String get sendRemove => 'הסרה';

  @override
  String get sendPreparing => 'הקבצים שלך בהכנה…';

  @override
  String get sendAddFailed =>
      'לא ניתן היה להוסיף את הקבצים. יש לנסות שוב. אם זה קורה שוב, יש לוודא שיש מספיק מקום פנוי במכשיר הזה, או לבחור את הקבצים ממקום אחר.';

  @override
  String get sendYourCode => 'הקוד שלך';

  @override
  String get sendCodeHint =>
      'במכשיר השני יש לפתוח את TotalDrop, להקיש על קבלה ולהזין את הקוד הזה.';

  @override
  String get sendWaiting => 'בהמתנה לנמען…';

  @override
  String get sendCopy => 'העתקה';

  @override
  String get sendCopied => 'הקוד הועתק';

  @override
  String get sendShare => 'שיתוף';

  @override
  String sendShareText(String code) {
    return 'אפשר לקבל את הקבצים שלי עם TotalDrop. קוד: $code';
  }

  @override
  String get sendSending => 'בתהליך שליחה';

  @override
  String get sendDone => 'נשלח ואומת';

  @override
  String sendDoneBody(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'כל $countString הקבצים הגיעו בשלמותם.',
      two: 'שני הקבצים הגיעו בשלמותם.',
      one: 'הקובץ הגיע בשלמותו.',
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
      other: '$countString קבצים לא הגיעו בשלמותם ונמחקו.',
      two: 'שני קבצים לא הגיעו בשלמותם ונמחקו.',
      one: 'קובץ אחד לא הגיע בשלמותו ונמחק.',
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
      other: '$countString פריטים',
      two: 'שני פריטים',
      one: 'פריט אחד',
    );
    return '$_temp0 · $size';
  }

  @override
  String get receiveTitle => 'קבלת קבצים';

  @override
  String get receiveCodeLabel => 'קוד';

  @override
  String get receiveCodeHint => '7-harbor-rocket';

  @override
  String get receiveCodeHelp => 'יש לבקש מהשולח את הקוד שלו.';

  @override
  String get receiveCodeInvalid =>
      'זה לא נראה כמו קוד. קוד מתחיל במספר, ואחריו שתיים או שלוש מילים.';

  @override
  String get receivePaste => 'הדבקה';

  @override
  String get receiveConnect => 'התחברות';

  @override
  String get receiveConnecting => 'מתבצעת התחברות מאובטחת…';

  @override
  String get receiveOffer => 'קבצים נכנסים';

  @override
  String receiveOfferSummary(int files, String size) {
    final intl.NumberFormat filesNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String filesString = filesNumberFormat.format(files);

    String _temp0 = intl.Intl.pluralLogic(
      files,
      locale: localeName,
      other: '$filesString קבצים',
      two: 'שני קבצים',
      one: 'קובץ אחד',
    );
    return '$_temp0 · $size';
  }

  @override
  String receiveAndMore(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return 'ועוד $countString';
  }

  @override
  String receiveSaveTo(String folder) {
    return 'נשמר בתיקייה $folder';
  }

  @override
  String get receiveAccept => 'אישור';

  @override
  String get receiveDecline => 'דחייה';

  @override
  String get receiveDeclined => 'דחית את הקבצים.';

  @override
  String get receiveReceiving => 'בתהליך קבלה';

  @override
  String get receiveDone => 'התקבל ואומת';

  @override
  String get verificationTitle => 'מילות אימות';

  @override
  String get verificationHint =>
      'הצד השני רואה את אותן ארבע מילים. אם הן שונות, יש לעצור.';

  @override
  String get sameNetworkNote =>
      'עובד דרך האינטרנט. כשהמכשירים לא יכולים להגיע זה לזה ישירות, ההעברה המוצפנת עוברת דרך שרת הממסר, שאינו יכול לקרוא אותה.';

  @override
  String get done => 'סיום';

  @override
  String get tryAgain => 'ניסיון חוזר';

  @override
  String get cancel => 'ביטול';

  @override
  String get cancelTransferTitle => 'לעצור את ההעברה הזו?';

  @override
  String get cancelTransferBody => 'הצד השני יקבל הודעה שההעברה נעצרה.';

  @override
  String get keepGoing => 'המשך';

  @override
  String get stop => 'עצירה';

  @override
  String get moreInfo => 'פרטים';

  @override
  String get errorWrongCode =>
      'הקוד לא תאם. הוא הוקלד בטעות, או שמישהו ניסה ליירט את ההעברה. דבר לא נשלח. יש להתחיל מחדש עם קוד חדש.';

  @override
  String get errorPeerLeft => 'הצד השני עזב לפני שההעברה הסתיימה.';

  @override
  String get errorDeclined => 'הנמען דחה את הקבצים.';

  @override
  String get errorCancelled => 'הצד השני עצר את ההעברה.';

  @override
  String get errorStopped => 'נעצר במכשיר הזה.';

  @override
  String get errorInvalidCode => 'הקוד הזה אינו תקף.';

  @override
  String get errorServer =>
      'לא ניתן להגיע לשרת של TotalDrop. יש לבדוק את החיבור לאינטרנט.';

  @override
  String get errorCodeNotInUse =>
      'הקוד הזה אינו בשימוש: הוא הוקלד בטעות, פג תוקפו או שכבר נעשה בו שימוש. יש לבקש מהשולח קוד חדש.';

  @override
  String get errorCodeExpired =>
      'תוקף הקוד פג לפני שמישהו השתמש בו. יש לשלוח שוב כדי לקבל קוד חדש.';

  @override
  String get errorBadServer =>
      'כתובת השרת אינה תקפה. היא חייבת להתחיל ב־wss://.';

  @override
  String get errorRateLimited =>
      'ניסיונות תכופים מדי; יש להמתין רגע ולנסות שוב.';

  @override
  String get errorConnect =>
      'לא ניתן להתחבר למכשיר השני. יש לוודא ששני המכשירים מחוברים לאינטרנט ולנסות שוב.';

  @override
  String get errorInvalidOffer => 'ההצעה הפרה כלל אבטחה, ולכן נדחתה.';

  @override
  String get errorStorage => 'לא ניתן היה לקרוא או לשמור קובץ.';

  @override
  String get errorOther => 'משהו השתבש.';

  @override
  String get causeTimedOut =>
      'החיבור הפסיק להגיב. ייתכן שאחד המכשירים איבד את הרשת או נכנס למצב שינה.';

  @override
  String get causeConnectionLost => 'החיבור למכשיר השני נותק.';

  @override
  String get causeNoRoute =>
      'לא ניתן היה להגיע למכשיר השני, לא ישירות ולא דרך שרת הממסר.';

  @override
  String get causeRelay =>
      'לא ניתן היה להגיע לשרת הממסר או שהוא לא מוגדר, או ששני המכשירים לא משתמשים באותו שרת.';

  @override
  String get causeProtocol =>
      'המכשיר השני שלח משהו שהגרסה הזו לא מבינה. עדכון TotalDrop בשני המכשירים עשוי לעזור.';

  @override
  String get causeDiskFull => 'אין מספיק מקום פנוי במכשיר הזה.';

  @override
  String get causeNoPermission =>
      'ל-TotalDrop אין הרשאה לקרוא או לכתוב קובץ או תיקייה שהוא צריך.';

  @override
  String get causeNotFound =>
      'קובץ או תיקייה לא נמצאו. ייתכן שהם הועברו או נמחקו.';

  @override
  String get causeReadOnly => 'התיקייה נמצאת בדיסק שאי אפשר לכתוב אליו.';

  @override
  String get causeFileChanged =>
      'קובץ השתנה בזמן השליחה. יש לשלוח אותו שוב אחרי שיישמר.';

  @override
  String get technicalDetail =>
      'הודעה טכנית באנגלית, לצירוף כשמדווחים על בעיה:';

  @override
  String get settingsServer => 'שרת מפגש';

  @override
  String get settingsServerHelp =>
      'עוזר לשני מכשירים עם אותו קוד למצוא זה את זה. הוא לעולם לא רואה את הקבצים או המפתחות שלך.';

  @override
  String get settingsServerReset => 'שימוש בברירת המחדל';

  @override
  String get settingsServerInvalid => 'הכתובת חייבת להתחיל ב־wss://';

  @override
  String get settingsSave => 'שמירה';

  @override
  String get settingsAbout => 'אודות';

  @override
  String get settingsAboutBody =>
      'TotalDrop חינמי וקוד פתוח, וממומן מתרומות. ברישיון GPL-3.0-or-later.';

  @override
  String get settingsPrivacy => 'פרטיות';

  @override
  String get settingsPrivacyBody =>
      'שרת המפגש, שרת הממסר ושרת ה־STUN של Cloudflare רואים את כתובת ה־IP שלך, וכך גם המכשיר השני כשמתחברים ישירות (אלא אם מצב פרטיות פועל). אף אחד מהם לא רואה שמות קבצים, תוכן או מפתחות. השרתים שלנו לא שומרים יומנים משלהם, אבל Cloudflare, שמפעילה אותם, שומרת מדגם של הבקשות עם כתובות ה־IP למשך 31 ימים לפחות. הקבצים עוברים ישירות בין המכשירים כשאפשר, ואחרת דרך שרת הממסר; בכל מקרה הם מוצפנים מקצה לקצה.';

  @override
  String get privacyMode => 'הסתרת הכתובת שלי מהמכשיר השני';

  @override
  String get privacyModeHint =>
      'מצב פרטיות: הכול עובר דרך שרת הממסר, כך שהמכשיר השני לעולם לא יודע את כתובת ה־IP שלך. איטי יותר, והמכשיר השני חייב להשתמש באותו שרת ממסר (שרת ברירת המחדל עונה על כך).';

  @override
  String get privacyModeConfirmTitle => 'להפעיל מצב פרטיות?';

  @override
  String get privacyModeConfirmBody =>
      'ההעברות יהיו איטיות יותר, כי שום דבר לא עובר ישירות בין המכשירים. שרת המפגש ושרת הממסר עדיין רואים את כתובת ה־IP שלך; הם לעולם לא רואים את הקבצים או המפתחות שלך.';

  @override
  String get privacyModeTurnOn => 'הפעלה';

  @override
  String settingsVersion(String version) {
    return 'גרסה $version';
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
      'התרגום הזה נמצא בבדיקה. אפשר לעזור לשפר אותו ב־GitHub.';

  @override
  String get settingsWordsEnglish =>
      'קודים ומילות אימות נשארים באנגלית בכל שפה, כדי ששני מכשירים בשפות שונות יציגו את אותן מילים.';

  @override
  String get sendDropHere => 'אפשר לשחרר כאן קבצים';

  @override
  String get sendDropHint => 'אפשר גם לגרור קבצים אל החלון הזה.';

  @override
  String get keepAwakeReason => 'TotalDrop שולח או מקבל קבצים';

  @override
  String get sendQrHint => 'או לסרוק את הקוד הזה במצלמה של המכשיר השני.';

  @override
  String get sendWaitingAccept => 'יש לבדוק את המילים, ואז להמתין שהנמען יאשר.';

  @override
  String get receiveFromImage => 'קריאת QR מתמונה';

  @override
  String get receiveQrNotFound => 'אין בתמונה הזו קוד TotalDrop.';

  @override
  String get pickTitle => 'בחירת קבצים לשליחה';

  @override
  String get pickImageTitle => 'בחירת תמונה עם קוד QR';

  @override
  String get openFolder => 'פתיחת התיקייה';

  @override
  String get back => 'חזרה';

  @override
  String get codeSuggestions => 'הצעות';

  @override
  String progressPercent(int percent) {
    final intl.NumberFormat percentNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String percentString = percentNumberFormat.format(percent);

    return '$percentString%';
  }

  @override
  String get editUndo => 'ביטול';

  @override
  String get editRedo => 'ביצוע חוזר';

  @override
  String get editCut => 'גזירה';

  @override
  String get editCopy => 'העתקה';

  @override
  String get editPaste => 'הדבקה';

  @override
  String get editDelete => 'מחיקה';

  @override
  String get editSelectAll => 'בחירת הכול';

  @override
  String get transferNoticeChannel => 'העברות';

  @override
  String get transferNoticeSending => 'שליחה באמצעות TotalDrop';

  @override
  String get transferNoticeReceiving => 'קבלה באמצעות TotalDrop';

  @override
  String get transferNoticeBody => 'ממשיך גם כשמשתמשים באפליקציות אחרות.';

  @override
  String get shareBusy =>
      'העברה עדיין מתבצעת. המתינו לסיומה או עצרו אותה, ואז שתפו שוב.';

  @override
  String get linkBusy =>
      'סיימו או עצרו את מה שמוצג במסך, ואז פתחו שוב את הקישור.';

  @override
  String shareSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'לא ניתן היה לקרוא $count פריטים משותפים, והם הושמטו.',
      two: 'לא ניתן היה לקרוא שני פריטים משותפים, והם הושמטו.',
      one: 'לא ניתן היה לקרוא פריט משותף אחד, והוא הושמט.',
    );
    return '$_temp0';
  }

  @override
  String get desktopGenericName => 'העברת קבצים';

  @override
  String get desktopComment =>
      'שליחת קבצים ישירות למכשיר אחר, בהצפנה מקצה לקצה';

  @override
  String get desktopKeywords => 'שליחה;קבלה;שיתוף;העברה;קבצים;';

  @override
  String get desktopSendWith => 'שליחה עם TotalDrop';

  @override
  String get metainfoSummary => 'שליחת קבצים ישירות למכשיר אחר';

  @override
  String get metainfoAbout =>
      'TotalDrop שולח קבצים ותיקיות ממכשיר אחד לאחר, בהצפנה מקצה לקצה. בוחרים את הקבצים, משתפים קוד קצר או קוד QR, והמכשיר השני מקבל אותם. בלי חשבון, בלי דוא״ל, בלי מספר טלפון.';

  @override
  String get metainfoVerified => 'כל קובץ נבדק כשהוא מגיע; קבצים פגומים נמחקים';

  @override
  String get metainfoWords => 'ארבע מילות אימות מראות שאף אחד לא נמצא באמצע';

  @override
  String get metainfoTheme =>
      'תואם לערכת הנושא של שולחן העבודה שלך: Plasma, Hyprland, Omarchy, GNOME';

  @override
  String get metainfoOnePackage =>
      'השתמשו בחבילת Linux אחת בכל פעם. ל־Flatpak ולחבילת .pkg, .deb או .rpm יש שם משותף, ולכן כשאחת פתוחה, הפעלת השנייה מביאה לחזית את החלון הפתוח במקום לפתוח חלון שני.';

  @override
  String get otherPackageFlatpak =>
      'TotalDrop כבר פתוח מ־Flatpak, ולכן החלון הפתוח הובא לחזית. השתמשו בחבילה אחת בכל פעם: צאו מהחלון הפתוח כדי לפתוח את זו.';

  @override
  String get otherPackageSystem =>
      'TotalDrop כבר פתוח מחבילת .pkg, .deb או .rpm, ולכן החלון הפתוח הובא לחזית. השתמשו בחבילה אחת בכל פעם: צאו מהחלון הפתוח כדי לפתוח את זו.';

  @override
  String get sendFlatpakUnreadable =>
      'לא ניתן לקרוא חלק מהפריטים מ־Flatpak. בחרו אותם דרך הוספת קבצים, או סגרו את החלון הזה ונסו שוב.';

  @override
  String get sendText => 'שליחת טקסט';

  @override
  String get sendTextHint => 'הקלידו או הדביקו את הטקסט לשליחה';

  @override
  String sendTextTooLong(String size) {
    return 'טקסט יכול להיות לכל היותר $size. טקסט ארוך יותר שלחו כקובץ.';
  }

  @override
  String get sendTextDone => 'הטקסט הגיע בשלמותו.';

  @override
  String get sendClipboard => 'שליחת הלוח';

  @override
  String get sendClipboardEmpty => 'אין טקסט בלוח.';

  @override
  String get receiveOfferText => 'טקסט נכנס';

  @override
  String get receiveOfferTextNote => 'הטקסט מוצג כאן ואינו נשמר.';

  @override
  String get receiveTextDone => 'הטקסט התקבל ואומת';

  @override
  String get receiveTextDeclined => 'דחית את הטקסט.';

  @override
  String get receiveTextHidden =>
      'הטקסט מכיל תווים נסתרים, המוצגים כ־U+…. העתקה נותנת את הטקסט בדיוק כפי שהגיע.';

  @override
  String get sendTextHidden =>
      'הטקסט מכיל תווים נסתרים, כמו סימני כיוון. הם נשלחים יחד איתו.';

  @override
  String get sendClipboardKept => 'הטקסט שכבר הוקלד נשמר; הלוח לא שימש.';

  @override
  String get sendClipboardFilesKept => 'הקבצים שכבר נבחרו נשמרו; הלוח לא שימש.';

  @override
  String get sendTextShortened => 'רק תחילת הטקסט מוצגת; הוא נשלח במלואו.';

  @override
  String get receiveTextShortened =>
      'רק תחילת הטקסט מוצגת. העתקת טקסט מעתיקה את כולו.';

  @override
  String get copyText => 'העתקת הטקסט';

  @override
  String get textCopied => 'הטקסט הועתק';

  @override
  String get errorTextDamaged => 'הטקסט לא הגיע בשלמותו, ולכן אינו מוצג.';

  @override
  String get setupBackgroundTitle => 'המשך העברות ברקע';

  @override
  String get setupBackgroundBody =>
      'כדי שהעברה תמשיך כשעוברים לאפליקציה אחרת או נועלים את המסך, אפשרו ל־TotalDrop לפעול בלי הגבלות סוללה. TotalDrop פועל ברקע רק בזמן העברה שהתחלתם בעצמכם.';

  @override
  String get setupBackgroundAllowed =>
      'אופטימיזציית הסוללה של Android כבויה עבור TotalDrop.';

  @override
  String get setupBackgroundRestricted =>
      'אופטימיזציית הסוללה של Android פעילה עבור TotalDrop: העברה עלולה להיעצר כשעוברים לאפליקציה אחרת.';

  @override
  String get setupBackgroundBattery => 'פתיחת הגדרות הסוללה';

  @override
  String get setupBackgroundBatteryHint =>
      'בדף פרטי האפליקציה של TotalDrop, פתחו את „סוללה” ואפשרו שימוש ללא הגבלה. שמות ההגדרות האלה משתנים מטלפון לטלפון.';

  @override
  String setupBackgroundMaker(String maker) {
    return 'לטלפונים של $maker יש חיסכון סוללה משלהם';
  }

  @override
  String get setupBackgroundMakerBody =>
      'פתחו גם את חיסכון הסוללה של TotalDrop ובחרו \"ללא הגבלות\". אם בטלפון יש הפעלה אוטומטית, הפעילו אותה עבור TotalDrop.';

  @override
  String get setupBackgroundMakerOpen => 'פתיחת חיסכון הסוללה של TotalDrop';

  @override
  String get setupBackgroundAutostart => 'פתיחת ההפעלה האוטומטית';

  @override
  String get setupBackgroundSkip => 'לא עכשיו';

  @override
  String get settingsBackground => 'העברות ברקע';

  @override
  String get settingsBackgroundOpen => 'הגדרות סוללה';

  @override
  String get receiveScanQr => 'סריקת קוד QR';

  @override
  String get receiveScanQrHint => 'כוון את המצלמה אל קוד ה-QR שעל מסך השולח.';

  @override
  String get receiveCameraDenied =>
      'הגישה למצלמה לא אושרה. עדיין אפשר להקליד או להדביק את הקוד.';

  @override
  String get receiveCameraUnavailable =>
      'אין מצלמה זמינה במכשיר זה. הקלד או הדבק את הקוד במקום זאת.';

  @override
  String get receiveWith => 'קבלה עם TotalDrop';

  @override
  String get shareText => 'שיתוף טקסט';

  @override
  String get openLink => 'פתיחת קישור';

  @override
  String get openLinkTitle => 'לפתוח את הקישור הזה?';

  @override
  String get openLinkBody => 'הכתובת שלהלן תיפתח בדפדפן שלך.';

  @override
  String get openLinkConfirm => 'פתיחה';

  @override
  String get openLinkFailed => 'אף יישום במכשיר זה לא הצליח לפתוח את הקישור.';

  @override
  String get settingsShortcut => 'קיצור מקלדת';

  @override
  String get settingsShortcutBody =>
      'פתיחת TotalDrop מכל מקום כשהטקסט מהלוח מוכן לשליחה. דבר אינו נשלח עד ליצירת קוד.';

  @override
  String get settingsShortcutUnset => 'לא הוגדר';

  @override
  String get settingsShortcutSet => 'הגדרת קיצור';

  @override
  String get settingsShortcutChange => 'שינוי קיצור';

  @override
  String get settingsShortcutManual =>
      'שולחן עבודה זה אינו מגדיר מכאן קיצורי יישומים. יש לשייך מקש בהגדרות שולחן העבודה או מנהל החלונות לפקודה:';

  @override
  String get errorRelayLimitExceeded =>
      'העברה זו חורגת ממגבלת הגודל של הממסר המתארח. כבו את מצב הפרטיות להעברה ישירה, או השתמשו בממסר באירוח עצמי.';

  @override
  String get settingsLicenses => 'רישיונות קוד פתוח';
}
