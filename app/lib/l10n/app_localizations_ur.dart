// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Urdu (`ur`).
class AppLocalizationsUr extends AppLocalizations {
  AppLocalizationsUr([String locale = 'ur']) : super(locale);

  @override
  String get appTagline => 'کوئی بھی فائل، کسی کو بھی، کہیں بھی۔';

  @override
  String get homeSendTitle => 'بھیجیں';

  @override
  String get homeSendBody => 'فائلیں منتخب کریں اور ایک مختصر کوڈ شیئر کریں';

  @override
  String get homeReceiveTitle => 'وصول کریں';

  @override
  String get homeReceiveBody => 'کوڈ درج کریں اور فائلیں محفوظ کریں';

  @override
  String get homeFooter =>
      'اینڈ ٹو اینڈ انکرپٹڈ۔ نہ اکاؤنٹ، نہ ای میل، نہ فون نمبر۔';

  @override
  String get settings => 'ترتیبات';

  @override
  String get sendTitle => 'فائلیں بھیجیں';

  @override
  String get sendAddFiles => 'فائلیں شامل کریں';

  @override
  String get sendEmpty => 'ابھی کچھ منتخب نہیں کیا گیا';

  @override
  String get sendEmptyHint =>
      'وہ فائلیں شامل کریں جو آپ بھیجنا چاہتے ہیں۔ وصول کنندہ کو بالکل یہی ملیں گی، اور کچھ نہیں۔';

  @override
  String get sendStrongCode => 'زیادہ مضبوط کوڈ';

  @override
  String get sendStrongCodeHint =>
      'دو کے بجائے تین الفاظ: اندازہ لگانا کہیں زیادہ مشکل';

  @override
  String get sendCreateCode => 'کوڈ بنائیں';

  @override
  String get sendCounting => 'گنتی ہو رہی ہے…';

  @override
  String get sendRemove => 'ہٹائیں';

  @override
  String get sendPreparing => 'آپ کی فائلیں تیار کی جا رہی ہیں…';

  @override
  String get sendAddFailed =>
      'فائلیں شامل نہیں ہو سکیں۔ دوبارہ کوشش کریں۔ اگر پھر ایسا ہو تو دیکھیں کہ اس ڈیوائس پر کافی خالی جگہ ہے، یا فائلیں کسی اور جگہ سے منتخب کریں۔';

  @override
  String get sendYourCode => 'آپ کا کوڈ';

  @override
  String get sendCodeHint =>
      'دوسرے آلے پر TotalDrop کھولیں، وصول کریں پر ٹیپ کریں اور یہ کوڈ درج کریں۔';

  @override
  String get sendWaiting => 'وصول کنندہ کا انتظار ہے…';

  @override
  String get sendCopy => 'کاپی کریں';

  @override
  String get sendCopied => 'کوڈ کاپی ہو گیا';

  @override
  String get sendShare => 'شیئر کریں';

  @override
  String sendShareText(String code) {
    return 'میری فائلیں TotalDrop سے حاصل کریں۔ کوڈ: $code';
  }

  @override
  String get sendSending => 'بھیجا جا رہا ہے';

  @override
  String get sendDone => 'بھیج دیا گیا اور تصدیق ہو گئی';

