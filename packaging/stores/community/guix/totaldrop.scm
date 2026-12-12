;;; SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
;;; SPDX-License-Identifier: GPL-3.0-or-later

(define-module (community packages totaldrop)
  #:use-module (guix packages)
  #:use-module (guix download)
  #:use-module (guix build-system cargo)
  #:use-module ((guix licenses) #:prefix license:)
  #:use-module (gnu packages freedesktop)
  #:use-module (gnu packages qt)
  #:use-module (gnu packages pkg-config)
  #:use-module (gnu packages xorg))

(define-public totaldrop
  (package
    (name "totaldrop")
    (version "0.3.0-beta.7")
    (source
     (origin
       (method url-fetch)
       (uri (string-append "https://github.com/totaldrop-app/totaldrop/archive/refs/tags/linux-v"
                           version ".tar.gz"))
       (sha256
        (base32 "0000000000000000000000000000000000000000000000000000"))))
    (build-system cargo-build-system)
    (inputs
     (list libxcb qtbase-6 qtdeclarative-6 qtsvg-6 qtwayland-6 wayland))
    (native-inputs
     (list pkg-config wayland wayland-protocols))
    (arguments
     `(#:cargo-build-flags '("-p" "totaldrop-linux" "-p" "totaldrop-cli")
       #:phases
       (modify-phases %standard-phases
         (add-before 'build 'set-rcc-options
           (lambda _
             (setenv "CXX_QT_AUTORCC_OPTIONS" "--format-version:1:--no-zstd")))
         (replace 'install
           (lambda* (#:key outputs #:allow-other-keys)
             (let ((out (assoc-ref outputs "out")))
               (invoke "sh" "packaging/linux/install.sh" "" out "target/release")))))))
    (home-page "https://totaldrop.app")
    (synopsis "Send files straight to another device, end-to-end encrypted")
    (description "TotalDrop is an end-to-end encrypted file transfer tool with
native desktop integration for Linux environments.")
    (license (list license:gpl3+ license:expat license:asl2.0))))
