// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Vietnamese (`vi`).
class AppLocalizationsVi extends AppLocalizations {
  AppLocalizationsVi([String locale = 'vi']) : super(locale);

  @override
  String get appTagline => 'Mọi tệp, cho bất kỳ ai, ở bất cứ đâu.';

  @override
  String get homeSendTitle => 'Gửi';

  @override
  String get homeSendBody => 'Chọn tệp và chia sẻ một mã ngắn';

  @override
  String get homeReceiveTitle => 'Nhận';

  @override
  String get homeReceiveBody => 'Nhập mã và lưu tệp';

  @override
  String get homeFooter =>
      'Mã hóa đầu cuối. Không cần tài khoản, email hay số điện thoại.';

  @override
  String get settings => 'Cài đặt';

  @override
  String get sendTitle => 'Gửi tệp';

  @override
  String get sendAddFiles => 'Thêm tệp';

  @override
  String get sendEmpty => 'Chưa chọn gì';

  @override
  String get sendEmptyHint =>
      'Thêm các tệp bạn muốn gửi. Người nhận chỉ nhận đúng những tệp này, không gì khác.';

  @override
  String get sendStrongCode => 'Mã mạnh hơn';

  @override
  String get sendStrongCodeHint => 'Ba từ thay vì hai: khó đoán hơn nhiều';

  @override
  String get sendCreateCode => 'Tạo mã';

  @override
  String get sendCounting => 'Đang đếm…';

  @override
  String get sendRemove => 'Xóa';

  @override
  String get sendPreparing => 'Đang chuẩn bị tệp của bạn…';

  @override
  String get sendAddFailed =>
      'Không thể thêm tệp. Hãy thử lại. Nếu vẫn xảy ra, hãy kiểm tra xem thiết bị này còn đủ dung lượng trống, hoặc chọn tệp từ nơi khác.';

  @override
  String get sendYourCode => 'Mã của bạn';

  @override
  String get sendCodeHint =>
      'Trên thiết bị kia, mở TotalDrop, nhấn Nhận và nhập mã này.';

  @override
  String get sendWaiting => 'Đang chờ người nhận…';

  @override
  String get sendCopy => 'Sao chép';

  @override
  String get sendCopied => 'Đã sao chép mã';

  @override
  String get sendShare => 'Chia sẻ';

  @override
  String sendShareText(String code) {
    return 'Nhận tệp của tôi bằng TotalDrop. Mã: $code';
  }

  @override
  String get sendSending => 'Đang gửi';

  @override
  String get sendDone => 'Đã gửi và xác minh';

