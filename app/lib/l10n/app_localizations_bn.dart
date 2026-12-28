// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Bengali Bangla (`bn`).
class AppLocalizationsBn extends AppLocalizations {
  AppLocalizationsBn([String locale = 'bn']) : super(locale);

  @override
  String get appTagline => 'যেকোনো ফাইল, যে কাউকে, যেকোনো জায়গায়।';

  @override
  String get homeSendTitle => 'পাঠান';

  @override
  String get homeSendBody => 'ফাইল বেছে নিন আর একটি ছোট কোড শেয়ার করুন';

  @override
  String get homeReceiveTitle => 'গ্রহণ করুন';

  @override
  String get homeReceiveBody => 'কোড লিখুন আর ফাইলগুলো সেভ করুন';

  @override
  String get homeFooter =>
      'এন্ড-টু-এন্ড এনক্রিপ্টেড। কোনো অ্যাকাউন্ট, ইমেল বা ফোন নম্বর লাগে না।';

  @override
  String get settings => 'সেটিংস';

  @override
  String get sendTitle => 'ফাইল পাঠান';

  @override
  String get sendAddFiles => 'ফাইল যোগ করুন';

  @override
  String get sendEmpty => 'এখনও কিছু বেছে নেওয়া হয়নি';

  @override
  String get sendEmptyHint =>
      'যে ফাইলগুলো পাঠাতে চান সেগুলো যোগ করুন। প্রাপক ঠিক এগুলোই পাবেন, আর কিছু নয়।';

  @override
  String get sendStrongCode => 'আরও শক্তিশালী কোড';

  @override
  String get sendStrongCodeHint =>
      'দুটির বদলে তিনটি শব্দ: অনুমান করা অনেক বেশি কঠিন';

  @override
  String get sendCreateCode => 'কোড তৈরি করুন';

  @override
  String get sendCounting => 'গোনা হচ্ছে…';

  @override
  String get sendRemove => 'সরান';

  @override
  String get sendPreparing => 'আপনার ফাইলগুলো প্রস্তুত করা হচ্ছে…';

  @override
  String get sendAddFailed =>
      'ফাইলগুলো যোগ করা যায়নি। আবার চেষ্টা করুন। আবারও এমন হলে দেখুন এই ডিভাইসে যথেষ্ট খালি জায়গা আছে কি না, অথবা অন্য কোনো জায়গা থেকে ফাইলগুলো বেছে নিন।';

  @override
  String get sendYourCode => 'আপনার কোড';

  @override
  String get sendCodeHint =>
      'অন্য ডিভাইসে TotalDrop খুলুন, গ্রহণ করুন-এ ট্যাপ করুন আর এই কোডটি লিখুন।';

  @override
  String get sendWaiting => 'প্রাপকের জন্য অপেক্ষা করা হচ্ছে…';

  @override
  String get sendCopy => 'কপি করুন';

  @override
  String get sendCopied => 'কোড কপি হয়েছে';

  @override
  String get sendShare => 'শেয়ার করুন';

  @override
  String sendShareText(String code) {
    return 'TotalDrop দিয়ে আমার ফাইলগুলো নিন। কোড: $code';
  }

  @override
  String get sendSending => 'পাঠানো হচ্ছে';

  @override
  String get sendDone => 'পাঠানো ও যাচাই করা হয়েছে';

