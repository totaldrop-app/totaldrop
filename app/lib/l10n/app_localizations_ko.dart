// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Korean (`ko`).
class AppLocalizationsKo extends AppLocalizations {
  AppLocalizationsKo([String locale = 'ko']) : super(locale);

  @override
  String get appTagline => '어떤 파일이든, 누구에게나, 어디로든.';

  @override
  String get homeSendTitle => '보내기';

  @override
  String get homeSendBody => '파일을 고르고 짧은 코드를 공유하세요';

  @override
  String get homeReceiveTitle => '받기';

  @override
  String get homeReceiveBody => '코드를 입력하고 파일을 저장하세요';

  @override
  String get homeFooter => '종단간 암호화. 계정도, 이메일도, 전화번호도 필요 없습니다.';

  @override
  String get settings => '설정';

  @override
  String get sendTitle => '파일 보내기';

  @override
  String get sendAddFiles => '파일 추가';

  @override
  String get sendEmpty => '아직 선택한 항목이 없습니다';

  @override
  String get sendEmptyHint => '보낼 파일을 추가하세요. 받는 사람은 정확히 이 파일들만 받습니다.';

  @override
  String get sendStrongCode => '더 강력한 코드';

  @override
  String get sendStrongCodeHint => '두 단어 대신 세 단어: 추측하기가 훨씬 어렵습니다';

  @override
  String get sendCreateCode => '코드 만들기';

  @override
  String get sendCounting => '계산 중…';

  @override
  String get sendRemove => '제거';

  @override
  String get sendPreparing => '파일을 준비하는 중…';

  @override
  String get sendAddFailed =>
      '파일을 추가하지 못했습니다. 다시 시도하세요. 또 그러면 이 기기에 여유 공간이 충분한지 확인하거나 다른 위치에서 파일을 선택하세요.';

  @override
  String get sendYourCode => '내 코드';

  @override
  String get sendCodeHint => '다른 기기에서 TotalDrop을 열고 받기를 누른 다음 이 코드를 입력하세요.';

  @override
  String get sendWaiting => '받는 사람을 기다리는 중…';

  @override
  String get sendCopy => '복사';

  @override
  String get sendCopied => '코드를 복사했습니다';

  @override
  String get sendShare => '공유';

  @override
  String sendShareText(String code) {
    return 'TotalDrop으로 내 파일을 받으세요. 코드: $code';
  }

  @override
  String get sendSending => '보내는 중';

  @override
  String get sendDone => '전송 및 확인 완료';

