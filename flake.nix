{
  description = "Native markdown notes (Rust + GPUI)";

  # Keep in sync with devenv.yaml.
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/08188e72276848880a783b2a36619fe3766f3173";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      inherit (pkgs) lib;
      deps = import ./nix/deps.nix pkgs;
    in
    {
      packages.${system} =
        let
          build = pname: pkgs.rustPlatform.buildRustPackage {
            inherit pname;
            version = "0.1.0";
            src = lib.fileset.toSource {
              root = ./.;
              fileset = lib.fileset.unions [
                ./.cargo ./Cargo.toml ./Cargo.lock ./crates ./prototypes
              ];
            };
            cargoLock.lockFile = ./Cargo.lock;
            cargoBuildFlags = [ "-p" pname ];
            # Tests run in the devenv shell, not a second time here.
            doCheck = false;
            nativeBuildInputs = deps.nativeBuildInputs ++ [ pkgs.makeWrapper ];
            inherit (deps) buildInputs;
            postInstall = ''
              wrapProgram $out/bin/${pname} \
                --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath deps.runtimeLibs}
            '';
            meta.mainProgram = pname;
          };
        in
        {
          default = build "notes";
          phase0 = build "phase0";
        };
    };
}