  @override
  String sendDoneBody(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$countStringটি ফাইলই অক্ষত অবস্থায় পৌঁছেছে।',
      one: 'ফাইলটি অক্ষত অবস্থায় পৌঁছেছে।',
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
          '$countStringটি ফাইল অক্ষত অবস্থায় পৌঁছায়নি, তাই বাতিল করা হয়েছে।',
      one: 'একটি ফাইল অক্ষত অবস্থায় পৌঁছায়নি, তাই বাতিল করা হয়েছে।',
    );
    return '$_temp0';
  }

  @override
  String itemsAndSize(int count, String size) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return '$countStringটি আইটেম · $size';
  }

  @override
  String get receiveTitle => 'ফাইল গ্রহণ করুন';

  @override
  String get receiveCodeLabel => 'কোড';

  @override
  String get receiveCodeHint => '7-harbor-rocket';

  @override
  String get receiveCodeHelp => 'প্রেরকের কাছে তাঁর কোড চেয়ে নিন।';

  @override
  String get receiveCodeInvalid =>
      'এটি কোডের মতো দেখাচ্ছে না। কোড একটি সংখ্যা দিয়ে শুরু হয়, তারপর দুটি বা তিনটি শব্দ থাকে।';

  @override
  String get receivePaste => 'পেস্ট করুন';

  @override
  String get receiveConnect => 'সংযোগ করুন';

  @override
  String get receiveConnecting => 'নিরাপদে সংযোগ করা হচ্ছে…';

  @override
  String get receiveOffer => 'আসা ফাইল';

  @override
  String receiveOfferSummary(int files, String size) {
    final intl.NumberFormat filesNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String filesString = filesNumberFormat.format(files);

    return '$filesStringটি ফাইল · $size';
  }

  @override
  String receiveAndMore(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return 'এবং আরও $countStringটি';
  }

  @override
  String receiveSaveTo(String folder) {
    return '$folder-এ সেভ করা হয়েছে';
  }

  @override
  String get receiveAccept => 'গ্রহণ করুন';

  @override
  String get receiveDecline => 'প্রত্যাখ্যান করুন';

  @override
  String get receiveDeclined => 'আপনি ফাইলগুলো প্রত্যাখ্যান করেছেন।';

  @override
  String get receiveReceiving => 'গ্রহণ করা হচ্ছে';

  @override
  String get receiveDone => 'গ্রহণ ও যাচাই করা হয়েছে';

  @override
  String get verificationTitle => 'যাচাইয়ের শব্দ';

  @override
  String get verificationHint =>
      'অন্য ব্যক্তিও এই একই চারটি শব্দ দেখছেন। শব্দগুলো আলাদা হলে থামুন।';

  @override
  String get sameNetworkNote =>
      'ইন্টারনেটের মাধ্যমে কাজ করে। ডিভাইসগুলো সরাসরি একে অপরের কাছে পৌঁছাতে না পারলে এনক্রিপ্ট করা ট্রান্সফার রিলে সার্ভারের মধ্য দিয়ে যায়, যা এটি পড়তে পারে না।';

  @override
  String get done => 'সম্পন্ন';

  @override
  String get tryAgain => 'আবার চেষ্টা করুন';

  @override
  String get cancel => 'বাতিল';

  @override
  String get cancelTransferTitle => 'এই ট্রান্সফার থামাবেন?';

  @override
  String get cancelTransferBody =>
      'অন্য পক্ষকে জানানো হবে যে ট্রান্সফার থেমে গেছে।';

  @override
  String get keepGoing => 'চালিয়ে যান';

  @override
  String get stop => 'থামান';

  @override
  String get moreInfo => 'বিস্তারিত';

  @override
  String get errorWrongCode =>
      'কোড মেলেনি। হয় এটি ভুল টাইপ হয়েছে, নয়তো কেউ ট্রান্সফারটি মাঝপথে ধরার চেষ্টা করেছে। কিছুই পাঠানো হয়নি। নতুন কোড দিয়ে আবার শুরু করুন।';

  @override
  String get errorPeerLeft => 'ট্রান্সফার শেষ হওয়ার আগেই অন্য পক্ষ চলে গেছে।';

  @override
  String get errorDeclined => 'প্রাপক ফাইলগুলো প্রত্যাখ্যান করেছেন।';

  @override
  String get errorCancelled => 'অন্য পক্ষ ট্রান্সফার থামিয়ে দিয়েছে।';

  @override
  String get errorStopped => 'এই ডিভাইসে থামানো হয়েছে।';

  @override
  String get errorInvalidCode => 'এই কোডটি বৈধ নয়।';

  @override
  String get errorServer =>
      'TotalDrop সার্ভারে পৌঁছানো যায়নি। আপনার ইন্টারনেট সংযোগ দেখুন।';

  @override
  String get errorCodeNotInUse =>
      'এই কোডটি ব্যবহারে নেই: এটি ভুল টাইপ হয়েছে, মেয়াদ শেষ হয়ে গেছে অথবা আগেই ব্যবহার করা হয়েছে। প্রেরকের কাছে নতুন কোড চেয়ে নিন।';

  @override
  String get errorCodeExpired =>
      'কেউ ব্যবহার করার আগেই কোডটির মেয়াদ শেষ হয়ে গেছে। নতুন কোড পেতে আবার পাঠান।';

  @override
  String get errorBadServer =>
      'সার্ভারের ঠিকানাটি বৈধ নয়। এটি wss:// দিয়ে শুরু হতে হবে।';

  @override
  String get errorRateLimited =>
      'খুব ঘন ঘন চেষ্টা করা হচ্ছে; একটু অপেক্ষা করে আবার চেষ্টা করুন।';

  @override
  String get errorConnect =>
      'অন্য ডিভাইসের সঙ্গে সংযোগ করা যায়নি। দুটি ডিভাইসই অনলাইনে আছে কিনা দেখে আবার চেষ্টা করুন।';

  @override
  String get errorInvalidOffer =>
      'প্রস্তাবটি একটি নিরাপত্তা নিয়ম ভেঙেছে, তাই এটি প্রত্যাখ্যান করা হয়েছে।';

  @override
  String get errorStorage => 'একটি ফাইল পড়া বা সেভ করা যায়নি।';

  @override
  String get errorOther => 'কিছু একটা সমস্যা হয়েছে।';

  @override
  String get causeTimedOut =>
      'সংযোগ সাড়া দেওয়া বন্ধ করেছে। কোনো একটি ডিভাইস হয়তো নেটওয়ার্ক হারিয়েছে বা ঘুমিয়ে পড়েছে।';

  @override
  String get causeConnectionLost =>
      'অন্য ডিভাইসের সঙ্গে সংযোগ বিচ্ছিন্ন হয়েছে।';

  @override
  String get causeNoRoute =>
      'সরাসরি বা রিলে সার্ভারের মাধ্যমে, কোনো উপায়েই অন্য ডিভাইসে পৌঁছানো যায়নি।';

  @override
  String get causeRelay =>
      'রিলে সার্ভারে পৌঁছানো যায়নি বা সেটি সেট করা নেই, অথবা দুটি ডিভাইস একই রিলে সার্ভার ব্যবহার করছে না।';

  @override
  String get causeProtocol =>
      'অন্য ডিভাইস এমন কিছু পাঠিয়েছে যা এই সংস্করণ বোঝে না। দুটি ডিভাইসেই TotalDrop আপডেট করলে সাহায্য হতে পারে।';

  @override
  String get causeDiskFull => 'এই ডিভাইসে যথেষ্ট খালি জায়গা নেই।';

  @override
  String get causeNoPermission =>
      'TotalDrop-এর প্রয়োজনীয় একটি ফাইল বা ফোল্ডার পড়ার বা লেখার অনুমতি নেই।';

  @override
  String get causeNotFound =>
      'একটি ফাইল বা ফোল্ডার পাওয়া যায়নি। হয়তো সরানো বা মুছে ফেলা হয়েছে।';

  @override
  String get causeReadOnly =>
      'ফোল্ডারটি এমন একটি ডিস্কে আছে যেখানে লেখা যায় না।';

  @override
  String get causeFileChanged =>
      'পাঠানোর সময় একটি ফাইল বদলে গেছে। সেভ করার পর আবার পাঠান।';

  @override
  String get technicalDetail =>
      'ইংরেজিতে প্রযুক্তিগত বার্তা, সমস্যা জানানোর সময় যোগ করার জন্য:';

  @override
  String get settingsServer => 'সংযোগকারী সার্ভার';

  @override
  String get settingsServerHelp =>
      'একই কোডওয়ালা দুটি ডিভাইসকে একে অপরকে খুঁজে পেতে সাহায্য করে। এটি কখনও আপনার ফাইল বা কী দেখে না।';

  @override
  String get settingsServerReset => 'ডিফল্ট ব্যবহার করুন';

  @override
  String get settingsServerInvalid => 'wss:// দিয়ে শুরু হতে হবে';

  @override
  String get settingsSave => 'সেভ করুন';

  @override
  String get settingsAbout => 'সম্পর্কে';

  @override
  String get settingsAboutBody =>
      'TotalDrop বিনামূল্যে ও ওপেন সোর্স, অনুদানে চলে। লাইসেন্স GPL-3.0-or-later।';

  @override
  String get settingsPrivacy => 'গোপনীয়তা';

  @override
  String get settingsPrivacyBody =>
      'সংযোগকারী সার্ভার, রিলে সার্ভার ও Cloudflare-এর STUN সার্ভার আপনার IP ঠিকানা দেখে, আর সরাসরি সংযোগ হলে অন্য ডিভাইসও দেখে (গোপনীয়তা মোড চালু না থাকলে)। এদের কেউই ফাইলের নাম, বিষয়বস্তু বা কী দেখে না। আমাদের সার্ভার নিজে কোনো লগ রাখে না, তবে যে Cloudflare সেগুলো চালায়, সেটি IP ঠিকানাসহ অনুরোধের একটি নমুনা অন্তত 31 দিন রাখে। সম্ভব হলে ফাইল সরাসরি ডিভাইসগুলোর মধ্যে যায়, না হলে রিলে সার্ভারের মধ্য দিয়ে; দুই ক্ষেত্রেই সেগুলো এন্ড-টু-এন্ড এনক্রিপ্টেড থাকে।';

  @override
  String get privacyMode => 'অন্য ডিভাইস থেকে আমার ঠিকানা লুকান';

  @override
  String get privacyModeHint =>
      'গোপনীয়তা মোড: সবকিছু রিলে সার্ভারের মধ্য দিয়ে যায়, তাই অন্য ডিভাইস কখনও আপনার IP ঠিকানা জানতে পারে না। এটি ধীর, আর অন্য ডিভাইসকেও একই রিলে সার্ভার ব্যবহার করতে হবে (ডিফল্ট সার্ভার তাই করে)।';

  @override
  String get privacyModeConfirmTitle => 'গোপনীয়তা মোড চালু করবেন?';

  @override
  String get privacyModeConfirmBody =>
      'ট্রান্সফার ধীর হবে, কারণ ডিভাইসগুলোর মধ্যে কিছুই সরাসরি যায় না। সংযোগকারী সার্ভার ও রিলে সার্ভার তখনও আপনার IP ঠিকানা দেখে; তারা কখনও আপনার ফাইল বা কী দেখে না।';

  @override
  String get privacyModeTurnOn => 'চালু করুন';

  @override
  String settingsVersion(String version) {
    return 'সংস্করণ $version';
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
      'এই অনুবাদটি পর্যালোচনা করা হচ্ছে। GitHub-এ এটি আরও ভালো করতে সাহায্য করুন।';

  @override
  String get settingsWordsEnglish =>
      'কোড ও যাচাইয়ের শব্দ সব ভাষাতেই ইংরেজিতে থাকে, যাতে ভিন্ন ভাষার দুটি ডিভাইস একই শব্দ দেখায়।';

  @override
  String get sendDropHere => 'ফাইলগুলো এখানে ছাড়ুন';

  @override
  String get sendDropHint => 'আপনি ফাইলগুলো এই উইন্ডোতে টেনেও আনতে পারেন।';

  @override
  String get keepAwakeReason => 'TotalDrop ফাইল পাঠাচ্ছে বা গ্রহণ করছে';

  @override
  String get sendQrHint =>
      'অথবা অন্য ডিভাইসের ক্যামেরা দিয়ে এই কোডটি স্ক্যান করুন।';

  @override
  String get sendWaitingAccept =>
      'শব্দগুলো মিলিয়ে দেখুন, তারপর প্রাপকের গ্রহণ করার জন্য অপেক্ষা করুন।';

  @override
  String get receiveFromImage => 'ছবি থেকে QR পড়ুন';

  @override
  String get receiveQrNotFound => 'এই ছবিতে কোনো TotalDrop কোড নেই।';

  @override
  String get pickTitle => 'পাঠানোর জন্য ফাইল বেছে নিন';

  @override
  String get pickImageTitle => 'QR কোডসহ একটি ছবি বেছে নিন';

  @override
  String get openFolder => 'ফোল্ডার খুলুন';

  @override
  String get back => 'ফিরে যান';

  @override
  String get codeSuggestions => 'পরামর্শ';

  @override
  String progressPercent(int percent) {
    final intl.NumberFormat percentNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String percentString = percentNumberFormat.format(percent);

    return '$percentString%';
  }

  @override
  String get editUndo => 'পূর্বাবস্থায় ফেরান';

  @override
  String get editRedo => 'পুনরায় করুন';

  @override
  String get editCut => 'কাটুন';

  @override
  String get editCopy => 'কপি করুন';

  @override
  String get editPaste => 'পেস্ট করুন';

  @override
  String get editDelete => 'মুছুন';

  @override
  String get editSelectAll => 'সব নির্বাচন করুন';

  @override
  String get transferNoticeChannel => 'স্থানান্তর';

  @override
  String get transferNoticeSending => 'TotalDrop দিয়ে পাঠানো হচ্ছে';

  @override
  String get transferNoticeReceiving => 'TotalDrop দিয়ে গ্রহণ করা হচ্ছে';

  @override
  String get transferNoticeBody => 'অন্য অ্যাপ ব্যবহার করার সময়ও চলতে থাকে।';

  @override
  String get shareBusy =>
      'একটি স্থানান্তর এখনও চলছে। শেষ হওয়া পর্যন্ত অপেক্ষা করুন বা থামান, তারপর আবার শেয়ার করুন।';

  @override
  String get linkBusy =>
      'স্ক্রিনে যা আছে তা শেষ করুন বা থামান, তারপর লিংকটি আবার খুলুন।';

  @override
  String shareSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'শেয়ার করা $countটি আইটেম পড়া যায়নি, তাই বাদ দেওয়া হয়েছে।',
      one: 'শেয়ার করা একটি আইটেম পড়া যায়নি, তাই বাদ দেওয়া হয়েছে।',
    );
    return '$_temp0';
  }

  @override
  String get desktopGenericName => 'ফাইল স্থানান্তর';

  @override
  String get desktopComment =>
      'ফাইল সরাসরি অন্য ডিভাইসে পাঠান, এন্ড-টু-এন্ড এনক্রিপ্টেড';

  @override
  String get desktopKeywords => 'পাঠান;গ্রহণ;শেয়ার;স্থানান্তর;ফাইল;';

  @override
  String get desktopSendWith => 'TotalDrop দিয়ে পাঠান';

  @override
  String get metainfoSummary => 'ফাইল সরাসরি অন্য ডিভাইসে পাঠান';

  @override
  String get metainfoAbout =>
      'TotalDrop এক ডিভাইস থেকে আরেক ডিভাইসে ফাইল ও ফোল্ডার পাঠায়, এন্ড-টু-এন্ড এনক্রিপ্টেড। ফাইল বেছে নিন, একটি ছোট কোড বা QR কোড শেয়ার করুন, আর অন্য ডিভাইস সেগুলো পেয়ে যাবে। কোনো অ্যাকাউন্ট, ইমেল বা ফোন নম্বর লাগে না।';

  @override
  String get metainfoVerified =>
      'পৌঁছানোর পর প্রতিটি ফাইল যাচাই করা হয়; নষ্ট ফাইল বাদ দেওয়া হয়';

  @override
  String get metainfoWords => 'যাচাইয়ের চারটি শব্দ দেখায় যে মাঝখানে কেউ নেই';

  @override
  String get metainfoTheme =>
      'আপনার ডেস্কটপের থিম অনুসরণ করে: Plasma, Hyprland, Omarchy, GNOME';

  @override
  String get metainfoOnePackage =>
      'একবারে একটি Linux প্যাকেজ ব্যবহার করুন। Flatpak এবং .pkg, .deb বা .rpm প্যাকেজের নাম একই, তাই একটি খোলা থাকলে অন্যটি চালু করলে দ্বিতীয় উইন্ডো খোলে না, খোলা উইন্ডোটি সামনে আসে।';

  @override
  String get otherPackageFlatpak =>
      'TotalDrop ইতিমধ্যে Flatpak থেকে খোলা আছে, তাই সেই উইন্ডোটি সামনে আনা হয়েছে। একবারে একটি প্যাকেজ ব্যবহার করুন: এটি খুলতে সেই উইন্ডোটি বন্ধ করুন।';

  @override
  String get otherPackageSystem =>
      'TotalDrop ইতিমধ্যে .pkg, .deb বা .rpm প্যাকেজ থেকে খোলা আছে, তাই সেই উইন্ডোটি সামনে আনা হয়েছে। একবারে একটি প্যাকেজ ব্যবহার করুন: এটি খুলতে সেই উইন্ডোটি বন্ধ করুন।';

  @override
  String get sendFlatpakUnreadable =>
      'কিছু আইটেম Flatpak থেকে পড়া যাচ্ছে না। ফাইল যোগ করুন দিয়ে সেগুলো বেছে নিন, অথবা এই উইন্ডোটি বন্ধ করে আবার চেষ্টা করুন।';

  @override
  String get sendText => 'লেখা পাঠান';

  @override
  String get sendTextHint => 'যে লেখা পাঠাতে চান তা লিখুন বা পেস্ট করুন';

  @override
  String sendTextTooLong(String size) {
    return 'লেখা সর্বোচ্চ $size হতে পারে। এর চেয়ে বড় লেখা ফাইল হিসেবে পাঠান।';
  }

  @override
  String get sendTextDone => 'লেখাটি সম্পূর্ণ অবস্থায় পৌঁছেছে।';

  @override
  String get sendClipboard => 'ক্লিপবোর্ডের লেখা পাঠান';

  @override
  String get sendClipboardEmpty => 'ক্লিপবোর্ডে কোনো লেখা নেই।';

  @override
  String get receiveOfferText => 'আসা লেখা';

  @override
  String get receiveOfferTextNote =>
      'লেখাটি এখানে দেখানো হয়, সংরক্ষণ করা হয় না।';

  @override
  String get receiveTextDone => 'লেখা গ্রহণ ও যাচাই করা হয়েছে';

  @override
  String get receiveTextDeclined => 'আপনি লেখাটি প্রত্যাখ্যান করেছেন।';

  @override
  String get receiveTextHidden =>
      'লেখায় লুকানো অক্ষর আছে, সেগুলো U+… হিসেবে দেখানো হচ্ছে। কপি করলে লেখাটি ঠিক যেমন এসেছে তেমনই কপি হয়।';

  @override
  String get sendTextHidden =>
      'লেখায় দিক-চিহ্নের মতো লুকানো অক্ষর আছে। সেগুলোও লেখার সঙ্গে পাঠানো হয়।';

  @override
  String get sendClipboardKept =>
      'আগে লেখা লেখাটি রাখা হয়েছে, ক্লিপবোর্ড ব্যবহার করা হয়নি।';

  @override
  String get sendClipboardFilesKept =>
      'আগে বেছে নেওয়া ফাইলগুলো রাখা হয়েছে, ক্লিপবোর্ড ব্যবহার করা হয়নি।';

  @override
  String get sendTextShortened =>
      'লেখার শুধু শুরুটা দেখানো হচ্ছে, পুরোটাই পাঠানো হবে।';

  @override
  String get receiveTextShortened =>
      'লেখার শুধু শুরুটা দেখানো হচ্ছে। লেখা কপি করুন পুরোটাই কপি করে।';

  @override
  String get copyText => 'লেখা কপি করুন';

  @override
  String get textCopied => 'লেখা কপি হয়েছে';

  @override
  String get errorTextDamaged =>
      'লেখাটি সম্পূর্ণ অবস্থায় পৌঁছায়নি, তাই দেখানো হচ্ছে না।';

  @override
  String get setupBackgroundTitle => 'ব্যাকগ্রাউন্ডে ট্রান্সফার চালু রাখুন';

  @override
  String get setupBackgroundBody =>
      'অন্য অ্যাপে গেলে বা স্ক্রিন লক করলেও যাতে ট্রান্সফার চলতে থাকে, সেজন্য TotalDrop-কে ব্যাটারির বিধিনিষেধ ছাড়া চলতে দিন। আপনার শুরু করা কোনো ট্রান্সফার চলার সময়েই কেবল TotalDrop ব্যাকগ্রাউন্ডে কাজ করে।';

  @override
  String get setupBackgroundAllowed =>
      'TotalDrop-এর জন্য Android-এর ব্যাটারি অপ্টিমাইজেশন বন্ধ আছে।';

  @override
  String get setupBackgroundRestricted =>
      'TotalDrop-এর জন্য Android-এর ব্যাটারি অপ্টিমাইজেশন চালু আছে: অন্য অ্যাপে গেলে ট্রান্সফার থেমে যেতে পারে।';

  @override
  String get setupBackgroundBattery => 'ব্যাটারি সেটিংস খুলুন';

  @override
  String get setupBackgroundBatteryHint =>
      'TotalDrop-এর অ্যাপ তথ্য পৃষ্ঠায় \"ব্যাটারি\" খুলে সীমাহীন ব্যবহারের অনুমতি দিন। এই সেটিংসের নাম ফোনভেদে আলাদা হয়।';

  @override
  String setupBackgroundMaker(String maker) {
    return '$maker ফোনের নিজস্ব ব্যাটারি সেভার আছে';
  }

  @override
  String get setupBackgroundMakerBody =>
      'TotalDrop-এর ব্যাটারি সেভারও খুলে \"কোনো বিধিনিষেধ নেই\" বেছে নিন। ফোনে অটোস্টার্ট থাকলে TotalDrop-এর জন্য তা চালু করুন।';

  @override
  String get setupBackgroundMakerOpen => 'TotalDrop-এর ব্যাটারি সেভার খুলুন';

  @override
  String get setupBackgroundAutostart => 'অটোস্টার্ট খুলুন';

  @override
  String get setupBackgroundSkip => 'এখন নয়';

  @override
  String get settingsBackground => 'ব্যাকগ্রাউন্ডে ট্রান্সফার';

  @override
  String get settingsBackgroundOpen => 'ব্যাটারি সেটিংস';

  @override
  String get receiveScanQr => 'QR কোড স্ক্যান করুন';

  @override
  String get receiveScanQrHint =>
      'প্রেরকের স্ক্রিনে থাকা QR কোডের দিকে ক্যামেরা ধরুন।';

  @override
  String get receiveCameraDenied =>
      'ক্যামেরার অনুমতি দেওয়া হয়নি। আপনি এখনও কোডটি টাইপ বা পেস্ট করতে পারেন।';

  @override
  String get receiveCameraUnavailable =>
      'এই ডিভাইসে কোনো ক্যামেরা পাওয়া যায়নি। বদলে কোডটি টাইপ বা পেস্ট করুন।';

  @override
  String get receiveWith => 'TotalDrop দিয়ে গ্রহণ করুন';

  @override
  String get shareText => 'লেখা শেয়ার করুন';

  @override
  String get openLink => 'লিঙ্ক খুলুন';

  @override
  String get openLinkTitle => 'এই লিঙ্কটি খুলবেন?';

  @override
  String get openLinkBody => 'নিচের ঠিকানাটি আপনার ব্রাউজারে খুলবে।';

  @override
  String get openLinkConfirm => 'খুলুন';

  @override
  String get openLinkFailed => 'এই ডিভাইসের কোনো অ্যাপ লিঙ্কটি খুলতে পারেনি।';

  @override
  String get settingsShortcut => 'কীবোর্ড শর্টকাট';

  @override
  String get settingsShortcutBody =>
      'যেকোনো জায়গা থেকে ক্লিপবোর্ডের লেখা পাঠানোর জন্য প্রস্তুত রেখে TotalDrop খুলুন। আপনি কোড তৈরি না করা পর্যন্ত কিছু পাঠানো হয় না।';

  @override
  String get settingsShortcutUnset => 'সেট করা নেই';

  @override
  String get settingsShortcutSet => 'শর্টকাট সেট করুন';

  @override
  String get settingsShortcutChange => 'শর্টকাট বদলান';

  @override
  String get settingsShortcutManual =>
      'এই ডেস্কটপ এখান থেকে অ্যাপের শর্টকাট সেট করে না। আপনার ডেস্কটপ বা উইন্ডো ম্যানেজারের সেটিংসে একটি কী যুক্ত করুন:';

  @override
  String get errorRelayLimitExceeded =>
      'এই স্থানান্তরটি হোস্টেড রিলের আকারের সীমা ছাড়িয়ে গেছে। সরাসরি স্থানান্তরের জন্য গোপনীয়তা মোড বন্ধ করুন অথবা স্ব-হোস্টেড রিলে ব্যবহার করুন।';

  @override
  String get settingsLicenses => 'ওপেন-সোর্স লাইসেন্স';
}