  @override
  String sendDoneBody(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '파일 $countString개가 모두 손상 없이 도착했습니다.',
      one: '파일이 손상 없이 도착했습니다.',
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
      other: '파일 $countString개가 온전히 도착하지 않아 삭제되었습니다.',
      one: '파일 1개가 온전히 도착하지 않아 삭제되었습니다.',
    );
    return '$_temp0';
  }

  @override
  String itemsAndSize(int count, String size) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return '항목 $countString개 · $size';
  }

  @override
  String get receiveTitle => '파일 받기';

  @override
  String get receiveCodeLabel => '코드';

  @override
  String get receiveCodeHint => '7-harbor-rocket';

  @override
  String get receiveCodeHelp => '보내는 사람에게 코드를 요청하세요.';

  @override
  String get receiveCodeInvalid =>
      '코드 형식이 아닙니다. 코드는 숫자로 시작하고 그 뒤에 단어 두세 개가 옵니다.';

  @override
  String get receivePaste => '붙여넣기';

  @override
  String get receiveConnect => '연결';

  @override
  String get receiveConnecting => '안전하게 연결하는 중…';

  @override
  String get receiveOffer => '받을 파일';

  @override
  String receiveOfferSummary(int files, String size) {
    final intl.NumberFormat filesNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String filesString = filesNumberFormat.format(files);

    return '파일 $filesString개 · $size';
  }

  @override
  String receiveAndMore(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return '외 $countString개';
  }

  @override
  String receiveSaveTo(String folder) {
    return '저장 위치: $folder';
  }

  @override
  String get receiveAccept => '수락';

  @override
  String get receiveDecline => '거절';

  @override
  String get receiveDeclined => '파일을 거절했습니다.';

  @override
  String get receiveReceiving => '받는 중';

  @override
  String get receiveDone => '수신 및 확인 완료';

  @override
  String get verificationTitle => '확인 단어';

  @override
  String get verificationHint => '상대방에게도 같은 네 단어가 표시됩니다. 다르면 중단하세요.';

  @override
  String get sameNetworkNote =>
      '인터넷을 통해 작동합니다. 기기끼리 직접 연결할 수 없으면 암호화된 전송은 릴레이를 거치며, 릴레이는 내용을 읽을 수 없습니다.';

  @override
  String get done => '완료';

  @override
  String get tryAgain => '다시 시도';

  @override
  String get cancel => '취소';

  @override
  String get cancelTransferTitle => '이 전송을 중단할까요?';

  @override
  String get cancelTransferBody => '상대방에게 전송이 중단되었다고 알립니다.';

  @override
  String get keepGoing => '계속하기';

  @override
  String get stop => '중단';

  @override
  String get moreInfo => '자세히';

  @override
  String get errorWrongCode =>
      '코드가 일치하지 않습니다. 잘못 입력했거나 누군가 전송을 가로채려 했습니다. 아무것도 전송되지 않았습니다. 새 코드로 다시 시작하세요.';

  @override
  String get errorPeerLeft => '전송이 끝나기 전에 상대방이 나갔습니다.';

  @override
  String get errorDeclined => '받는 사람이 파일을 거절했습니다.';

  @override
  String get errorCancelled => '상대방이 전송을 중단했습니다.';

  @override
  String get errorStopped => '이 기기에서 중단했습니다.';

  @override
  String get errorInvalidCode => '유효하지 않은 코드입니다.';

  @override
  String get errorServer => 'TotalDrop 서버에 연결할 수 없습니다. 인터넷 연결을 확인하세요.';

  @override
  String get errorCodeNotInUse =>
      '사용 중인 코드가 아닙니다. 잘못 입력했거나, 만료되었거나, 이미 사용된 코드입니다. 보내는 사람에게 새 코드를 요청하세요.';

  @override
  String get errorCodeExpired =>
      '아무도 사용하지 않은 채 코드가 만료되었습니다. 새 코드를 받으려면 다시 보내세요.';

  @override
  String get errorBadServer => '서버 주소가 유효하지 않습니다. \'wss://\'로 시작해야 합니다.';

  @override
  String get errorRateLimited => '너무 자주 시도했습니다. 잠시 기다렸다가 다시 시도하세요.';

  @override
  String get errorConnect =>
      '다른 기기에 연결할 수 없습니다. 두 기기가 모두 온라인 상태인지 확인하고 다시 시도하세요.';

  @override
  String get errorInvalidOffer => '전송 요청이 보안 규칙을 위반하여 거부되었습니다.';

  @override
  String get errorStorage => '파일을 읽거나 저장할 수 없습니다.';

  @override
  String get errorOther => '문제가 발생했습니다.';

  @override
  String get causeTimedOut =>
      '연결이 응답하지 않습니다. 기기 중 하나의 네트워크가 끊겼거나 절전 모드로 전환되었을 수 있습니다.';

  @override
  String get causeConnectionLost => '상대 기기와의 연결이 끊어졌습니다.';

  @override
  String get causeNoRoute => '직접 연결로도 릴레이를 거쳐서도 상대 기기에 닿지 못했습니다.';

  @override
  String get causeRelay =>
      '릴레이에 연결할 수 없거나 릴레이가 설정되지 않았거나, 두 기기가 같은 릴레이를 쓰지 않습니다.';

  @override
  String get causeProtocol =>
      '상대 기기가 이 버전이 이해하지 못하는 내용을 보냈습니다. 두 기기 모두 TotalDrop을 업데이트하면 해결될 수 있습니다.';

  @override
  String get causeDiskFull => '이 기기에 남은 공간이 부족합니다.';

  @override
  String get causeNoPermission => 'TotalDrop에 필요한 파일이나 폴더를 읽거나 쓸 권한이 없습니다.';

  @override
  String get causeNotFound => '파일이나 폴더를 찾을 수 없습니다. 옮겨졌거나 삭제되었을 수 있습니다.';

  @override
  String get causeReadOnly => '폴더가 쓸 수 없는 디스크에 있습니다.';

  @override
  String get causeFileChanged => '보내는 중에 파일이 바뀌었습니다. 저장한 뒤 다시 보내세요.';

  @override
  String get technicalDetail => '문제를 신고할 때 함께 보낼 영어 기술 메시지:';

  @override
  String get settingsServer => '중개 서버';

  @override
  String get settingsServerHelp =>
      '같은 코드를 가진 두 기기가 서로를 찾도록 돕습니다. 파일이나 키는 절대 보지 않습니다.';

  @override
  String get settingsServerReset => '기본값 사용';

  @override
  String get settingsServerInvalid => '\'wss://\'로 시작해야 합니다';

  @override
  String get settingsSave => '저장';

  @override
  String get settingsAbout => '정보';

  @override
  String get settingsAboutBody =>
      'TotalDrop은 무료 오픈 소스이며 후원으로 운영됩니다. 라이선스는 GPL-3.0-or-later입니다.';

  @override
  String get settingsPrivacy => '개인정보 보호';

  @override
  String get settingsPrivacyBody =>
      '중개 서버, 릴레이, Cloudflare의 STUN 서버는 내 IP 주소를 볼 수 있으며, 직접 연결할 때는 상대 기기도 볼 수 있습니다(개인정보 보호 모드가 켜져 있지 않은 경우). 이들 중 어느 것도 파일 이름, 내용, 키를 볼 수 없습니다. 저희 서버는 자체 로그를 남기지 않지만, 서버를 운영하는 Cloudflare는 IP 주소가 포함된 요청 표본을 최소 31일 동안 보관합니다. 파일은 가능하면 기기 간에 직접 전송되고, 그렇지 않으면 릴레이를 거칩니다. 어느 경우든 종단간 암호화됩니다.';

  @override
  String get privacyMode => '상대 기기에 내 주소 숨기기';

  @override
  String get privacyModeHint =>
      '개인정보 보호 모드: 모든 전송이 릴레이를 거치므로 상대 기기는 내 IP 주소를 알 수 없습니다. 속도가 느려지며, 상대 기기도 같은 릴레이를 사용해야 합니다(기본 릴레이는 같습니다).';

  @override
  String get privacyModeConfirmTitle => '개인정보 보호 모드를 켤까요?';

  @override
  String get privacyModeConfirmBody =>
      '기기 간에 직접 전송되는 것이 없으므로 전송 속도가 느려집니다. 중개 서버와 릴레이는 여전히 IP 주소를 볼 수 있지만, 파일이나 키는 절대 볼 수 없습니다.';

  @override
  String get privacyModeTurnOn => '켜기';

  @override
  String settingsVersion(String version) {
    return '버전 $version';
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
  String get draftTranslation => '이 번역은 검토 중입니다. GitHub에서 개선을 도와주세요.';

  @override
  String get settingsWordsEnglish =>
      '코드와 확인 단어는 어떤 언어에서도 영어로 표시됩니다. 언어가 다른 두 기기에서도 같은 단어가 보입니다.';

  @override
  String get sendDropHere => '여기에 파일을 놓으세요';

  @override
  String get sendDropHint => '이 창으로 파일을 끌어다 놓아도 됩니다.';

  @override
  String get keepAwakeReason => 'TotalDrop이 파일을 보내거나 받는 중입니다';

  @override
  String get sendQrHint => '또는 다른 기기의 카메라로 이 코드를 스캔하세요.';

  @override
  String get sendWaitingAccept => '단어를 확인한 다음 받는 사람이 수락할 때까지 기다리세요.';

  @override
  String get receiveFromImage => '이미지에서 QR 코드 읽기';

  @override
  String get receiveQrNotFound => '이 이미지에 TotalDrop 코드가 없습니다.';

  @override
  String get pickTitle => '보낼 파일 선택';

  @override
  String get pickImageTitle => 'QR 코드가 있는 이미지 선택';

  @override
  String get openFolder => '폴더 열기';

  @override
  String get back => '뒤로';

  @override
  String get codeSuggestions => '추천';

  @override
  String progressPercent(int percent) {
    final intl.NumberFormat percentNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String percentString = percentNumberFormat.format(percent);

    return '$percentString%';
  }

  @override
  String get editUndo => '실행 취소';

  @override
  String get editRedo => '다시 실행';

  @override
  String get editCut => '잘라내기';

  @override
  String get editCopy => '복사';

  @override
  String get editPaste => '붙여넣기';

  @override
  String get editDelete => '삭제';

  @override
  String get editSelectAll => '모두 선택';

  @override
  String get transferNoticeChannel => '전송';

  @override
  String get transferNoticeSending => 'TotalDrop으로 보내는 중';

  @override
  String get transferNoticeReceiving => 'TotalDrop으로 받는 중';

  @override
  String get transferNoticeBody => '다른 앱을 사용하는 동안에도 계속됩니다.';

  @override
  String get shareBusy => '아직 전송이 진행 중입니다. 끝날 때까지 기다리거나 중지한 다음 다시 공유하세요.';

  @override
  String get linkBusy => '화면에 있는 작업을 마치거나 중지한 다음 링크를 다시 여세요.';

  @override
  String shareSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '공유된 항목 $count개를 읽을 수 없어 제외했습니다.',
      one: '공유된 항목 1개를 읽을 수 없어 제외했습니다.',
    );
    return '$_temp0';
  }

  @override
  String get desktopGenericName => '파일 전송';

  @override
  String get desktopComment => '다른 기기로 파일을 바로 보내세요. 종단 간 암호화';

  @override
  String get desktopKeywords => '보내기;받기;공유;전송;파일;';

  @override
  String get desktopSendWith => 'TotalDrop으로 보내기';

  @override
  String get metainfoSummary => '다른 기기로 파일을 바로 보내기';

  @override
  String get metainfoAbout =>
      'TotalDrop은 파일과 폴더를 한 기기에서 다른 기기로 종단 간 암호화하여 보냅니다. 파일을 고르고 짧은 코드나 QR 코드를 공유하면 다른 기기가 받습니다. 계정도, 이메일도, 전화번호도 필요 없습니다.';

  @override
  String get metainfoVerified => '도착한 모든 파일을 검증하며, 손상된 파일은 버립니다';

  @override
  String get metainfoWords => '확인 단어 네 개로 중간에 아무도 없다는 것을 확인합니다';

  @override
  String get metainfoTheme => '데스크톱 테마를 따릅니다: Plasma, Hyprland, Omarchy, GNOME';

  @override
  String get metainfoOnePackage =>
      'Linux 패키지는 한 번에 하나만 사용하세요. Flatpak과 .pkg, .deb 또는 .rpm 패키지는 같은 이름을 쓰기 때문에, 하나가 열려 있을 때 다른 하나를 실행하면 두 번째 창이 열리지 않고 열려 있는 창이 앞으로 나옵니다.';

  @override
  String get otherPackageFlatpak =>
      'TotalDrop이 이미 Flatpak으로 열려 있어 그 창을 앞으로 가져왔습니다. 패키지는 한 번에 하나만 사용하세요. 이 패키지를 열려면 그 창을 종료하세요.';

  @override
  String get otherPackageSystem =>
      'TotalDrop이 이미 .pkg, .deb 또는 .rpm 패키지로 열려 있어 그 창을 앞으로 가져왔습니다. 패키지는 한 번에 하나만 사용하세요. 이 패키지를 열려면 그 창을 종료하세요.';

  @override
  String get sendFlatpakUnreadable =>
      'Flatpak에서는 일부 항목을 읽을 수 없습니다. 파일 추가로 선택하거나 이 창을 닫고 다시 시도하세요.';

  @override
  String get sendText => '텍스트 보내기';

  @override
  String get sendTextHint => '보낼 텍스트를 입력하거나 붙여넣으세요';

  @override
  String sendTextTooLong(String size) {
    return '텍스트는 최대 $size까지 보낼 수 있습니다. 더 긴 텍스트는 파일로 보내세요.';
  }

  @override
  String get sendTextDone => '텍스트가 손상 없이 도착했습니다.';

  @override
  String get sendClipboard => '클립보드 보내기';

  @override
  String get sendClipboardEmpty => '클립보드에 텍스트가 없습니다.';

  @override
  String get receiveOfferText => '받을 텍스트';

  @override
  String get receiveOfferTextNote => '텍스트는 여기에 표시되며 저장되지 않습니다.';

  @override
  String get receiveTextDone => '텍스트 수신 및 확인 완료';

  @override
  String get receiveTextDeclined => '텍스트를 거절했습니다.';

  @override
  String get receiveTextHidden =>
      '텍스트에 숨겨진 문자가 있어 U+… 형태로 표시합니다. 복사하면 도착한 그대로의 텍스트가 복사됩니다.';

  @override
  String get sendTextHidden => '텍스트에 방향 표시 같은 숨겨진 문자가 있습니다. 이 문자도 함께 보내집니다.';

  @override
  String get sendClipboardKept => '이미 입력한 텍스트는 그대로 두었으며 클립보드는 사용하지 않았습니다.';

  @override
  String get sendClipboardFilesKept => '이미 선택한 파일은 그대로 두었으며 클립보드는 사용하지 않았습니다.';

  @override
  String get sendTextShortened => '텍스트의 앞부분만 표시됩니다. 전체가 전송됩니다.';

  @override
  String get receiveTextShortened => '텍스트의 앞부분만 표시됩니다. 텍스트 복사는 전체를 복사합니다.';

  @override
  String get copyText => '텍스트 복사';

  @override
  String get textCopied => '텍스트를 복사했습니다';

  @override
  String get errorTextDamaged => '텍스트가 손상 없이 도착하지 않아 표시하지 않습니다.';

  @override
  String get setupBackgroundTitle => '백그라운드에서도 전송 계속하기';

  @override
  String get setupBackgroundBody =>
      '다른 앱으로 전환하거나 화면을 잠가도 전송이 계속되도록 TotalDrop이 배터리 제한 없이 실행되게 허용하세요. TotalDrop은 내가 시작한 전송이 진행되는 동안에만 백그라운드에서 작동합니다.';

  @override
  String get setupBackgroundAllowed => 'TotalDrop의 Android 배터리 최적화가 꺼져 있습니다.';

  @override
  String get setupBackgroundRestricted =>
      'TotalDrop의 Android 배터리 최적화가 켜져 있습니다. 다른 앱으로 전환하면 전송이 멈출 수 있습니다.';

  @override
  String get setupBackgroundBattery => '배터리 설정 열기';

  @override
  String get setupBackgroundBatteryHint =>
      'TotalDrop의 앱 정보에서 배터리를 열고 제한 없는 사용을 허용하세요. 이 설정의 이름은 휴대전화마다 다릅니다.';

  @override
  String setupBackgroundMaker(String maker) {
    return '$maker 휴대전화에는 자체 배터리 절약 기능이 있습니다';
  }

  @override
  String get setupBackgroundMakerBody =>
      'TotalDrop의 배터리 절약도 열어 \'제한 없음\'을 선택하세요. 자동 시작이 있으면 TotalDrop에 대해 켜세요.';

  @override
  String get setupBackgroundMakerOpen => 'TotalDrop 배터리 절약 열기';

  @override
  String get setupBackgroundAutostart => '자동 시작 열기';

  @override
  String get setupBackgroundSkip => '나중에';

  @override
  String get settingsBackground => '백그라운드 전송';

  @override
  String get settingsBackgroundOpen => '배터리 설정';

  @override
  String get receiveScanQr => 'QR 코드 스캔';

  @override
  String get receiveScanQrHint => '보내는 사람의 화면에 있는 QR 코드에 카메라를 비추세요.';

  @override
  String get receiveCameraDenied =>
      '카메라 접근이 허용되지 않았습니다. 코드를 직접 입력하거나 붙여넣을 수 있습니다.';

  @override
  String get receiveCameraUnavailable =>
      '이 기기에서 사용할 수 있는 카메라가 없습니다. 대신 코드를 입력하거나 붙여넣으세요.';

  @override
  String get receiveWith => 'TotalDrop으로 받기';

  @override
  String get shareText => '텍스트 공유';

  @override
  String get openLink => '링크 열기';

  @override
  String get openLinkTitle => '이 링크를 여시겠습니까?';

  @override
  String get openLinkBody => '아래 주소가 브라우저에서 열립니다.';

  @override
  String get openLinkConfirm => '열기';

  @override
  String get openLinkFailed => '이 기기에서 링크를 열 수 있는 앱이 없습니다.';

  @override
  String get settingsShortcut => '키보드 단축키';

  @override
  String get settingsShortcutBody =>
      '어디서든 클립보드의 텍스트를 바로 보낼 수 있게 채운 상태로 TotalDrop을 엽니다. 코드를 만들기 전까지는 아무것도 전송되지 않습니다.';

  @override
  String get settingsShortcutUnset => '설정 안 됨';

  @override
  String get settingsShortcutSet => '단축키 설정';

  @override
  String get settingsShortcutChange => '단축키 변경';

  @override
  String get settingsShortcutManual =>
      '이 데스크톱에서는 여기서 앱 단축키를 설정할 수 없습니다. 데스크톱이나 창 관리자 설정에서 다음 명령에 키를 지정하세요:';

  @override
  String get errorRelayLimitExceeded =>
      '이 전송은 호스팅 릴레이 크기 제한을 초과합니다. 직접 전송하려면 개인정보 보호 모드를 끄거나 자체 호스팅 릴레이를 사용하세요.';

  @override
  String get settingsLicenses => '오픈소스 라이선스';
}
