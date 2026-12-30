# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

{
  description = "TotalDrop — send files straight to another device, end-to-end encrypted";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
    }:
    let
      supportedSystems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs supportedSystems;

      workspaceCargo = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      linuxCargo = builtins.fromTOML (builtins.readFile ./linux/Cargo.toml);
      rustToolchainToml = builtins.fromTOML (builtins.readFile ./rust-toolchain.toml);

      desktopVersion = linuxCargo.package.version;
      cliVersion = workspaceCargo.workspace.package.version;
      rustChannel = rustToolchainToml.toolchain.channel;

      mkPkgs =
        system:
        import nixpkgs {
          inherit system;
          overlays = [ (import rust-overlay) ];
        };

      # nixpkgs builds dbus-daemon with --datadir=/etc --sysconfdir=/etc while
      # installing session.conf under $out/share/dbus-1/session.conf. In the
      # Nix build sandbox and on non-NixOS hosts /etc/dbus-1/session.conf is
      # absent, so rewrite --session to the store session.conf when unreadable.
      mkDbusDaemon =
        pkgs:
        pkgs.writeShellScriptBin "dbus-daemon" ''
          if [ -r /etc/dbus-1/session.conf ]; then
            exec "${pkgs.lib.getBin pkgs.dbus}/bin/dbus-daemon" "$@"
          fi
          args=()
          for arg in "$@"; do
            if [ "$arg" = "--session" ]; then
              args+=("--config-file=${pkgs.dbus}/share/dbus-1/session.conf")
            else
              args+=("$arg")
            fi
          done
          exec "${pkgs.lib.getBin pkgs.dbus}/bin/dbus-daemon" "''${args[@]}"
        '';
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = mkPkgs system;
          lib = pkgs.lib;

          rustToolchain = pkgs.rust-bin.stable.${rustChannel}.minimal;
          rustPlatform = pkgs.makeRustPlatform {
            cargo = rustToolchain;
            rustc = rustToolchain;
          };

          src = lib.fileset.toSource {
            root = ./.;
            fileset = lib.fileset.unions [
              ./Cargo.toml
              ./Cargo.lock
              ./crates
              ./l10n
              ./linux
              ./server/totaldrop-rendezvous
              ./server/totaldrop-relay
              ./app/rust
              ./packaging/linux
              ./packaging/flatpak/app.totaldrop.TotalDrop.yml
              ./LICENSES
              ./LICENSING.md
            ];
          };

          qtBuildEnv = pkgs.qt6.env "totaldrop-qt6-env" [ pkgs.qt6.qtdeclarative ];
          dbusDaemon = mkDbusDaemon pkgs;

          totaldrop = rustPlatform.buildRustPackage {
            pname = "totaldrop";
            version = desktopVersion;
            inherit src;

            cargoLock = {
              lockFile = ./Cargo.lock;
            };

            cargoBuildFlags = [
              "-p"
              "totaldrop-linux"
              "-p"
              "totaldrop-cli"
            ];
            cargoTestFlags = [
              "-p"
              "totaldrop-linux"
              "-p"
              "totaldrop-proto"
            ];

            nativeBuildInputs = [
              pkgs.pkg-config
              pkgs.qt6.wrapQtAppsHook
              pkgs.wayland-scanner
            ];

            buildInputs = [
              pkgs.qt6.qtbase
              pkgs.qt6.qtdeclarative
              pkgs.qt6.qtwayland
              pkgs.qt6.qtsvg
              pkgs.wayland
              pkgs.wayland-protocols
            ];

            nativeCheckInputs = [
              dbusDaemon
            ];

            env = {
              # Omit build timestamps from embedded Qt resources (reproducible builds).
              CXX_QT_AUTORCC_OPTIONS = "--format-version:1:--no-zstd";
            };

            # CXX-Qt needs a single unified Qt prefix containing both qtbase and
            # qtdeclarative headers, .prl files, and libexec tools (qmlcachegen).
            # Export QMAKE in preConfigure because qtbase-setup-hook overwrites it.
            preConfigure = ''
              export QMAKE="${qtBuildEnv}/bin/qmake"
            '';

            preCheck = ''
              export HOME="$TMPDIR"
            '';

            installPhase = ''
              runHook preInstall
              sh packaging/linux/install.sh "" "$out" "target/${pkgs.stdenv.hostPlatform.rust.cargoShortTarget}/release"
              install -Dm644 -t "$out/share/licenses/totaldrop" \
                LICENSES/GPL-3.0-or-later.txt \
                LICENSES/MIT.txt \
                LICENSES/Apache-2.0.txt \
                LICENSING.md
              runHook postInstall
            '';

            # Wrap only the Qt desktop binary; keep the pure-Rust CLI unwrapped.
            dontWrapQtApps = true;
            postFixup = ''
              wrapQtApp "$out/bin/totaldrop-desktop"
            '';

            doInstallCheck = true;
            installCheckPhase = ''
              runHook preInstallCheck
              cli_out=$("$out/bin/totaldrop" --version)
              printf '%s\n' "$cli_out"
              printf '%s\n' "$cli_out" | grep -qxF "totaldrop ${cliVersion}"
              gui_out=$(QT_QPA_PLATFORM=offscreen "$out/bin/totaldrop-desktop" --version)
              printf '%s\n' "$gui_out"
              printf '%s\n' "$gui_out" | grep -qxF "totaldrop-desktop ${desktopVersion}"
              runHook postInstallCheck
            '';

            meta = {
              description = "Send files straight to another device, end-to-end encrypted";
              homepage = "https://totaldrop.app";
              license = with lib.licenses; [
                gpl3Plus
                mit
                asl20
              ];
              mainProgram = "totaldrop-desktop";
              platforms = supportedSystems;
            };
          };

          totaldrop-cli = rustPlatform.buildRustPackage {
            pname = "totaldrop-cli";
            version = cliVersion;
            inherit src;

            cargoLock = {
              lockFile = ./Cargo.lock;
            };

            cargoBuildFlags = [
              "-p"
              "totaldrop-cli"
            ];
            cargoTestFlags = [
              "-p"
              "totaldrop-cli"
              "-p"
              "totaldrop-proto"
            ];
            # buildRustPackage runs cargo test in release mode, where:
            # - loopback QUIC throughput exceeds sender_stops_mid_folder's
            #   mid-stream byte budget before the stop fires; and
            # - TOTALDROP_TEST_GATEWAY is gated on #[cfg(debug_assertions)] in
            #   crates/totaldrop-cli/src/main.rs, so the two unix_signals PCP
            #   mock-gateway tests cannot reach a local stub router in release
            #   builds. Core CI covers all three in debug mode.
            checkFlags = [
              "--skip=sender_stops_mid_folder"
              "--skip=unix_signals::sigterm_and_sighup_stop_send_and_release_router_port"
              "--skip=unix_signals::sighup_at_the_offer_declines_and_releases_router_port"
            ];

            preCheck = ''
              export HOME="$TMPDIR"
            '';

            postInstall = ''
              install -Dm644 -t "$out/share/licenses/totaldrop-cli" \
                LICENSES/GPL-3.0-or-later.txt \
                LICENSES/MIT.txt \
                LICENSES/Apache-2.0.txt \
                LICENSING.md
            '';

            doInstallCheck = true;
            installCheckPhase = ''
              runHook preInstallCheck
              cli_out=$("$out/bin/totaldrop" --version)
              printf '%s\n' "$cli_out"
              printf '%s\n' "$cli_out" | grep -qxF "totaldrop ${cliVersion}"
              runHook postInstallCheck
            '';

            meta = {
              description = "TotalDrop command-line client — send files straight to another device, end-to-end encrypted";
              homepage = "https://totaldrop.app";
              license = with lib.licenses; [
                gpl3Plus
                mit
                asl20
              ];
              mainProgram = "totaldrop";
              platforms = supportedSystems;
            };
          };
        in
        {
          default = totaldrop;
          inherit totaldrop totaldrop-cli;
        }
      );

      apps = forAllSystems (system: {
        default = {
          type = "app";
          program = "${self.packages.${system}.totaldrop}/bin/totaldrop-desktop";
          meta.description = "TotalDrop desktop application for Linux";
        };
        totaldrop-desktop = {
          type = "app";
          program = "${self.packages.${system}.totaldrop}/bin/totaldrop-desktop";
          meta.description = "TotalDrop desktop application for Linux";
        };
        totaldrop-cli = {
          type = "app";
          program = "${self.packages.${system}.totaldrop-cli}/bin/totaldrop";
          meta.description = "TotalDrop command-line client";
        };
      });

      devShells = forAllSystems (
        system:
        let
          pkgs = mkPkgs system;
          rustDevToolchain = pkgs.rust-bin.stable.${rustChannel}.minimal.override {
            extensions = rustToolchainToml.toolchain.components;
          };
          qtBuildEnv = pkgs.qt6.env "totaldrop-qt6-env" [ pkgs.qt6.qtdeclarative ];
          dbusDaemon = mkDbusDaemon pkgs;
        in
        {
          default = pkgs.mkShell {
            name = "totaldrop-dev";
            packages = [
              rustDevToolchain
              pkgs.pkg-config
              dbusDaemon
              pkgs.qt6.qtbase
              pkgs.qt6.qtdeclarative
              pkgs.qt6.qtwayland
              pkgs.qt6.qtsvg
              pkgs.wayland
              pkgs.wayland-protocols
              pkgs.wayland-scanner
            ];

            shellHook = ''
              export QMAKE="${qtBuildEnv}/bin/qmake"
              export CXX_QT_AUTORCC_OPTIONS="--format-version:1:--no-zstd"
            '';
          };
        }
      );
    };
}
