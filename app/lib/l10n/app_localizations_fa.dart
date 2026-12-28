// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Persian (`fa`).
class AppLocalizationsFa extends AppLocalizations {
  AppLocalizationsFa([String locale = 'fa']) : super(locale);

  @override
  String get appTagline => 'هر فایلی، برای هر کسی، در هر جایی.';

  @override
  String get homeSendTitle => 'ارسال';

  @override
  String get homeSendBody =>
      'فایل‌ها را انتخاب کنید و یک کد کوتاه هم‌رسانی کنید';

  @override
  String get homeReceiveTitle => 'دریافت';

  @override
  String get homeReceiveBody => 'کد را وارد کنید و فایل‌ها را ذخیره کنید';

  @override
  String get homeFooter =>
      'رمزگذاری سرتاسری. بدون حساب، بدون ایمیل، بدون شماره تلفن.';

  @override
  String get settings => 'تنظیمات';

  @override
  String get sendTitle => 'ارسال فایل';

  @override
  String get sendAddFiles => 'افزودن فایل';

  @override
  String get sendEmpty => 'هنوز چیزی انتخاب نشده است';

  @override
  String get sendEmptyHint =>
      'فایل‌هایی را که می‌خواهید بفرستید اضافه کنید. گیرنده دقیقا همین‌ها را دریافت می‌کند، نه چیز دیگری.';

  @override
  String get sendStrongCode => 'کد قوی‌تر';

  @override
  String get sendStrongCodeHint =>
      'سه کلمه به جای دو کلمه: حدس زدن آن بسیار سخت‌تر است';

  @override
  String get sendCreateCode => 'ساخت کد';

  @override
  String get sendCounting => 'در حال شمارش…';

  @override
  String get sendRemove => 'حذف';

  @override
  String get sendPreparing => 'در حال آماده‌سازی فایل‌ها…';

  @override
  String get sendAddFailed =>
      'افزودن فایل‌ها ممکن نشد. دوباره امتحان کنید. اگر باز هم پیش آمد، بررسی کنید که روی این دستگاه فضای خالی کافی هست، یا فایل‌ها را از جای دیگری انتخاب کنید.';

  @override
  String get sendYourCode => 'کد شما';

  @override
  String get sendCodeHint =>
      'در دستگاه دیگر، TotalDrop را باز کنید، روی دریافت بزنید و این کد را وارد کنید.';

  @override
  String get sendWaiting => 'در انتظار گیرنده…';

  @override
  String get sendCopy => 'کپی';

  @override
  String get sendCopied => 'کد کپی شد';

  @override
  String get sendShare => 'هم‌رسانی';

  @override
  String sendShareText(String code) {
    return 'فایل‌های من را با TotalDrop دریافت کن. کد: $code';
  }

  @override
  String get sendSending => 'در حال ارسال';

  @override
  String get sendDone => 'ارسال و تأیید شد';

