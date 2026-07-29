{
  description = "Standalone Buzz terminal client";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    buzz-src = {
      url = "github:thesimplekid/buzz/151317f568c9ffef63886db7051ad5966bffcd59";
      flake = false;
    };
  };

  outputs = { self, nixpkgs, buzz-src }:
    let
      cargoManifest = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      version = cargoManifest.package.version;
      buzzRev = cargoManifest.dependencies.buzz-client.rev;
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
        "x86_64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
    in
    assert buzz-src.rev == buzzRev;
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
          buzzSidecarsStatic = pkgs.pkgsStatic.rustPlatform.buildRustPackage (staticEnvironment // {
            pname = "buzz-tui-sidecars";
            inherit version;
            src = buzz-src;
            cargoLock = {
              lockFile = "${buzz-src}/Cargo.lock";
              allowBuiltinFetchGit = true;
            };
            cargoBuildFlags = [
              "-p"
              "buzz-acp"
              "-p"
              "buzz-dev-mcp"
            ];
            nativeBuildInputs = with pkgs; [ cmake pkg-config ];
            buildInputs = staticBuildInputs;
            doCheck = false;
            CARGO_PROFILE_RELEASE_LTO = "thin";
            CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "1";
            CARGO_PROFILE_RELEASE_PANIC = "abort";
            CARGO_PROFILE_RELEASE_STRIP = "debuginfo";
            installPhase = ''
              runHook preInstall
              mkdir -p "$out/bin"
              install -m755 \
                "$(find target -type f -path '*/release/buzz-acp' -print -quit)" \
                "$out/bin/buzz-acp"
              install -m755 \
                "$(find target -type f -path '*/release/buzz-dev-mcp' -print -quit)" \
                "$out/bin/buzz-dev-mcp"
              runHook postInstall
            '';
          });
        in
        {
          default = pkgs.rustPlatform.buildRustPackage (commonArgs // {
            buildInputs = with pkgs; [ openssl ];
          });
        } // pkgs.lib.optionalAttrs pkgs.stdenv.isLinux {
          buzz-tui-static = buzzTuiStatic;
          buzz-sidecars-static = buzzSidecarsStatic;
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
            install -m755 \
              "${buzzSidecarsStatic}/bin/buzz-acp" \
              "$bundle_dir/buzz-acp"
            install -m755 \
              "${buzzSidecarsStatic}/bin/buzz-dev-mcp" \
              "$bundle_dir/buzz-dev-mcp"
            tar \
              --sort=name \
              --mtime='@1' \
              --owner=0 \
              --group=0 \
              --numeric-owner \
              -C "$bundle_dir" \
              -cf - \
              buzz-tui buzz-acp buzz-dev-mcp \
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
