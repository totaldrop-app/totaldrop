// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Ukrainian (`uk`).
class AppLocalizationsUk extends AppLocalizations {
  AppLocalizationsUk([String locale = 'uk']) : super(locale);

  @override
  String get appTagline => 'Будь-який файл, будь-кому, будь-куди.';

  @override
  String get homeSendTitle => 'Надіслати';

  @override
  String get homeSendBody => 'Виберіть файли й поділіться коротким кодом';

  @override
  String get homeReceiveTitle => 'Отримати';

  @override
  String get homeReceiveBody => 'Введіть код і збережіть файли';

  @override
  String get homeFooter =>
      'Наскрізне шифрування. Без облікового запису, пошти й номера телефону.';

  @override
  String get settings => 'Налаштування';

  @override
  String get sendTitle => 'Надсилання файлів';

  @override
  String get sendAddFiles => 'Додати файли';

  @override
  String get sendEmpty => 'Ще нічого не вибрано';

  @override
  String get sendEmptyHint =>
      'Додайте файли, які хочете надіслати. Отримувач отримає саме їх і нічого більше.';

  @override
  String get sendStrongCode => 'Надійніший код';

  @override
  String get sendStrongCodeHint =>
      'Три слова замість двох: вгадати набагато важче';

  @override
  String get sendCreateCode => 'Створити код';

  @override
  String get sendCounting => 'Підрахунок…';

  @override
  String get sendRemove => 'Прибрати';

  @override
  String get sendPreparing => 'Підготовка файлів…';

  @override
  String get sendAddFailed =>
      'Не вдалося додати файли. Спробуйте ще раз. Якщо це повториться, перевірте, чи достатньо вільного місця на цьому пристрої, або виберіть файли в іншому місці.';

  @override
  String get sendYourCode => 'Ваш код';

  @override
  String get sendCodeHint =>
      'На іншому пристрої відкрийте TotalDrop, торкніться «Отримати» і введіть цей код.';

  @override
  String get sendWaiting => 'Очікування отримувача…';

  @override
  String get sendCopy => 'Копіювати';

  @override
  String get sendCopied => 'Код скопійовано';

  @override
  String get sendShare => 'Поділитися';

  @override
  String sendShareText(String code) {
    return 'Отримай мої файли через TotalDrop. Код: $code';
  }

  @override
  String get sendSending => 'Надсилання';

  @override
  String get sendDone => 'Надіслано й перевірено';