  @override
  String sendDoneBody(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'هر $countString فایل سالم رسیدند.',
      one: 'فایل سالم رسید.',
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
      other: '$countString فایل سالم نرسیدند و دور ریخته شدند.',
      one: 'یک فایل سالم نرسید و دور ریخته شد.',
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
      other: '$countString مورد',
    );
    return '$_temp0 · $size';
  }

  @override
  String get receiveTitle => 'دریافت فایل';

  @override
  String get receiveCodeLabel => 'کد';

  @override
  String get receiveCodeHint => '7-harbor-rocket';

  @override
  String get receiveCodeHelp => 'کد را از فرستنده بخواهید.';

  @override
  String get receiveCodeInvalid =>
      'این شبیه کد نیست. کد با یک عدد شروع می‌شود و پس از آن دو یا سه کلمه می‌آید.';

  @override
  String get receivePaste => 'جای‌گذاری';

  @override
  String get receiveConnect => 'اتصال';

  @override
  String get receiveConnecting => 'در حال اتصال امن…';

  @override
  String get receiveOffer => 'فایل‌های ورودی';

  @override
  String receiveOfferSummary(int files, String size) {
    final intl.NumberFormat filesNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String filesString = filesNumberFormat.format(files);

    String _temp0 = intl.Intl.pluralLogic(
      files,
      locale: localeName,
      other: '$filesString فایل',
    );
    return '$_temp0 · $size';
  }

  @override
  String receiveAndMore(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return 'و $countString مورد دیگر';
  }

  @override
  String receiveSaveTo(String folder) {
    return 'در $folder ذخیره شد';
  }

  @override
  String get receiveAccept => 'پذیرفتن';

  @override
  String get receiveDecline => 'رد کردن';

  @override
  String get receiveDeclined => 'فایل‌ها را رد کردید.';

  @override
  String get receiveReceiving => 'در حال دریافت';

  @override
  String get receiveDone => 'دریافت و تأیید شد';

  @override
  String get verificationTitle => 'کلمات تأیید';

  @override
  String get verificationHint =>
      'طرف مقابل همین چهار کلمه را می‌بیند. اگر متفاوت بودند، متوقف شوید.';

  @override
  String get sameNetworkNote =>
      'از طریق اینترنت کار می‌کند. وقتی دستگاه‌ها نتوانند مستقیما به هم برسند، انتقال رمزگذاری‌شده از سرور رله می‌گذرد که نمی‌تواند آن را بخواند.';

  @override
  String get done => 'تمام';

  @override
  String get tryAgain => 'تلاش دوباره';

  @override
  String get cancel => 'لغو';

  @override
  String get cancelTransferTitle => 'این انتقال متوقف شود؟';

  @override
  String get cancelTransferBody =>
      'به طرف مقابل اطلاع داده می‌شود که انتقال متوقف شد.';

  @override
  String get keepGoing => 'ادامه';

  @override
  String get stop => 'توقف';

  @override
  String get moreInfo => 'جزئیات';

  @override
  String get errorWrongCode =>
      'کد مطابقت نداشت. یا اشتباه تایپ شده، یا کسی تلاش کرده انتقال را رهگیری کند. چیزی ارسال نشد. با یک کد جدید دوباره شروع کنید.';

  @override
  String get errorPeerLeft => 'طرف مقابل پیش از پایان انتقال خارج شد.';

  @override
  String get errorDeclined => 'گیرنده فایل‌ها را رد کرد.';

  @override
  String get errorCancelled => 'طرف مقابل انتقال را متوقف کرد.';

  @override
  String get errorStopped => 'در این دستگاه متوقف شد.';

  @override
  String get errorInvalidCode => 'این کد معتبر نیست.';

  @override
  String get errorServer =>
      'دسترسی به سرور TotalDrop ممکن نشد. اتصال اینترنت خود را بررسی کنید.';

  @override
  String get errorCodeNotInUse =>
      'این کد در حال استفاده نیست: اشتباه تایپ شده، منقضی شده یا قبلا استفاده شده است. از فرستنده یک کد جدید بخواهید.';

  @override
  String get errorCodeExpired =>
      'کد پیش از آنکه کسی از آن استفاده کند منقضی شد. برای گرفتن کد جدید دوباره ارسال کنید.';

  @override
  String get errorBadServer =>
      'نشانی سرور معتبر نیست. باید با wss:// شروع شود.';

  @override
  String get errorRateLimited =>
      'تلاش‌ها بیش از حد پیاپی است؛ لحظه‌ای صبر کنید و دوباره امتحان کنید.';

  @override
  String get errorConnect =>
      'اتصال به دستگاه دیگر ممکن نشد. مطمئن شوید هر دو دستگاه آنلاین هستند و دوباره تلاش کنید.';

  @override
  String get errorInvalidOffer =>
      'پیشنهاد یک قاعده امنیتی را نقض کرد، بنابراین رد شد.';

  @override
  String get errorStorage => 'یک فایل خوانده یا ذخیره نشد.';

  @override
  String get errorOther => 'مشکلی پیش آمد.';

  @override
  String get causeTimedOut =>
      'اتصال دیگر پاسخ نمی‌دهد. شاید یکی از دستگاه‌ها شبکه را از دست داده یا به حالت خواب رفته باشد.';

  @override
  String get causeConnectionLost => 'اتصال با دستگاه دیگر قطع شد.';

  @override
  String get causeNoRoute =>
      'هیچ راهی برای رسیدن به دستگاه دیگر جواب نداد، نه مستقیم و نه از طریق سرور رله.';

  @override
  String get causeRelay =>
      'دسترسی به سرور رله ممکن نشد یا سرور رله تنظیم نشده است، یا دو دستگاه از یک سرور رله استفاده نمی‌کنند.';

  @override
  String get causeProtocol =>
      'دستگاه دیگر چیزی فرستاد که این نسخه آن را نمی‌فهمد. به‌روزرسانی TotalDrop در هر دو دستگاه ممکن است کمک کند.';

  @override
  String get causeDiskFull => 'فضای خالی کافی در این دستگاه نیست.';

  @override
  String get causeNoPermission =>
      'TotalDrop اجازه خواندن یا نوشتن فایل یا پوشه‌ای را که لازم دارد ندارد.';

  @override
  String get causeNotFound =>
      'یک فایل یا پوشه پیدا نشد. شاید جابه‌جا یا حذف شده باشد.';

  @override
  String get causeReadOnly => 'پوشه روی دیسکی است که نمی‌توان روی آن نوشت.';

  @override
  String get causeFileChanged =>
      'یک فایل هنگام ارسال تغییر کرد. پس از ذخیره شدن، دوباره آن را بفرستید.';

  @override
  String get technicalDetail =>
      'پیام فنی به انگلیسی، برای افزودن هنگام گزارش مشکل:';

  @override
  String get settingsServer => 'سرور هماهنگی';

  @override
  String get settingsServerHelp =>
      'به دو دستگاه با کد یکسان کمک می‌کند یکدیگر را پیدا کنند. هرگز فایل‌ها یا کلیدهای شما را نمی‌بیند.';

  @override
  String get settingsServerReset => 'استفاده از پیش‌فرض';

  @override
  String get settingsServerInvalid => 'باید با wss:// شروع شود';

  @override
  String get settingsSave => 'ذخیره';

  @override
  String get settingsAbout => 'درباره';

  @override
  String get settingsAboutBody =>
      'TotalDrop رایگان و متن‌باز است و با کمک‌های مالی اداره می‌شود. مجوز GPL-3.0-or-later.';

  @override
  String get settingsPrivacy => 'حریم خصوصی';

  @override
  String get settingsPrivacyBody =>
      'سرور هماهنگی، سرور رله و سرور STUN شرکت Cloudflare نشانی IP شما را می‌بینند، و وقتی مستقیم وصل می‌شوید دستگاه دیگر هم آن را می‌بیند (مگر اینکه حالت حریم خصوصی روشن باشد). هیچ‌کدام نام فایلها، محتوا یا کلیدها را نمی‌بینند. سرورهای ما خودشان هیچ گزارشی نگه نمی‌دارند، اما Cloudflare که آن‌ها را اجرا می‌کند، نمونه‌ای از درخواست‌ها را همراه با نشانی‌های IP به مدت دست‌کم 31 روز نگه می‌دارد. فایل‌ها هر وقت ممکن باشد مستقیما بین دستگاه‌ها جابجا می‌شوند و در غیر این صورت از سرور رله می‌گذرند؛ در هر دو حالت رمزگذاری سرتاسری دارند.';

  @override
  String get privacyMode => 'پنهان کردن نشانی من از دستگاه دیگر';

  @override
  String get privacyModeHint =>
      'حالت حریم خصوصی: همه چیز از سرور رله می‌گذرد، بنابراین دستگاه دیگر هرگز نشانی IP شما را نمی‌فهمد. کندتر است و دستگاه دیگر باید از همان سرور رله استفاده کند (سرور پیش‌فرض همین است).';

  @override
  String get privacyModeConfirmTitle => 'حالت حریم خصوصی روشن شود؟';

  @override
  String get privacyModeConfirmBody =>
      'انتقال‌ها کندتر می‌شوند، چون هیچ چیز مستقیما بین دستگاه‌ها جابجا نمی‌شود. سرور هماهنگی و سرور رله همچنان نشانی IP شما را می‌بینند؛ ولی هرگز فایل‌ها یا کلیدهای شما را نمی‌بینند.';

  @override
  String get privacyModeTurnOn => 'روشن کردن';

  @override
  String settingsVersion(String version) {
    return 'نسخه $version';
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
      'این ترجمه در حال بازبینی است. در GitHub به بهتر شدن آن کمک کنید.';

  @override
  String get settingsWordsEnglish =>
      'کدها و کلمات تأیید در همه زبان‌ها انگلیسی می‌مانند تا دو دستگاه با زبان‌های متفاوت همان کلمات را نشان دهند.';

  @override
  String get sendDropHere => 'فایل‌ها را اینجا رها کنید';

  @override
  String get sendDropHint => 'می‌توانید فایل‌ها را به این پنجره هم بکشید.';

  @override
  String get keepAwakeReason => 'TotalDrop در حال ارسال یا دریافت فایل است';

  @override
  String get sendQrHint => 'یا این کد را با دوربین دستگاه دیگر اسکن کنید.';

  @override
  String get sendWaitingAccept =>
      'کلمات را بررسی کنید، سپس منتظر بمانید تا گیرنده بپذیرد.';

  @override
  String get receiveFromImage => 'خواندن QR از تصویر';

  @override
  String get receiveQrNotFound => 'در این تصویر کد TotalDrop وجود ندارد.';

  @override
  String get pickTitle => 'فایل‌های مورد نظر برای ارسال را انتخاب کنید';

  @override
  String get pickImageTitle => 'تصویری با کد QR انتخاب کنید';

  @override
  String get openFolder => 'باز کردن پوشه';

  @override
  String get back => 'برگشت';

  @override
  String get codeSuggestions => 'پیشنهادها';

  @override
  String progressPercent(int percent) {
    final intl.NumberFormat percentNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String percentString = percentNumberFormat.format(percent);

    return '$percentString٪';
  }

  @override
  String get editUndo => 'واگرد';

  @override
  String get editRedo => 'ازنو';

  @override
  String get editCut => 'برش';

  @override
  String get editCopy => 'کپی';

  @override
  String get editPaste => 'چسباندن';

  @override
  String get editDelete => 'حذف';

  @override
  String get editSelectAll => 'انتخاب همه';

  @override
  String get transferNoticeChannel => 'انتقال‌ها';

  @override
  String get transferNoticeSending => 'در حال ارسال با TotalDrop';

  @override
  String get transferNoticeReceiving => 'در حال دریافت با TotalDrop';

  @override
  String get transferNoticeBody =>
      'هنگام استفاده از برنامه‌های دیگر ادامه می‌یابد.';

  @override
  String get shareBusy =>
      'یک انتقال هنوز در جریان است. صبر کنید تمام شود یا آن را متوقف کنید، سپس دوباره هم‌رسانی کنید.';

  @override
  String get linkBusy =>
      'کاری را که روی صفحه است تمام یا متوقف کنید، سپس پیوند را دوباره باز کنید.';

  @override
  String shareSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count مورد هم‌رسانی‌شده خوانده نشدند و کنار گذاشته شدند.',
      one: 'یک مورد هم‌رسانی‌شده خوانده نشد و کنار گذاشته شد.',
    );
    return '$_temp0';
  }

  @override
  String get desktopGenericName => 'انتقال فایل';

  @override
  String get desktopComment =>
      'فایل‌ها را مستقیم به دستگاهی دیگر بفرستید، با رمزگذاری سرتاسری';

  @override
  String get desktopKeywords => 'ارسال;دریافت;اشتراک;انتقال;فایل;';

  @override
  String get desktopSendWith => 'ارسال با TotalDrop';

  @override
  String get metainfoSummary => 'فایل‌ها را مستقیم به دستگاهی دیگر بفرستید';

  @override
  String get metainfoAbout =>
      'TotalDrop فایل‌ها و پوشه‌ها را با رمزگذاری سرتاسری از یک دستگاه به دستگاه دیگر می‌فرستد. فایل‌ها را انتخاب کنید، یک کد کوتاه یا کد QR را به اشتراک بگذارید تا دستگاه دیگر آن‌ها را دریافت کند. بدون حساب کاربری، ایمیل یا شماره تلفن.';

  @override
  String get metainfoVerified =>
      'هر فایل هنگام رسیدن بررسی می‌شود؛ فایل‌های آسیب‌دیده کنار گذاشته می‌شوند';

  @override
  String get metainfoWords =>
      'چهار کلمهٔ تأیید نشان می‌دهد که کسی در میانه نیست';

  @override
  String get metainfoTheme =>
      'از پوستهٔ میزکار شما پیروی می‌کند: Plasma، Hyprland، Omarchy، GNOME';

  @override
  String get metainfoOnePackage =>
      'هر بار فقط از یک بسته Linux استفاده کنید. Flatpak و بسته .pkg، .deb یا .rpm یک نام مشترک دارند، پس وقتی یکی باز است، اجرای دیگری به‌جای باز کردن پنجره دوم، پنجره باز را جلو می‌آورد.';

  @override
  String get otherPackageFlatpak =>
      'TotalDrop از قبل از Flatpak باز است، پس همان پنجره جلو آورده شد. هر بار فقط از یک بسته استفاده کنید: برای باز کردن این یکی، از آن پنجره خارج شوید.';

  @override
  String get otherPackageSystem =>
      'TotalDrop از قبل از بسته .pkg، .deb یا .rpm باز است، پس همان پنجره جلو آورده شد. هر بار فقط از یک بسته استفاده کنید: برای باز کردن این یکی، از آن پنجره خارج شوید.';

  @override
  String get sendFlatpakUnreadable =>
      'برخی موارد از Flatpak خوانده نمی‌شوند. آن‌ها را با «افزودن فایل» انتخاب کنید، یا این پنجره را ببندید و دوباره امتحان کنید.';

  @override
  String get sendText => 'ارسال متن';

  @override
  String get sendTextHint =>
      'متنی را که می‌خواهید بفرستید بنویسید یا جای‌گذاری کنید';

  @override
  String sendTextTooLong(String size) {
    return 'متن حداکثر می‌تواند $size باشد. متن بلندتر را به‌صورت فایل بفرستید.';
  }

  @override
  String get sendTextDone => 'متن سالم رسید.';

  @override
  String get sendClipboard => 'ارسال محتوای کلیپ‌بورد';

  @override
  String get sendClipboardEmpty => 'در کلیپ‌بورد متنی نیست.';

  @override
  String get receiveOfferText => 'متن ورودی';

  @override
  String get receiveOfferTextNote =>
      'متن اینجا نمایش داده می‌شود و ذخیره نمی‌شود.';

  @override
  String get receiveTextDone => 'متن دریافت و تأیید شد';

  @override
  String get receiveTextDeclined => 'متن را رد کردید.';

  @override
  String get receiveTextHidden =>
      'متن نویسه‌های پنهان دارد که به‌صورت U+… نمایش داده می‌شوند. با کپی کردن، متن دقیقاً همان‌طور که رسیده کپی می‌شود.';

  @override
  String get sendTextHidden =>
      'متن نویسه‌های پنهانی مانند نشانه‌های جهت دارد. این نویسه‌ها هم همراه متن فرستاده می‌شوند.';

  @override
  String get sendClipboardKept =>
      'متن نوشته‌شده حفظ شد و از کلیپ‌بورد استفاده نشد.';

  @override
  String get sendClipboardFilesKept =>
      'فایل‌های انتخاب‌شده حفظ شدند و از کلیپ‌بورد استفاده نشد.';

  @override
  String get sendTextShortened =>
      'فقط ابتدای متن نشان داده می‌شود؛ همهٔ آن فرستاده می‌شود.';

  @override
  String get receiveTextShortened =>
      'فقط ابتدای متن نشان داده می‌شود. «کپی متن» همهٔ آن را کپی می‌کند.';

  @override
  String get copyText => 'کپی متن';

  @override
  String get textCopied => 'متن کپی شد';

  @override
  String get errorTextDamaged =>
      'متن سالم نرسید، برای همین نمایش داده نمی‌شود.';

  @override
  String get setupBackgroundTitle => 'ادامه انتقال‌ها در پس‌زمینه';

  @override
  String get setupBackgroundBody =>
      'برای اینکه انتقال هنگام رفتن به برنامه دیگر یا قفل کردن صفحه ادامه پیدا کند، اجازه دهید TotalDrop بدون محدودیت باتری اجرا شود. TotalDrop فقط هنگامی در پس‌زمینه کار می‌کند که انتقالی که خودتان شروع کرده‌اید در جریان باشد.';

  @override
  String get setupBackgroundAllowed =>
      'بهینه‌سازی باتری Android برای TotalDrop خاموش است.';

  @override
  String get setupBackgroundRestricted =>
      'بهینه‌سازی باتری Android برای TotalDrop روشن است: ممکن است انتقال هنگام رفتن به برنامه دیگر متوقف شود.';

  @override
  String get setupBackgroundBattery => 'باز کردن تنظیمات باتری';

  @override
  String get setupBackgroundBatteryHint =>
      'در صفحهٔ اطلاعات برنامهٔ TotalDrop، «باتری» را باز کنید و استفادهٔ بدون محدودیت را مجاز کنید. نام این تنظیمات از گوشی به گوشی فرق دارد.';

  @override
  String setupBackgroundMaker(String maker) {
    return 'گوشی‌های $maker صرفه‌جوی باتری خودشان را دارند';
  }

  @override
  String get setupBackgroundMakerBody =>
      'صرفه‌جوی باتری TotalDrop را هم باز کنید و «بدون محدودیت» را انتخاب کنید. اگر گوشی شروع خودکار دارد، آن را برای TotalDrop روشن کنید.';

  @override
  String get setupBackgroundMakerOpen => 'باز کردن صرفه‌جوی باتری TotalDrop';

  @override
  String get setupBackgroundAutostart => 'باز کردن شروع خودکار';

  @override
  String get setupBackgroundSkip => 'اکنون نه';

  @override
  String get settingsBackground => 'انتقال در پس‌زمینه';

  @override
  String get settingsBackgroundOpen => 'تنظیمات باتری';

  @override
  String get receiveScanQr => 'اسکن کد QR';

  @override
  String get receiveScanQrHint =>
      'دوربین را به سمت کد QR روی صفحهٔ فرستنده بگیرید.';

  @override
  String get receiveCameraDenied =>
      'دسترسی به دوربین مجاز نشد. همچنان می‌توانید کد را بنویسید یا جای‌گذاری کنید.';

  @override
  String get receiveCameraUnavailable =>
      'دوربینی در این دستگاه در دسترس نیست. به جای آن کد را بنویسید یا جای‌گذاری کنید.';

  @override
  String get receiveWith => 'دریافت با TotalDrop';

  @override
  String get shareText => 'هم‌رسانی متن';

  @override
  String get openLink => 'باز کردن پیوند';

  @override
  String get openLinkTitle => 'این پیوند باز شود؟';

  @override
  String get openLinkBody => 'نشانی زیر در مرورگر شما باز می‌شود.';

  @override
  String get openLinkConfirm => 'باز کردن';

  @override
  String get openLinkFailed =>
      'هیچ برنامه‌ای در این دستگاه نتوانست پیوند را باز کند.';

  @override
  String get settingsShortcut => 'میانبر صفحه‌کلید';

  @override
  String get settingsShortcutBody =>
      'TotalDrop را از هر جا با متن آمادهٔ ارسالِ کلیپ‌بورد باز کنید. تا زمانی که کد نسازید چیزی ارسال نمی‌شود.';

  @override
  String get settingsShortcutUnset => 'تنظیم‌نشده';

  @override
  String get settingsShortcutSet => 'تنظیم میانبر';

  @override
  String get settingsShortcutChange => 'تغییر میانبر';

  @override
  String get settingsShortcutManual =>
      'این میزکار میانبرهای برنامه را از اینجا تنظیم نمی‌کند. در تنظیمات میزکار یا مدیر پنجره، کلیدی را به این فرمان اختصاص دهید:';

  @override
  String get errorRelayLimitExceeded =>
      'این انتقال از سقف حجم سرور رلهٔ میزبانی‌شده بیشتر است. برای انتقال مستقیم حالت حریم خصوصی را خاموش کنید یا از رلهٔ خودمیزبان استفاده کنید.';

  @override
  String get settingsLicenses => 'مجوزهای متن‌باز';
}
