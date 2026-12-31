{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    flake-parts.url = "github:hercules-ci/flake-parts";
    systems.url = "github:nix-systems/default";
    rust-overlay.url = "github:oxalica/rust-overlay";
  };

  outputs = inputs:
    inputs.flake-parts.lib.mkFlake { inherit inputs; } {
      systems = import inputs.systems;
      perSystem = { config, self', pkgs, lib, system, ... }:
        let
          cargoToml = builtins.fromTOML (builtins.readFile ./Cargo.toml);

          runtimeDeps = with pkgs;
            [ openssl ]
            ++ lib.optionals stdenv.hostPlatform.isLinux [ alsa-lib ];
          featureDeps = {
            text-to-speech = with pkgs; [ speechd ];
          };
          allFeatureDeps = runtimeDeps ++ lib.concatLists (lib.attrValues featureDeps);
          buildDeps = with pkgs; [ pkg-config rustPlatform.bindgenHook ];
          devDeps = with pkgs; [ gdb asciinema ];

          withFeatures = features: {
            inherit (cargoToml.package) name version;
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            buildFeatures = features;
            nativeBuildInputs = buildDeps;
            buildInputs =
              runtimeDeps
              ++ lib.concatMap (f: featureDeps.${f} or []) features;
            doCheck = false; # Some tests require networking
          };

          mkDevShell = rustc:
            pkgs.mkShell {
              shellHook = ''
                export RUST_SRC_PATH=${pkgs.rustPlatform.rustLibSrc}
              '';
              buildInputs = allFeatureDeps;
              nativeBuildInputs = buildDeps ++ devDeps ++ [ rustc ];
            };
        in {
          _module.args.pkgs = import inputs.nixpkgs {
            inherit system;
            overlays = [ (import inputs.rust-overlay) ];
          };
          packages.default = self'.packages.blightfugue;
          devShells.default = self'.devShells.nightly;

          # BlightFugue w/ text to speech enabled.
          packages.blightfugue-tts =
            pkgs.rustPlatform.buildRustPackage (withFeatures ["audio" "text-to-speech"]);
          # BlightFugue w/o text to speech enabled.
          packages.blightfugue =
            pkgs.rustPlatform.buildRustPackage (withFeatures ["audio"]);

          # Nightly Rust dev env
          devShells.nightly = (mkDevShell (pkgs.rust-bin.selectLatestNightlyWith
            (toolchain: toolchain.default)));
          # Stable Rust dev env
          devShells.stable = (mkDevShell pkgs.rust-bin.stable.latest.default);
        };
    };
}