  @override
  String sendDoneBody(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Cả $countString tệp đều đã đến nguyên vẹn.',
      one: 'Tệp đã đến nguyên vẹn.',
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
      other: '$countString tệp không đến nguyên vẹn và đã bị loại bỏ.',
      one: 'Một tệp không đến nguyên vẹn và đã bị loại bỏ.',
    );
    return '$_temp0';
  }

  @override
  String itemsAndSize(int count, String size) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return '$countString mục · $size';
  }

  @override
  String get receiveTitle => 'Nhận tệp';

  @override
  String get receiveCodeLabel => 'Mã';

  @override
  String get receiveCodeHint => '7-harbor-rocket';

  @override
  String get receiveCodeHelp => 'Hãy hỏi người gửi mã của họ.';

  @override
  String get receiveCodeInvalid =>
      'Đây có vẻ không phải là mã. Mã bắt đầu bằng một số, sau đó là hai hoặc ba từ.';

  @override
  String get receivePaste => 'Dán';

  @override
  String get receiveConnect => 'Kết nối';

  @override
  String get receiveConnecting => 'Đang kết nối an toàn…';

  @override
  String get receiveOffer => 'Tệp đến';

  @override
  String receiveOfferSummary(int files, String size) {
    final intl.NumberFormat filesNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String filesString = filesNumberFormat.format(files);

    return '$filesString tệp · $size';
  }

  @override
  String receiveAndMore(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return 'và $countString mục khác';
  }

  @override
  String receiveSaveTo(String folder) {
    return 'Đã lưu vào $folder';
  }

  @override
  String get receiveAccept => 'Chấp nhận';

  @override
  String get receiveDecline => 'Từ chối';

  @override
  String get receiveDeclined => 'Bạn đã từ chối các tệp.';

  @override
  String get receiveReceiving => 'Đang nhận';

  @override
  String get receiveDone => 'Đã nhận và xác minh';

  @override
  String get verificationTitle => 'Từ xác minh';

  @override
  String get verificationHint =>
      'Người kia thấy cùng bốn từ này. Nếu khác nhau, hãy dừng lại.';

  @override
  String get sameNetworkNote =>
      'Hoạt động qua internet. Khi các thiết bị không thể kết nối trực tiếp với nhau, dữ liệu truyền đã mã hóa sẽ đi qua máy chủ chuyển tiếp, nơi không thể đọc được nội dung.';

  @override
  String get done => 'Xong';

  @override
  String get tryAgain => 'Thử lại';

  @override
  String get cancel => 'Hủy';

  @override
  String get cancelTransferTitle => 'Dừng lần truyền này?';

  @override
  String get cancelTransferBody =>
      'Bên kia sẽ được thông báo rằng việc truyền đã dừng.';

  @override
  String get keepGoing => 'Tiếp tục';

  @override
  String get stop => 'Dừng';

  @override
  String get moreInfo => 'Chi tiết';

  @override
  String get errorWrongCode =>
      'Mã không khớp. Có thể mã bị nhập sai, hoặc ai đó đã cố chặn lần truyền. Chưa có gì được gửi. Hãy bắt đầu lại với mã mới.';

  @override
  String get errorPeerLeft => 'Bên kia đã rời đi trước khi truyền xong.';

  @override
  String get errorDeclined => 'Người nhận đã từ chối các tệp.';

  @override
  String get errorCancelled => 'Bên kia đã dừng việc truyền.';

  @override
  String get errorStopped => 'Đã dừng trên thiết bị này.';

  @override
  String get errorInvalidCode => 'Mã này không hợp lệ.';

  @override
  String get errorServer =>
      'Không thể kết nối tới máy chủ TotalDrop. Hãy kiểm tra kết nối internet.';

  @override
  String get errorCodeNotInUse =>
      'Mã này không được sử dụng: có thể đã nhập sai, đã hết hạn hoặc đã được dùng. Hãy xin người gửi một mã mới.';

  @override
  String get errorCodeExpired =>
      'Mã đã hết hạn trước khi có người dùng. Hãy gửi lại để nhận mã mới.';

  @override
  String get errorBadServer =>
      'Địa chỉ máy chủ không hợp lệ. Địa chỉ phải bắt đầu bằng wss://.';

  @override
  String get errorRateLimited =>
      'Thử quá nhiều lần liên tiếp; hãy đợi một lát rồi thử lại.';

  @override
  String get errorConnect =>
      'Không thể kết nối với thiết bị kia. Hãy kiểm tra cả hai thiết bị đều đang trực tuyến rồi thử lại.';

  @override
  String get errorInvalidOffer =>
      'Đề nghị gửi đã vi phạm một quy tắc an toàn nên bị từ chối.';

  @override
  String get errorStorage => 'Không thể đọc hoặc lưu một tệp.';

  @override
  String get errorOther => 'Đã xảy ra lỗi.';

  @override
  String get causeTimedOut =>
      'Kết nối ngừng phản hồi. Một trong hai thiết bị có thể đã mất mạng hoặc chuyển sang chế độ ngủ.';

  @override
  String get causeConnectionLost => 'Kết nối với thiết bị kia đã bị ngắt.';

  @override
  String get causeNoRoute =>
      'Không thể kết nối tới thiết bị kia, dù trực tiếp hay qua máy chủ chuyển tiếp.';

  @override
  String get causeRelay =>
      'Không kết nối được tới máy chủ chuyển tiếp hoặc máy chủ chưa được thiết lập, hoặc hai thiết bị không dùng cùng một máy chủ.';

  @override
  String get causeProtocol =>
      'Thiết bị kia đã gửi nội dung mà phiên bản này không hiểu. Cập nhật TotalDrop trên cả hai thiết bị có thể giúp ích.';

  @override
  String get causeDiskFull => 'Thiết bị này không còn đủ dung lượng trống.';

  @override
  String get causeNoPermission =>
      'TotalDrop không được phép đọc hoặc ghi một tệp hay thư mục cần thiết.';

  @override
  String get causeNotFound =>
      'Không tìm thấy một tệp hoặc thư mục. Có thể nó đã bị di chuyển hoặc xóa.';

  @override
  String get causeReadOnly => 'Thư mục nằm trên ổ đĩa không thể ghi.';

  @override
  String get causeFileChanged =>
      'Một tệp đã thay đổi trong lúc gửi. Hãy gửi lại sau khi đã lưu.';

  @override
  String get technicalDetail =>
      'Thông báo kỹ thuật bằng tiếng Anh, để đính kèm khi báo cáo sự cố:';

  @override
  String get settingsServer => 'Máy chủ điểm hẹn';

  @override
  String get settingsServerHelp =>
      'Giúp hai thiết bị có cùng mã tìm thấy nhau. Máy chủ này không bao giờ thấy tệp hay khóa của bạn.';

  @override
  String get settingsServerReset => 'Dùng mặc định';

  @override
  String get settingsServerInvalid => 'Phải bắt đầu bằng wss://';

  @override
  String get settingsSave => 'Lưu';

  @override
  String get settingsAbout => 'Giới thiệu';

  @override
  String get settingsAboutBody =>
      'TotalDrop miễn phí và mã nguồn mở, hoạt động nhờ quyên góp. Giấy phép GPL-3.0-or-later.';

  @override
  String get settingsPrivacy => 'Quyền riêng tư';

  @override
  String get settingsPrivacyBody =>
      'Máy chủ điểm hẹn, máy chủ chuyển tiếp và máy chủ STUN của Cloudflare thấy địa chỉ IP của bạn, thiết bị kia cũng thấy khi kết nối trực tiếp (trừ khi bật chế độ riêng tư). Không ai trong số đó thấy tên tệp, nội dung hay khóa. Bản thân máy chủ của chúng tôi không lưu nhật ký, nhưng Cloudflare, nơi vận hành các máy chủ này, lưu giữ một mẫu các yêu cầu kèm địa chỉ IP trong ít nhất 31 ngày. Tệp đi trực tiếp giữa các thiết bị khi có thể, nếu không thì qua máy chủ chuyển tiếp; dù cách nào cũng được mã hóa đầu cuối.';

  @override
  String get privacyMode => 'Ẩn địa chỉ của tôi với thiết bị kia';

  @override
  String get privacyModeHint =>
      'Chế độ riêng tư: mọi thứ đi qua máy chủ chuyển tiếp, nên thiết bị kia không bao giờ biết địa chỉ IP của bạn. Chậm hơn, và thiết bị kia phải dùng cùng máy chủ chuyển tiếp (máy chủ mặc định đáp ứng điều này).';

  @override
  String get privacyModeConfirmTitle => 'Bật chế độ riêng tư?';

  @override
  String get privacyModeConfirmBody =>
      'Việc truyền sẽ chậm hơn, vì không có gì đi trực tiếp giữa các thiết bị. Máy chủ điểm hẹn và máy chủ chuyển tiếp vẫn thấy địa chỉ IP của bạn; chúng không bao giờ thấy tệp hay khóa của bạn.';

  @override
  String get privacyModeTurnOn => 'Bật';

  @override
  String settingsVersion(String version) {
    return 'Phiên bản $version';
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
      'Bản dịch này đang được xem xét. Hãy giúp cải thiện trên GitHub.';

  @override
  String get settingsWordsEnglish =>
      'Mã và từ xác minh luôn bằng tiếng Anh, để hai thiết bị dùng ngôn ngữ khác nhau hiển thị các từ giống nhau.';

  @override
  String get sendDropHere => 'Thả tệp vào đây';

  @override
  String get sendDropHint => 'Bạn cũng có thể kéo tệp vào cửa sổ này.';

  @override
  String get keepAwakeReason => 'TotalDrop đang gửi hoặc nhận tệp';

  @override
  String get sendQrHint => 'Hoặc quét mã này bằng camera của thiết bị kia.';

  @override
  String get sendWaitingAccept =>
      'Kiểm tra các từ, rồi chờ người nhận chấp nhận.';

  @override
  String get receiveFromImage => 'Đọc QR từ ảnh';

  @override
  String get receiveQrNotFound => 'Ảnh này không có mã TotalDrop.';

  @override
  String get pickTitle => 'Chọn tệp để gửi';

  @override
  String get pickImageTitle => 'Chọn ảnh có mã QR';

  @override
  String get openFolder => 'Mở thư mục';

  @override
  String get back => 'Quay lại';

  @override
  String get codeSuggestions => 'Gợi ý';

  @override
  String progressPercent(int percent) {
    final intl.NumberFormat percentNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String percentString = percentNumberFormat.format(percent);

    return '$percentString%';
  }

  @override
  String get editUndo => 'Hoàn tác';

  @override
  String get editRedo => 'Làm lại';

  @override
  String get editCut => 'Cắt';

  @override
  String get editCopy => 'Sao chép';

  @override
  String get editPaste => 'Dán';

  @override
  String get editDelete => 'Xóa';

  @override
  String get editSelectAll => 'Chọn tất cả';

  @override
  String get transferNoticeChannel => 'Truyền tệp';

  @override
  String get transferNoticeSending => 'Đang gửi bằng TotalDrop';

  @override
  String get transferNoticeReceiving => 'Đang nhận bằng TotalDrop';

  @override
  String get transferNoticeBody => 'Vẫn tiếp tục khi bạn dùng ứng dụng khác.';

  @override
  String get shareBusy =>
      'Vẫn còn một lần truyền đang chạy. Hãy chờ nó xong hoặc dừng nó, rồi chia sẻ lại.';

  @override
  String get linkBusy =>
      'Hãy hoàn tất hoặc dừng nội dung trên màn hình, rồi mở lại liên kết.';

  @override
  String shareSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Không đọc được $count mục được chia sẻ nên đã bỏ qua.',
      one: 'Không đọc được một mục được chia sẻ nên đã bỏ qua.',
    );
    return '$_temp0';
  }

  @override
  String get desktopGenericName => 'Truyền tệp';

  @override
  String get desktopComment =>
      'Gửi tệp thẳng tới thiết bị khác, mã hóa đầu cuối';

  @override
  String get desktopKeywords => 'gửi;nhận;chia sẻ;truyền;tệp;';

  @override
  String get desktopSendWith => 'Gửi bằng TotalDrop';

  @override
  String get metainfoSummary => 'Gửi tệp thẳng tới thiết bị khác';

  @override
  String get metainfoAbout =>
      'TotalDrop gửi tệp và thư mục từ thiết bị này sang thiết bị khác, mã hóa đầu cuối. Chọn tệp, chia sẻ một mã ngắn hoặc mã QR, và thiết bị kia sẽ nhận được. Không cần tài khoản, email hay số điện thoại.';

  @override
  String get metainfoVerified =>
      'Mỗi tệp được kiểm tra khi tới nơi; tệp bị hỏng sẽ bị loại bỏ';

  @override
  String get metainfoWords => 'Bốn từ xác minh cho thấy không có ai đứng giữa';

  @override
  String get metainfoTheme =>
      'Theo chủ đề màn hình nền của bạn: Plasma, Hyprland, Omarchy, GNOME';

  @override
  String get metainfoOnePackage =>
      'Mỗi lúc chỉ dùng một gói Linux. Bản Flatpak và gói .pkg, .deb hoặc .rpm dùng chung một tên, nên khi một bản đang mở, khởi động bản kia sẽ đưa cửa sổ đang mở lên trước thay vì mở cửa sổ thứ hai.';

  @override
  String get otherPackageFlatpak =>
      'TotalDrop đang mở từ bản Flatpak, nên cửa sổ đó đã được đưa lên trước. Mỗi lúc chỉ dùng một gói: thoát cửa sổ đó để mở bản này.';

  @override
  String get otherPackageSystem =>
      'TotalDrop đang mở từ gói .pkg, .deb hoặc .rpm, nên cửa sổ đó đã được đưa lên trước. Mỗi lúc chỉ dùng một gói: thoát cửa sổ đó để mở bản này.';

  @override
  String get sendFlatpakUnreadable =>
      'Không thể đọc một số mục từ bản Flatpak. Hãy chọn chúng bằng Thêm tệp, hoặc đóng cửa sổ này rồi thử lại.';

  @override
  String get sendText => 'Gửi văn bản';

  @override
  String get sendTextHint => 'Nhập hoặc dán văn bản cần gửi';

  @override
  String sendTextTooLong(String size) {
    return 'Văn bản tối đa $size. Hãy gửi văn bản dài hơn dưới dạng tệp.';
  }

  @override
  String get sendTextDone => 'Văn bản đã đến nguyên vẹn.';

  @override
  String get sendClipboard => 'Gửi khay nhớ tạm';

  @override
  String get sendClipboardEmpty => 'Khay nhớ tạm không có văn bản.';

  @override
  String get receiveOfferText => 'Văn bản đến';

  @override
  String get receiveOfferTextNote =>
      'Văn bản được hiển thị ở đây, không được lưu.';

  @override
  String get receiveTextDone => 'Đã nhận và xác minh văn bản';

  @override
  String get receiveTextDeclined => 'Bạn đã từ chối văn bản.';

  @override
  String get receiveTextHidden =>
      'Văn bản có ký tự ẩn, được hiển thị dưới dạng U+…. Khi sao chép, bạn nhận được văn bản đúng như khi đến.';

  @override
  String get sendTextHidden =>
      'Văn bản có ký tự ẩn, chẳng hạn dấu chỉ hướng. Các ký tự này cũng được gửi kèm.';

  @override
  String get sendClipboardKept =>
      'Văn bản đã gõ được giữ nguyên; không dùng bảng nhớ tạm.';

  @override
  String get sendClipboardFilesKept =>
      'Các tệp đã chọn được giữ nguyên; không dùng bảng nhớ tạm.';

  @override
  String get sendTextShortened =>
      'Chỉ hiển thị phần đầu của văn bản; toàn bộ sẽ được gửi.';

  @override
  String get receiveTextShortened =>
      'Chỉ hiển thị phần đầu của văn bản. Sao chép văn bản sẽ sao chép toàn bộ.';

  @override
  String get copyText => 'Sao chép văn bản';

  @override
  String get textCopied => 'Đã sao chép văn bản';

  @override
  String get errorTextDamaged =>
      'Văn bản không đến nguyên vẹn nên không được hiển thị.';

  @override
  String get setupBackgroundTitle => 'Tiếp tục truyền ở chế độ nền';

  @override
  String get setupBackgroundBody =>
      'Để quá trình truyền tiếp tục khi bạn chuyển ứng dụng hoặc khóa màn hình, hãy cho phép TotalDrop chạy không bị giới hạn pin. TotalDrop chỉ hoạt động ở chế độ nền khi một lượt truyền do bạn bắt đầu đang chạy.';

  @override
  String get setupBackgroundAllowed =>
      'Tối ưu hóa pin của Android đang tắt cho TotalDrop.';

  @override
  String get setupBackgroundRestricted =>
      'Tối ưu hóa pin của Android đang bật cho TotalDrop: quá trình truyền có thể dừng khi bạn chuyển ứng dụng.';

  @override
  String get setupBackgroundBattery => 'Mở cài đặt pin';

  @override
  String get setupBackgroundBatteryHint =>
      'Trong trang thông tin ứng dụng TotalDrop, mở Pin và cho phép sử dụng không hạn chế. Tên các cài đặt này khác nhau tùy điện thoại.';

  @override
  String setupBackgroundMaker(String maker) {
    return 'Điện thoại $maker có trình tiết kiệm pin riêng';
  }

  @override
  String get setupBackgroundMakerBody =>
      'Hãy mở cả trình tiết kiệm pin của TotalDrop và chọn \"Không hạn chế\". Nếu điện thoại có Tự khởi động, hãy bật cho TotalDrop.';

  @override
  String get setupBackgroundMakerOpen => 'Mở trình tiết kiệm pin của TotalDrop';

  @override
  String get setupBackgroundAutostart => 'Mở Tự khởi động';

  @override
  String get setupBackgroundSkip => 'Để sau';

  @override
  String get settingsBackground => 'Truyền ở chế độ nền';

  @override
  String get settingsBackgroundOpen => 'Cài đặt pin';

  @override
  String get receiveScanQr => 'Quét mã QR';

  @override
  String get receiveScanQrHint =>
      'Hướng camera vào mã QR trên màn hình người gửi.';

  @override
  String get receiveCameraDenied =>
      'Chưa cho phép truy cập camera. Bạn vẫn có thể nhập hoặc dán mã.';

  @override
  String get receiveCameraUnavailable =>
      'Thiết bị này không có camera khả dụng. Hãy nhập hoặc dán mã thay thế.';

  @override
  String get receiveWith => 'Nhận bằng TotalDrop';

  @override
  String get shareText => 'Chia sẻ văn bản';

  @override
  String get openLink => 'Mở liên kết';

  @override
  String get openLinkTitle => 'Mở liên kết này?';

  @override
  String get openLinkBody =>
      'Địa chỉ bên dưới sẽ được mở trong trình duyệt của bạn.';

  @override
  String get openLinkConfirm => 'Mở';

  @override
  String get openLinkFailed =>
      'Không có ứng dụng nào trên thiết bị này mở được liên kết.';

  @override
  String get settingsShortcut => 'Phím tắt';

  @override
  String get settingsShortcutBody =>
      'Mở TotalDrop từ bất cứ đâu với văn bản trong khay nhớ tạm sẵn sàng để gửi. Không có gì được gửi cho đến khi bạn tạo mã.';

  @override
  String get settingsShortcutUnset => 'Chưa đặt';

  @override
  String get settingsShortcutSet => 'Đặt phím tắt';

  @override
  String get settingsShortcutChange => 'Đổi phím tắt';

  @override
  String get settingsShortcutManual =>
      'Môi trường màn hình này không đặt phím tắt ứng dụng từ đây. Hãy gán một phím trong cài đặt màn hình hoặc trình quản lý cửa sổ cho lệnh:';

  @override
  String get errorRelayLimitExceeded =>
      'Lần truyền này vượt quá giới hạn dung lượng của máy chủ chuyển tiếp được lưu trữ. Hãy tắt chế độ riêng tư để truyền trực tiếp hoặc dùng máy chủ chuyển tiếp tự lưu trữ.';

  @override
  String get settingsLicenses => 'Giấy phép mã nguồn mở';
}