  @override
  String sendDoneBody(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'تمام $countString فائلیں صحیح سلامت پہنچ گئیں۔',
      one: 'فائل صحیح سلامت پہنچ گئی۔',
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
          '$countString فائلیں صحیح سلامت نہیں پہنچیں اور انہیں مسترد کر دیا گیا۔',
      one: 'ایک فائل صحیح سلامت نہیں پہنچی اور اسے مسترد کر دیا گیا۔',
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
      other: '$countString آئٹمز',
      one: '$countString آئٹم',
    );
    return '$_temp0 · $size';
  }

  @override
  String get receiveTitle => 'فائلیں وصول کریں';

  @override
  String get receiveCodeLabel => 'کوڈ';

  @override
  String get receiveCodeHint => '7-harbor-rocket';

  @override
  String get receiveCodeHelp => 'بھیجنے والے سے ان کا کوڈ مانگیں۔';

  @override
  String get receiveCodeInvalid =>
      'یہ کوڈ نہیں لگتا۔ کوڈ ایک نمبر سے شروع ہوتا ہے، پھر دو یا تین الفاظ آتے ہیں۔';

  @override
  String get receivePaste => 'پیسٹ کریں';

  @override
  String get receiveConnect => 'منسلک کریں';

  @override
  String get receiveConnecting => 'محفوظ طریقے سے منسلک ہو رہا ہے…';

  @override
  String get receiveOffer => 'آنے والی فائلیں';

  @override
  String receiveOfferSummary(int files, String size) {
    final intl.NumberFormat filesNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String filesString = filesNumberFormat.format(files);

    String _temp0 = intl.Intl.pluralLogic(
      files,
      locale: localeName,
      other: '$filesString فائلیں',
      one: '$filesString فائل',
    );
    return '$_temp0 · $size';
  }

  @override
  String receiveAndMore(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return 'اور $countString مزید';
  }

  @override
  String receiveSaveTo(String folder) {
    return '$folder میں محفوظ کر دیا گیا';
  }

  @override
  String get receiveAccept => 'قبول کریں';

  @override
  String get receiveDecline => 'مسترد کریں';

  @override
  String get receiveDeclined => 'آپ نے فائلیں مسترد کر دیں۔';

  @override
  String get receiveReceiving => 'وصول ہو رہا ہے';

  @override
  String get receiveDone => 'وصول ہو گیا اور تصدیق ہو گئی';

  @override
  String get verificationTitle => 'تصدیقی الفاظ';

  @override
  String get verificationHint =>
      'دوسرا شخص بھی یہی چار الفاظ دیکھتا ہے۔ اگر الفاظ مختلف ہوں تو رک جائیں۔';

  @override
  String get sameNetworkNote =>
      'انٹرنیٹ پر کام کرتا ہے۔ جب آلات ایک دوسرے تک براہ راست نہ پہنچ سکیں تو انکرپٹڈ منتقلی ریلے سے گزرتی ہے، جو اسے پڑھ نہیں سکتا۔';

  @override
  String get done => 'ہو گیا';

  @override
  String get tryAgain => 'دوبارہ کوشش کریں';

  @override
  String get cancel => 'منسوخ کریں';

  @override
  String get cancelTransferTitle => 'یہ منتقلی روک دیں؟';

  @override
  String get cancelTransferBody =>
      'دوسری طرف کو بتا دیا جائے گا کہ منتقلی روک دی گئی۔';

  @override
  String get keepGoing => 'جاری رکھیں';

  @override
  String get stop => 'روکیں';

  @override
  String get moreInfo => 'تفصیلات';

  @override
  String get errorWrongCode =>
      'کوڈ میل نہیں کھایا۔ یا تو یہ غلط ٹائپ ہوا، یا کسی نے منتقلی میں مداخلت کی کوشش کی۔ کچھ نہیں بھیجا گیا۔ نئے کوڈ کے ساتھ دوبارہ شروع کریں۔';

  @override
  String get errorPeerLeft => 'منتقلی مکمل ہونے سے پہلے دوسری طرف چلی گئی۔';

  @override
  String get errorDeclined => 'وصول کنندہ نے فائلیں مسترد کر دیں۔';

  @override
  String get errorCancelled => 'دوسری طرف نے منتقلی روک دی۔';

  @override
  String get errorStopped => 'اس آلے پر روک دیا گیا۔';

  @override
  String get errorInvalidCode => 'یہ کوڈ درست نہیں ہے۔';

  @override
  String get errorServer =>
      'TotalDrop سرور تک رسائی نہیں ہو سکی۔ اپنا انٹرنیٹ کنکشن چیک کریں۔';

  @override
  String get errorCodeNotInUse =>
      'یہ کوڈ استعمال میں نہیں: یا تو غلط ٹائپ ہوا، اس کی میعاد ختم ہو گئی، یا یہ پہلے ہی استعمال ہو چکا ہے۔ بھیجنے والے سے نیا کوڈ مانگیں۔';

  @override
  String get errorCodeExpired =>
      'کسی کے استعمال کرنے سے پہلے ہی کوڈ کی میعاد ختم ہو گئی۔ نیا کوڈ لینے کے لیے دوبارہ بھیجیں۔';

  @override
  String get errorBadServer =>
      'سرور کا پتہ درست نہیں۔ اسے wss:// سے شروع ہونا چاہیے۔';

  @override
  String get errorRateLimited =>
      'بہت تیزی سے بار بار کوشش کی جا رہی ہے؛ تھوڑا انتظار کریں اور دوبارہ کوشش کریں۔';

  @override
  String get errorConnect =>
      'دوسرے آلے سے رابطہ نہیں ہو سکا۔ یقینی بنائیں کہ دونوں آلات آن لائن ہیں اور دوبارہ کوشش کریں۔';

  @override
  String get errorInvalidOffer =>
      'پیشکش نے ایک حفاظتی اصول توڑا، اس لیے اسے مسترد کر دیا گیا۔';

  @override
  String get errorStorage => 'کوئی فائل پڑھی یا محفوظ نہیں کی جا سکی۔';

  @override
  String get errorOther => 'کچھ غلط ہو گیا۔';

  @override
  String get causeTimedOut =>
      'کنکشن نے جواب دینا بند کر دیا۔ ہو سکتا ہے کسی آلے کا نیٹ ورک چلا گیا ہو یا وہ سلیپ میں چلا گیا ہو۔';

  @override
  String get causeConnectionLost => 'دوسرے آلے سے کنکشن ٹوٹ گیا۔';

  @override
  String get causeNoRoute =>
      'دوسرے آلے تک نہ براہ راست پہنچا جا سکا، نہ ریلے کے ذریعے۔';

  @override
  String get causeRelay =>
      'ریلے تک نہیں پہنچا جا سکا یا وہ سیٹ نہیں ہے، یا دونوں آلات ایک ہی ریلے استعمال نہیں کرتے۔';

  @override
  String get causeProtocol =>
      'دوسرے آلے نے ایسا کچھ بھیجا جو یہ ورژن نہیں سمجھتا۔ دونوں آلات پر TotalDrop اپ ڈیٹ کرنے سے مدد مل سکتی ہے۔';

  @override
  String get causeDiskFull => 'اس آلے پر کافی خالی جگہ نہیں ہے۔';

  @override
  String get causeNoPermission =>
      'TotalDrop کو کسی ضروری فائل یا فولڈر کو پڑھنے یا لکھنے کی اجازت نہیں ہے۔';

  @override
  String get causeNotFound =>
      'کوئی فائل یا فولڈر نہیں ملا۔ ہو سکتا ہے اسے منتقل یا حذف کر دیا گیا ہو۔';

  @override
  String get causeReadOnly => 'فولڈر ایسی ڈسک پر ہے جس پر لکھا نہیں جا سکتا۔';

  @override
  String get causeFileChanged =>
      'بھیجتے وقت ایک فائل بدل گئی۔ محفوظ کرنے کے بعد اسے دوبارہ بھیجیں۔';

  @override
  String get technicalDetail =>
      'انگریزی میں تکنیکی پیغام، مسئلے کی اطلاع دیتے وقت شامل کرنے کے لیے:';

  @override
  String get settingsServer => 'رابطہ سرور';

  @override
  String get settingsServerHelp =>
      'ایک ہی کوڈ والے دو آلات کو ایک دوسرے کو ڈھونڈنے میں مدد دیتا ہے۔ یہ کبھی آپ کی فائلیں یا کلیدیں نہیں دیکھتا۔';

  @override
  String get settingsServerReset => 'ڈیفالٹ استعمال کریں';

  @override
  String get settingsServerInvalid => 'wss:// سے شروع ہونا چاہیے';

  @override
  String get settingsSave => 'محفوظ کریں';

  @override
  String get settingsAbout => 'تعارف';

  @override
  String get settingsAboutBody =>
      'TotalDrop مفت اور اوپن سورس ہے، اور عطیات سے چلتا ہے۔ لائسنس GPL-3.0-or-later۔';

  @override
  String get settingsPrivacy => 'رازداری';

  @override
  String get settingsPrivacyBody =>
      'رابطہ سرور، ریلے اور Cloudflare کا STUN سرور آپ کا IP پتہ دیکھتے ہیں، اور براہ راست منسلک ہونے پر دوسرا آلہ بھی دیکھتا ہے (جب تک رازداری موڈ آن نہ ہو)۔ ان میں سے کوئی بھی فائلوں کے نام، مواد یا کلیدیں نہیں دیکھتا۔ ہمارے سرور اپنا کوئی لاگ نہیں رکھتے، لیکن انہیں چلانے والا Cloudflare IP پتوں کے ساتھ درخواستوں کا ایک نمونہ کم از کم 31 دن رکھتا ہے۔ جب ممکن ہو فائلیں براہ راست آلات کے درمیان جاتی ہیں، ورنہ ریلے کے ذریعے؛ دونوں صورتوں میں وہ اینڈ ٹو اینڈ انکرپٹڈ ہوتی ہیں۔';

  @override
  String get privacyMode => 'میرا پتہ دوسرے آلے سے چھپائیں';

  @override
  String get privacyModeHint =>
      'رازداری موڈ: سب کچھ ریلے سے گزرتا ہے، اس لیے دوسرے آلے کو کبھی آپ کا IP پتہ معلوم نہیں ہوتا۔ یہ سست ہے، اور دوسرے آلے کو بھی وہی ریلے استعمال کرنا ہوگا (ڈیفالٹ ریلے یہی کرتا ہے)۔';

  @override
  String get privacyModeConfirmTitle => 'رازداری موڈ آن کریں؟';

  @override
  String get privacyModeConfirmBody =>
      'منتقلیاں سست ہو جائیں گی، کیونکہ کچھ بھی براہ راست آلات کے درمیان نہیں جاتا۔ رابطہ سرور اور ریلے پھر بھی آپ کا IP پتہ دیکھتے ہیں؛ وہ کبھی آپ کی فائلیں یا کلیدیں نہیں دیکھتے۔';

  @override
  String get privacyModeTurnOn => 'آن کریں';

  @override
  String settingsVersion(String version) {
    return 'ورژن $version';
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
      'اس ترجمے کا جائزہ لیا جا رہا ہے۔ GitHub پر اسے بہتر بنانے میں مدد کریں۔';

  @override
  String get settingsWordsEnglish =>
      'کوڈ اور تصدیقی الفاظ ہر زبان میں انگریزی میں رہتے ہیں، تاکہ مختلف زبانوں والے دو آلات ایک جیسے الفاظ دکھائیں۔';

  @override
  String get sendDropHere => 'فائلیں یہاں چھوڑیں';

  @override
  String get sendDropHint => 'آپ فائلیں اس ونڈو پر گھسیٹ کر بھی لا سکتے ہیں۔';

  @override
  String get keepAwakeReason => 'TotalDrop فائلیں بھیج یا وصول کر رہا ہے';

  @override
  String get sendQrHint => 'یا یہ کوڈ دوسرے آلے کے کیمرے سے اسکین کریں۔';

  @override
  String get sendWaitingAccept =>
      'الفاظ چیک کریں، پھر وصول کنندہ کے قبول کرنے کا انتظار کریں۔';

  @override
  String get receiveFromImage => 'تصویر سے QR پڑھیں';

  @override
  String get receiveQrNotFound => 'اس تصویر میں کوئی TotalDrop کوڈ نہیں ہے۔';

  @override
  String get pickTitle => 'بھیجنے کے لیے فائلیں منتخب کریں';

  @override
  String get pickImageTitle => 'QR کوڈ والی تصویر منتخب کریں';

  @override
  String get openFolder => 'فولڈر کھولیں';

  @override
  String get back => 'واپس';

  @override
  String get codeSuggestions => 'تجاویز';

  @override
  String progressPercent(int percent) {
    final intl.NumberFormat percentNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String percentString = percentNumberFormat.format(percent);

    return '$percentString%';
  }

  @override
  String get editUndo => 'کالعدم کریں';

  @override
  String get editRedo => 'دوبارہ کریں';

  @override
  String get editCut => 'کاٹیں';

  @override
  String get editCopy => 'کاپی کریں';

  @override
  String get editPaste => 'چسپاں کریں';

  @override
  String get editDelete => 'حذف کریں';

  @override
  String get editSelectAll => 'سب منتخب کریں';

  @override
  String get transferNoticeChannel => 'منتقلیاں';

  @override
  String get transferNoticeSending => 'TotalDrop سے بھیجا جا رہا ہے';

  @override
  String get transferNoticeReceiving => 'TotalDrop سے وصول کیا جا رہا ہے';

  @override
  String get transferNoticeBody =>
      'دوسری ایپس استعمال کرتے وقت بھی جاری رہتا ہے۔';

  @override
  String get shareBusy =>
      'ایک منتقلی ابھی جاری ہے۔ اس کے ختم ہونے کا انتظار کریں یا اسے روکیں، پھر دوبارہ شیئر کریں۔';

  @override
  String get linkBusy =>
      'اسکرین پر موجود کام مکمل کریں یا روکیں، پھر لنک دوبارہ کھولیں۔';

  @override
  String shareSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'شیئر کی گئی $count چیزیں پڑھی نہیں جا سکیں، اس لیے چھوڑ دی گئیں۔',
      one: 'شیئر کی گئی ایک چیز پڑھی نہیں جا سکی، اس لیے چھوڑ دی گئی۔',
    );
    return '$_temp0';
  }

  @override
  String get desktopGenericName => 'فائل کی منتقلی';

  @override
  String get desktopComment =>
      'فائلیں براہِ راست دوسرے آلے پر بھیجیں، اینڈ ٹو اینڈ انکرپٹڈ';

  @override
  String get desktopKeywords => 'بھیجیں;وصول;شیئر;منتقلی;فائلیں;';

  @override
  String get desktopSendWith => 'TotalDrop سے بھیجیں';

  @override
  String get metainfoSummary => 'فائلیں براہِ راست دوسرے آلے پر بھیجیں';

  @override
  String get metainfoAbout =>
      'TotalDrop فائلیں اور فولڈر ایک آلے سے دوسرے پر اینڈ ٹو اینڈ انکرپشن کے ساتھ بھیجتا ہے۔ فائلیں چنیں، ایک مختصر کوڈ یا QR کوڈ شیئر کریں، اور دوسرا آلہ انہیں وصول کر لے گا۔ نہ اکاؤنٹ، نہ ای میل، نہ فون نمبر۔';

  @override
  String get metainfoVerified =>
      'پہنچنے پر ہر فائل کی تصدیق ہوتی ہے؛ خراب فائلیں رد کر دی جاتی ہیں';

  @override
  String get metainfoWords =>
      'چار تصدیقی الفاظ دکھاتے ہیں کہ درمیان میں کوئی نہیں';

  @override
  String get metainfoTheme =>
      'آپ کے ڈیسک ٹاپ کی تھیم اپناتا ہے: Plasma، Hyprland، Omarchy، GNOME';

  @override
  String get metainfoOnePackage =>
      'ایک وقت میں ایک ہی Linux پیکیج استعمال کریں۔ Flatpak اور .pkg، .deb یا .rpm پیکیج کا نام ایک ہی ہے، اس لیے جب ایک کھلا ہو تو دوسرا چلانے سے دوسری ونڈو نہیں کھلتی بلکہ کھلی ونڈو سامنے آ جاتی ہے۔';

  @override
  String get otherPackageFlatpak =>
      'TotalDrop پہلے ہی Flatpak سے کھلا ہے، اس لیے وہی ونڈو سامنے لائی گئی۔ ایک وقت میں ایک ہی پیکیج استعمال کریں: اسے کھولنے کے لیے اس ونڈو کو بند کریں۔';

  @override
  String get otherPackageSystem =>
      'TotalDrop پہلے ہی .pkg، .deb یا .rpm پیکیج سے کھلا ہے، اس لیے وہی ونڈو سامنے لائی گئی۔ ایک وقت میں ایک ہی پیکیج استعمال کریں: اسے کھولنے کے لیے اس ونڈو کو بند کریں۔';

  @override
  String get sendFlatpakUnreadable =>
      'کچھ آئٹمز Flatpak سے پڑھے نہیں جا سکتے۔ انہیں فائلیں شامل کریں کے ذریعے منتخب کریں، یا یہ ونڈو بند کر کے دوبارہ کوشش کریں۔';

  @override
  String get sendText => 'متن بھیجیں';

  @override
  String get sendTextHint => 'بھیجنے کے لیے متن لکھیں یا پیسٹ کریں';

  @override
  String sendTextTooLong(String size) {
    return 'متن زیادہ سے زیادہ $size کا ہو سکتا ہے۔ لمبا متن فائل کے طور پر بھیجیں۔';
  }

  @override
  String get sendTextDone => 'متن مکمل پہنچ گیا۔';

  @override
  String get sendClipboard => 'کلپ بورڈ بھیجیں';

  @override
  String get sendClipboardEmpty => 'کلپ بورڈ میں کوئی متن نہیں ہے۔';

  @override
  String get receiveOfferText => 'آنے والا متن';

  @override
  String get receiveOfferTextNote =>
      'متن یہاں دکھایا جاتا ہے، محفوظ نہیں کیا جاتا۔';

  @override
  String get receiveTextDone => 'متن وصول ہو گیا اور تصدیق ہو گئی';

  @override
  String get receiveTextDeclined => 'آپ نے متن مسترد کر دیا۔';

  @override
  String get receiveTextHidden =>
      'متن میں چھپے ہوئے حروف ہیں جو U+… کی صورت میں دکھائے گئے ہیں۔ کاپی کرنے پر متن بالکل ویسا ہی ملتا ہے جیسا آیا تھا۔';

  @override
  String get sendTextHidden =>
      'متن میں سمت کے نشان جیسے چھپے ہوئے حروف ہیں۔ یہ بھی متن کے ساتھ بھیجے جاتے ہیں۔';

  @override
  String get sendClipboardKept =>
      'پہلے سے لکھا متن رکھا گیا ہے، کلپ بورڈ استعمال نہیں ہوا۔';

  @override
  String get sendClipboardFilesKept =>
      'پہلے سے منتخب فائلیں رکھی گئی ہیں، کلپ بورڈ استعمال نہیں ہوا۔';

  @override
  String get sendTextShortened =>
      'متن کا صرف آغاز دکھایا گیا ہے، پورا متن بھیجا جائے گا۔';

  @override
  String get receiveTextShortened =>
      'متن کا صرف آغاز دکھایا گیا ہے۔ متن کاپی کریں پورا متن کاپی کرتا ہے۔';

  @override
  String get copyText => 'متن کاپی کریں';

  @override
  String get textCopied => 'متن کاپی ہو گیا';

  @override
  String get errorTextDamaged =>
      'متن مکمل نہیں پہنچا، اس لیے نہیں دکھایا جا رہا۔';

  @override
  String get setupBackgroundTitle => 'منتقلی پس منظر میں جاری رکھیں';

  @override
  String get setupBackgroundBody =>
      'ایپ بدلنے یا اسکرین لاک کرنے پر بھی منتقلی جاری رہے، اس کے لیے TotalDrop کو بیٹری کی پابندیوں کے بغیر چلنے دیں۔ TotalDrop پس منظر میں صرف اسی وقت کام کرتا ہے جب آپ کی شروع کی ہوئی منتقلی جاری ہو۔';

  @override
  String get setupBackgroundAllowed =>
      'TotalDrop کے لیے Android کی بیٹری آپٹیمائزیشن بند ہے۔';

  @override
  String get setupBackgroundRestricted =>
      'TotalDrop کے لیے Android کی بیٹری آپٹیمائزیشن آن ہے: ایپ بدلنے پر منتقلی رک سکتی ہے۔';

  @override
  String get setupBackgroundBattery => 'بیٹری کی ترتیبات کھولیں';

  @override
  String get setupBackgroundBatteryHint =>
      'TotalDrop کے ایپ کی معلومات والے صفحے پر \"بیٹری\" کھولیں اور بغیر پابندی استعمال کی اجازت دیں۔ ان ترتیبات کے نام ہر فون میں مختلف ہوتے ہیں۔';

  @override
  String setupBackgroundMaker(String maker) {
    return '$maker فونز کا اپنا بیٹری سیور ہوتا ہے';
  }

  @override
  String get setupBackgroundMakerBody =>
      'TotalDrop کا بیٹری سیور بھی کھولیں اور \"کوئی پابندی نہیں\" منتخب کریں۔ اگر فون میں آٹو اسٹارٹ ہو تو اسے TotalDrop کے لیے آن کریں۔';

  @override
  String get setupBackgroundMakerOpen => 'TotalDrop کا بیٹری سیور کھولیں';

  @override
  String get setupBackgroundAutostart => 'آٹو اسٹارٹ کھولیں';

  @override
  String get setupBackgroundSkip => 'ابھی نہیں';

  @override
  String get settingsBackground => 'پس منظر میں منتقلی';

  @override
  String get settingsBackgroundOpen => 'بیٹری کی ترتیبات';

  @override
  String get receiveScanQr => 'QR کوڈ اسکین کریں';

  @override
  String get receiveScanQrHint =>
      'بھیجنے والے کی اسکرین پر موجود QR کوڈ کی طرف کیمرہ کریں۔';

  @override
  String get receiveCameraDenied =>
      'کیمرے تک رسائی کی اجازت نہیں ملی۔ آپ پھر بھی کوڈ لکھ یا پیسٹ کر سکتے ہیں۔';

  @override
  String get receiveCameraUnavailable =>
      'اس آلے پر کوئی کیمرہ دستیاب نہیں ہے۔ اس کے بجائے کوڈ لکھیں یا پیسٹ کریں۔';

  @override
  String get receiveWith => 'TotalDrop سے وصول کریں';

  @override
  String get shareText => 'متن شیئر کریں';

  @override
  String get openLink => 'لنک کھولیں';

  @override
  String get openLinkTitle => 'یہ لنک کھولیں؟';

  @override
  String get openLinkBody => 'نیچے دیا گیا پتہ آپ کے براؤزر میں کھلے گا۔';

  @override
  String get openLinkConfirm => 'کھولیں';

  @override
  String get openLinkFailed => 'اس آلے پر کوئی ایپ لنک نہیں کھول سکی۔';

  @override
  String get settingsShortcut => 'کی بورڈ شارٹ کٹ';

  @override
  String get settingsShortcutBody =>
      'کلپ بورڈ کے متن کو بھیجنے کے لیے تیار رکھتے ہوئے کہیں سے بھی TotalDrop کھولیں۔ جب تک آپ کوڈ نہیں بناتے، کچھ بھی نہیں بھیجا جاتا۔';

  @override
  String get settingsShortcutUnset => 'مقرر نہیں';

  @override
  String get settingsShortcutSet => 'شارٹ کٹ مقرر کریں';

  @override
  String get settingsShortcutChange => 'شارٹ کٹ بدلیں';

  @override
  String get settingsShortcutManual =>
      'یہ ڈیسک ٹاپ یہاں سے ایپ شارٹ کٹ مقرر نہیں کرتا۔ اپنے ڈیسک ٹاپ یا ونڈو مینیجر کی ترتیبات میں کوئی کلید اس کمانڈ سے جوڑیں:';

  @override
  String get errorRelayLimitExceeded =>
      'یہ منتقلی ہوسٹ شدہ ریلے کی حجم کی حد سے زیادہ ہے۔ براہِ راست منتقلی کے لیے رازداری کا موڈ بند کریں، یا خود ہوسٹ کردہ ریلے استعمال کریں۔';

  @override
  String get settingsLicenses => 'اوپن سورس لائسنس';
}
