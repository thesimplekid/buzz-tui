{
  description = "Standalone Buzz terminal and GPUI desktop clients";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, rust-overlay }:
    let
      cargoManifest = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      version = cargoManifest.workspace.package.version;
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
        "x86_64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
      mkPkgs = system: import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
      };
      mkRustToolchain = pkgs:
        pkgs.rust-bin.stable."1.100.0".default.override {
          extensions = [ "clippy" "rustfmt" "rust-src" ];
        };
      mkDesktopLinuxLibs = pkgs: with pkgs; [
        fontconfig
        freetype
        libxkbcommon
        openssl
        vulkan-loader
        wayland
        libxcb
        libx11
        libxcursor
        libxi
        libxrandr
      ];
    in
    {
      packages = forAllSystems (system:
        let
          pkgs = mkPkgs system;
          rustToolchain = mkRustToolchain pkgs;
          rustPlatform = pkgs.makeRustPlatform {
            cargo = rustToolchain;
            rustc = rustToolchain;
          };
          isLinux = pkgs.stdenv.hostPlatform.isLinux;
          archSuffix = {
            "aarch64-linux" = "aarch64";
            "x86_64-linux" = "x86_64";
          }.${system} or null;
          desktopLinuxLibs = mkDesktopLinuxLibs pkgs;
          staticBuildInputs = with pkgs.pkgsStatic; [ openssl ];
          staticEnvironment = {
            OPENSSL_STATIC = "1";
            PKG_CONFIG_ALL_STATIC = "1";
            RUSTFLAGS = "-C target-feature=+crt-static";
          };
          commonArgs = {
            pname = "buzz-tui";
            inherit version;
            src = ./.;
            cargoLock = {
              lockFile = ./Cargo.lock;
              allowBuiltinFetchGit = true;
            };
            cargoBuildFlags = [
              "-p"
              "buzz-tui"
            ];
            nativeBuildInputs = with pkgs; [ cmake pkg-config ];
            doCheck = false;
            meta = {
              description = "Ratatui terminal client for Buzz";
              license = pkgs.lib.licenses.asl20;
              mainProgram = "buzz-tui";
            };
          };
          buzzDesktop = rustPlatform.buildRustPackage (commonArgs // {
            pname = "buzz-desktop";
            cargoBuildFlags = [
              "-p"
              "buzz-desktop"
            ];
            nativeBuildInputs = with pkgs; [ cmake pkg-config makeWrapper ];
            buildInputs = if isLinux then desktopLinuxLibs else with pkgs; [ openssl ];
            postFixup = pkgs.lib.optionalString isLinux ''
              wrapProgram "$out/bin/buzz-desktop" \
                --prefix LD_LIBRARY_PATH : "${pkgs.lib.makeLibraryPath desktopLinuxLibs}"
            '';
            meta = {
              description = "Native GPUI desktop client for Buzz";
              license = pkgs.lib.licenses.asl20;
              mainProgram = "buzz-desktop";
            };
          });
          buzzTuiStatic = pkgs.pkgsStatic.rustPlatform.buildRustPackage (commonArgs // staticEnvironment // {
            buildInputs = staticBuildInputs;
            postInstall = ''
              mv "$out/bin/buzz-tui" \
                "$out/bin/buzz-tui-${version}-${archSuffix}"
            '';
            meta = commonArgs.meta // {
              mainProgram = "buzz-tui-${version}-${archSuffix}";
            };
          });
        in
        {
          default = rustPlatform.buildRustPackage (commonArgs // {
            buildInputs = with pkgs; [ openssl ];
          });
          buzz-desktop = buzzDesktop;
        } // pkgs.lib.optionalAttrs isLinux {
          buzz-tui-static = buzzTuiStatic;
          buzz-tui-bundle = pkgs.runCommand "buzz-tui-${version}-${archSuffix}-bundle"
            {
              nativeBuildInputs = with pkgs; [ gzip gnutar ];
            } ''
            set -euo pipefail
            bundle_dir="$TMPDIR/buzz-tui-${version}-${archSuffix}"
            mkdir -p "$bundle_dir" "$out"
            install -m755 \
              "${buzzTuiStatic}/bin/buzz-tui-${version}-${archSuffix}" \
              "$bundle_dir/buzz-tui"
            tar \
              --sort=name \
              --mtime='@1' \
              --owner=0 \
              --group=0 \
              --numeric-owner \
              -C "$bundle_dir" \
              -cf - \
              buzz-tui \
              | gzip -n > "$out/buzz-tui-${version}-${archSuffix}.tar.gz"
          '';
        });

      devShells = forAllSystems (system:
        let
          pkgs = mkPkgs system;
          rustToolchain = mkRustToolchain pkgs;
          isLinux = pkgs.stdenv.hostPlatform.isLinux;
          desktopLinuxLibs = mkDesktopLinuxLibs pkgs;
        in
        {
          default = pkgs.mkShell ({
            packages = (with pkgs; [
              cmake
              just
              pkg-config
            ]) ++ [ rustToolchain ];
            buildInputs = if isLinux then desktopLinuxLibs else with pkgs; [ openssl ];
          } // pkgs.lib.optionalAttrs isLinux {
            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath desktopLinuxLibs;
          });
        });
    };
}