  @override
  String sendDoneBody(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Усі $countString файлу доставлено без пошкоджень.',
      many: 'Усі $countString файлів доставлено без пошкоджень.',
      few: 'Усі $countString файли доставлено без пошкоджень.',
      one: '$countString файл доставлено без пошкоджень.',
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
      other: '$countString файлу не дійшли цілими, їх видалено.',
      many: '$countString файлів не дійшли цілими, їх видалено.',
      few: '$countString файли не дійшли цілими, їх видалено.',
      one: '$countString файл не дійшов цілим, його видалено.',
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
      other: '$countString елемента',
      many: '$countString елементів',
      few: '$countString елементи',
      one: '$countString елемент',
    );
    return '$_temp0 · $size';
  }

  @override
  String get receiveTitle => 'Отримання файлів';

  @override
  String get receiveCodeLabel => 'Код';

  @override
  String get receiveCodeHint => '7-harbor-rocket';

  @override
  String get receiveCodeHelp => 'Попросіть код у відправника.';

  @override
  String get receiveCodeInvalid =>
      'Це не схоже на код. Код починається з числа, за яким ідуть два або три слова.';

  @override
  String get receivePaste => 'Вставити';

  @override
  String get receiveConnect => 'Підключитися';

  @override
  String get receiveConnecting => 'Безпечне підключення…';

  @override
  String get receiveOffer => 'Вхідні файли';

  @override
  String receiveOfferSummary(int files, String size) {
    final intl.NumberFormat filesNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String filesString = filesNumberFormat.format(files);

    String _temp0 = intl.Intl.pluralLogic(
      files,
      locale: localeName,
      other: '$filesString файлу',
      many: '$filesString файлів',
      few: '$filesString файли',
      one: '$filesString файл',
    );
    return '$_temp0 · $size';
  }

  @override
  String receiveAndMore(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return 'і ще $countString';
  }

  @override
  String receiveSaveTo(String folder) {
    return 'Збережено в $folder';
  }

  @override
  String get receiveAccept => 'Прийняти';

  @override
  String get receiveDecline => 'Відхилити';

  @override
  String get receiveDeclined => 'Ви відхилили файли.';

  @override
  String get receiveReceiving => 'Отримання';

  @override
  String get receiveDone => 'Отримано й перевірено';

  @override
  String get verificationTitle => 'Слова перевірки';

  @override
  String get verificationHint =>
      'Інша людина бачить ті самі чотири слова. Якщо вони відрізняються, зупиніться.';

  @override
  String get sameNetworkNote =>
      'Працює через інтернет. Якщо пристрої не можуть з\'єднатися напряму, зашифрована передача йде через ретранслятор, який не може її прочитати.';

  @override
  String get done => 'Готово';

  @override
  String get tryAgain => 'Спробувати знову';

  @override
  String get cancel => 'Скасувати';

  @override
  String get cancelTransferTitle => 'Зупинити передачу?';

  @override
  String get cancelTransferBody =>
      'Іншій стороні повідомлять, що передачу зупинено.';

  @override
  String get keepGoing => 'Продовжити';

  @override
  String get stop => 'Зупинити';

  @override
  String get moreInfo => 'Докладніше';

  @override
  String get errorWrongCode =>
      'Код не збігся. Його введено з помилкою, або хтось намагався перехопити передачу. Нічого не надіслано. Почніть знову з новим кодом.';

  @override
  String get errorPeerLeft => 'Інша сторона вийшла до завершення передачі.';

  @override
  String get errorDeclined => 'Отримувач відхилив файли.';

  @override
  String get errorCancelled => 'Інша сторона зупинила передачу.';

  @override
  String get errorStopped => 'Зупинено на цьому пристрої.';

  @override
  String get errorInvalidCode => 'Цей код недійсний.';

  @override
  String get errorServer =>
      'Не вдалося зв\'язатися із сервером TotalDrop. Перевірте підключення до інтернету.';

  @override
  String get errorCodeNotInUse =>
      'Цей код не використовується: його введено з помилкою, термін його дії минув або його вже використано. Попросіть у відправника новий.';

  @override
  String get errorCodeExpired =>
      'Термін дії коду минув, а ним так ніхто й не скористався. Надішліть ще раз, щоб отримати новий код.';

  @override
  String get errorBadServer =>
      'Неправильна адреса сервера. Вона має починатися з wss://.';

  @override
  String get errorRateLimited =>
      'Занадто часті спроби; зачекайте трохи й спробуйте знову.';

  @override
  String get errorConnect =>
      'Не вдалося підключитися до іншого пристрою. Переконайтеся, що обидва пристрої в мережі, і спробуйте знову.';

  @override
  String get errorInvalidOffer =>
      'Пропозиція порушила правило безпеки, тому її відхилено.';

  @override
  String get errorStorage => 'Не вдалося прочитати або зберегти файл.';

  @override
  String get errorOther => 'Щось пішло не так.';

  @override
  String get causeTimedOut =>
      'З\'єднання перестало відповідати. Можливо, один із пристроїв втратив мережу або перейшов у режим сну.';

  @override
  String get causeConnectionLost => 'З\'єднання з іншим пристроєм обірвалося.';

  @override
  String get causeNoRoute =>
      'До іншого пристрою не вдалося дістатися ні напряму, ні через ретранслятор.';

  @override
  String get causeRelay =>
      'Ретранслятор недоступний або не налаштований, або пристрої використовують різні ретранслятори.';

  @override
  String get causeProtocol =>
      'Інший пристрій надіслав те, чого ця версія не розуміє. Може допомогти оновлення TotalDrop на обох пристроях.';

  @override
  String get causeDiskFull => 'На цьому пристрої бракує вільного місця.';

  @override
  String get causeNoPermission =>
      'TotalDrop не має дозволу читати або записувати потрібний файл чи теку.';

  @override
  String get causeNotFound =>
      'Файл або теку не знайдено. Можливо, їх перемістили або видалили.';

  @override
  String get causeReadOnly =>
      'Тека розташована на диску, на який не можна записувати.';

  @override
  String get causeFileChanged =>
      'Файл змінився під час надсилання. Надішліть його знову після збереження.';

  @override
  String get technicalDetail =>
      'Технічне повідомлення англійською, щоб додати його, коли повідомляєте про проблему:';

  @override
  String get settingsServer => 'Сервер зустрічі';

  @override
  String get settingsServerHelp =>
      'Допомагає двом пристроям з однаковим кодом знайти одне одного. Він ніколи не бачить ваших файлів і ключів.';

  @override
  String get settingsServerReset => 'Використовувати типовий';

  @override
  String get settingsServerInvalid => 'Має починатися з wss://';

  @override
  String get settingsSave => 'Зберегти';

  @override
  String get settingsAbout => 'Про застосунок';

  @override
  String get settingsAboutBody =>
      'TotalDrop — безкоштовний застосунок з відкритим кодом, який існує на пожертви. Ліцензія GPL-3.0-or-later.';

  @override
  String get settingsPrivacy => 'Конфіденційність';

  @override
  String get settingsPrivacyBody =>
      'Сервер зустрічі, ретранслятор і STUN-сервер Cloudflare бачать вашу IP-адресу, як і інший пристрій під час прямого з\'єднання (якщо не ввімкнено режим конфіденційності). Ніхто з них не бачить назв файлів, їхнього вмісту чи ключів. Наші сервери не ведуть власних журналів, але Cloudflare, який їх обслуговує, зберігає вибірку запитів з IP-адресами щонайменше 31 день. Файли йдуть напряму між пристроями, коли це можливо, а інакше через ретранслятор; в обох випадках вони наскрізно зашифровані.';

  @override
  String get privacyMode => 'Приховувати мою адресу від іншого пристрою';

  @override
  String get privacyModeHint =>
      'Режим конфіденційності: усе йде через ретранслятор, тож інший пристрій ніколи не дізнається вашої IP-адреси. Це повільніше, і інший пристрій має використовувати той самий ретранслятор (типовий підходить).';

  @override
  String get privacyModeConfirmTitle => 'Увімкнути режим конфіденційності?';

  @override
  String get privacyModeConfirmBody =>
      'Передача буде повільнішою, бо нічого не йде напряму між пристроями. Сервер зустрічі й ретранслятор і далі бачать вашу IP-адресу, але ніколи не бачать ваших файлів і ключів.';

  @override
  String get privacyModeTurnOn => 'Увімкнути';

  @override
  String settingsVersion(String version) {
    return 'Версія $version';
  }

  @override
  String sizeBytes(String value) {
    return '$value Б';
  }

  @override
  String sizeKB(String value) {
    return '$value кБ';
  }

  @override
  String sizeMB(String value) {
    return '$value МБ';
  }

  @override
  String sizeGB(String value) {
    return '$value ГБ';
  }

  @override
  String sizeTB(String value) {
    return '$value ТБ';
  }

  @override
  String sizePB(String value) {
    return '$value ПБ';
  }

  @override
  String get draftTranslation =>
      'Цей переклад перевіряється. Допоможіть покращити його на GitHub.';

  @override
  String get settingsWordsEnglish =>
      'Коди та слова перевірки завжди англійською, щоб два пристрої з різними мовами показували однакові слова.';

  @override
  String get sendDropHere => 'Перетягніть файли сюди';

  @override
  String get sendDropHint => 'Файли також можна перетягнути в це вікно.';

  @override
  String get keepAwakeReason => 'TotalDrop надсилає або отримує файли';

  @override
  String get sendQrHint => 'Або відскануйте цей код камерою іншого пристрою.';

  @override
  String get sendWaitingAccept =>
      'Звірте слова й зачекайте, поки отримувач прийме файли.';

  @override
  String get receiveFromImage => 'Зчитати QR-код із зображення';

  @override
  String get receiveQrNotFound => 'На цьому зображенні немає коду TotalDrop.';

  @override
  String get pickTitle => 'Виберіть файли для надсилання';

  @override
  String get pickImageTitle => 'Виберіть зображення з QR-кодом';

  @override
  String get openFolder => 'Відкрити папку';

  @override
  String get back => 'Назад';

  @override
  String get codeSuggestions => 'Підказки';

  @override
  String progressPercent(int percent) {
    final intl.NumberFormat percentNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String percentString = percentNumberFormat.format(percent);

    return '$percentString%';
  }

  @override
  String get editUndo => 'Скасувати';

  @override
  String get editRedo => 'Повторити';

  @override
  String get editCut => 'Вирізати';

  @override
  String get editCopy => 'Копіювати';

  @override
  String get editPaste => 'Вставити';

  @override
  String get editDelete => 'Видалити';

  @override
  String get editSelectAll => 'Виділити все';

  @override
  String get transferNoticeChannel => 'Передавання';

  @override
  String get transferNoticeSending => 'Надсилання через TotalDrop';

  @override
  String get transferNoticeReceiving => 'Отримання через TotalDrop';

  @override
  String get transferNoticeBody =>
      'Триває, поки ви користуєтеся іншими застосунками.';

  @override
  String get shareBusy =>
      'Передавання ще триває. Дочекайтеся його завершення або зупиніть його, а потім поділіться знову.';

  @override
  String get linkBusy =>
      'Завершіть або зупиніть те, що на екрані, а потім знову відкрийте посилання.';

  @override
  String shareSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count переданого елемента не вдалося прочитати, їх пропущено.',
      many: '$count переданих елементів не вдалося прочитати, їх пропущено.',
      few: '$count передані елементи не вдалося прочитати, їх пропущено.',
      one: '$count переданий елемент не вдалося прочитати, його пропущено.',
    );
    return '$_temp0';
  }

  @override
  String get desktopGenericName => 'Передавання файлів';

  @override
  String get desktopComment =>
      'Надсилайте файли безпосередньо на інший пристрій з наскрізним шифруванням';

  @override
  String get desktopKeywords => 'надіслати;отримати;поділитися;передати;файли;';

  @override
  String get desktopSendWith => 'Надіслати через TotalDrop';

  @override
  String get metainfoSummary =>
      'Надсилайте файли безпосередньо на інший пристрій';

  @override
  String get metainfoAbout =>
      'TotalDrop надсилає файли й теки з одного пристрою на інший із наскрізним шифруванням. Виберіть файли, поділіться коротким кодом або QR-кодом, і інший пристрій їх отримає. Без облікового запису, пошти й номера телефону.';

  @override
  String get metainfoVerified =>
      'Кожен файл перевіряється після отримання; пошкоджені файли відкидаються';

  @override
  String get metainfoWords =>
      'Чотири слова перевірки показують, що посередині нікого немає';

  @override
  String get metainfoTheme =>
      'Дотримується теми вашої стільниці: Plasma, Hyprland, Omarchy, GNOME';

  @override
  String get metainfoOnePackage =>
      'Використовуйте одночасно лише один пакет для Linux. Flatpak і пакет .pkg, .deb чи .rpm мають спільне ім\'я, тож поки один відкритий, запуск іншого виводить відкрите вікно на передній план, а не відкриває друге.';

  @override
  String get otherPackageFlatpak =>
      'TotalDrop уже відкрито з Flatpak, тож те вікно виведено на передній план. Використовуйте одночасно лише один пакет: закрийте те вікно, щоб відкрити цей.';

  @override
  String get otherPackageSystem =>
      'TotalDrop уже відкрито з пакета .pkg, .deb чи .rpm, тож те вікно виведено на передній план. Використовуйте одночасно лише один пакет: закрийте те вікно, щоб відкрити цей.';

  @override
  String get sendFlatpakUnreadable =>
      'Деякі елементи не вдається прочитати з Flatpak. Виберіть їх через «Додати файли» або закрийте це вікно й спробуйте ще раз.';

  @override
  String get sendText => 'Надіслати текст';

  @override
  String get sendTextHint => 'Введіть або вставте текст для надсилання';

  @override
  String sendTextTooLong(String size) {
    return 'Текст може займати щонайбільше $size. Довший надішліть файлом.';
  }

  @override
  String get sendTextDone => 'Текст надійшов цілим.';

  @override
  String get sendClipboard => 'Надіслати буфер обміну';

  @override
  String get sendClipboardEmpty => 'У буфері обміну немає тексту.';

  @override
  String get receiveOfferText => 'Вхідний текст';

  @override
  String get receiveOfferTextNote => 'Текст показано тут, його не збережено.';

  @override
  String get receiveTextDone => 'Текст отримано й перевірено';

  @override
  String get receiveTextDeclined => 'Ви відхилили текст.';

  @override
  String get receiveTextHidden =>
      'У тексті є приховані символи, їх показано як U+…. Під час копіювання ви отримаєте текст саме таким, яким він надійшов.';

  @override
  String get sendTextHidden =>
      'У тексті є приховані символи, наприклад знаки напрямку. Вони надсилаються разом із ним.';

  @override
  String get sendClipboardKept =>
      'Уже набраний текст збережено, буфер обміну не використано.';

  @override
  String get sendClipboardFilesKept =>
      'Уже вибрані файли збережено, буфер обміну не використано.';

  @override
  String get sendTextShortened =>
      'Показано лише початок тексту, надіслано буде весь текст.';

  @override
  String get receiveTextShortened =>
      'Показано лише початок тексту. «Копіювати текст» копіює його повністю.';

  @override
  String get copyText => 'Копіювати текст';

  @override
  String get textCopied => 'Текст скопійовано';

  @override
  String get errorTextDamaged =>
      'Текст надійшов не цілим, тому його не показано.';

  @override
  String get setupBackgroundTitle => 'Передавання триває у фоні';

  @override
  String get setupBackgroundBody =>
      'Щоб передавання тривало, коли ви перемикаєтеся на іншу програму чи блокуєте екран, дозвольте TotalDrop працювати без обмежень батареї. TotalDrop працює у фоні лише під час передавання, яке ви почали самі.';

  @override
  String get setupBackgroundAllowed =>
      'Оптимізацію батареї Android для TotalDrop вимкнено.';

  @override
  String get setupBackgroundRestricted =>
      'Оптимізацію батареї Android для TotalDrop увімкнено: передавання може зупинитися, коли ви перемикаєтеся на іншу програму.';

  @override
  String get setupBackgroundBattery => 'Відкрити налаштування батареї';

  @override
  String get setupBackgroundBatteryHint =>
      'На сторінці інформації про застосунок TotalDrop відкрийте «Батарея» й дозвольте роботу без обмежень. Назви цих налаштувань на різних телефонах різні.';

  @override
  String setupBackgroundMaker(String maker) {
    return 'Телефони $maker мають власне енергозбереження';
  }

  @override
  String get setupBackgroundMakerBody =>
      'Відкрийте також енергозбереження для TotalDrop і виберіть «Без обмежень». Якщо на телефоні є автозапуск, увімкніть його для TotalDrop.';

  @override
  String get setupBackgroundMakerOpen => 'Відкрити енергозбереження TotalDrop';

  @override
  String get setupBackgroundAutostart => 'Відкрити автозапуск';

  @override
  String get setupBackgroundSkip => 'Не зараз';

  @override
  String get settingsBackground => 'Передавання у фоні';

  @override
  String get settingsBackgroundOpen => 'Налаштування батареї';

  @override
  String get receiveScanQr => 'Сканувати QR-код';

  @override
  String get receiveScanQrHint =>
      'Наведіть камеру на QR-код на екрані відправника.';

  @override
  String get receiveCameraDenied =>
      'Доступ до камери не надано. Ви все одно можете ввести або вставити код.';

  @override
  String get receiveCameraUnavailable =>
      'На цьому пристрої немає доступної камери. Введіть або вставте код вручну.';

  @override
  String get receiveWith => 'Отримати через TotalDrop';

  @override
  String get shareText => 'Поділитися текстом';

  @override
  String get openLink => 'Відкрити посилання';

  @override
  String get openLinkTitle => 'Відкрити це посилання?';

  @override
  String get openLinkBody => 'Адреса нижче відкриється у вашому браузері.';

  @override
  String get openLinkConfirm => 'Відкрити';

  @override
  String get openLinkFailed =>
      'Жодна програма на цьому пристрої не змогла відкрити посилання.';

  @override
  String get settingsShortcut => 'Комбінація клавіш';

  @override
  String get settingsShortcutBody =>
      'Відкривайте TotalDrop звідки завгодно з текстом із буфера обміну, готовим до надсилання. Нічого не надсилається, доки ви не створите код.';

  @override
  String get settingsShortcutUnset => 'Не задано';

  @override
  String get settingsShortcutSet => 'Задати комбінацію';

  @override
  String get settingsShortcutChange => 'Змінити комбінацію';

  @override
  String get settingsShortcutManual =>
      'Це середовище не налаштовує комбінації клавіш програм звідси. Призначте клавішу в налаштуваннях стільниці або віконного менеджера для команди:';

  @override
  String get errorRelayLimitExceeded =>
      'Ця передача перевищує обмеження розміру розміщеного ретранслятора. Вимкніть режим конфіденційності для прямої передачі або скористайтеся власним ретранслятором.';

  @override
  String get settingsLicenses => 'Ліцензії відкритого ПЗ';
}
