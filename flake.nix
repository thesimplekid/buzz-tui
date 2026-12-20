{
  description = "Standalone Buzz terminal client";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs = { self, nixpkgs }:
    let
      cargoManifest = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      version = cargoManifest.workspace.package.version;
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
        "x86_64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
    in
    {
      packages = forAllSystems (system:
        let
          pkgs = import nixpkgs { inherit system; };
          archSuffix = {
            "aarch64-linux" = "aarch64";
            "x86_64-linux" = "x86_64";
          }.${system} or null;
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
          default = pkgs.rustPlatform.buildRustPackage (commonArgs // {
            buildInputs = with pkgs; [ openssl ];
          });
        } // pkgs.lib.optionalAttrs pkgs.stdenv.isLinux {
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
          pkgs = import nixpkgs { inherit system; };
        in
        {
          default = pkgs.mkShell {
            packages = with pkgs; [
              cargo
              clippy
              cmake
              just
              pkg-config
              rustc
              rustfmt
            ];
          };
        });
    };
}
