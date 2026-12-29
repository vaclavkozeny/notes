{ pkgs, lib, ... }:
let
  deps = import ./nix/deps.nix pkgs;
  # Every heavy command runs with low priority and at most half of the threads.
  limits = ''
    half=$(( $(nproc) / 2 )); [ "$half" -ge 1 ] || half=1
    export CARGO_BUILD_JOBS=$half RUST_TEST_THREADS=$half
  '';
  gentle = "nice -n 15 ionice -c 3";
in
{
  packages = deps.toolchain ++ deps.nativeBuildInputs ++ deps.buildInputs
    ++ (with pkgs; [ rust-analyzer git wl-clipboard poppler-utils ]);

  env.LD_LIBRARY_PATH = lib.makeLibraryPath deps.runtimeLibs;

  enterShell = limits;

  scripts.build.exec = ''${limits} exec ${gentle} cargo build "$@"'';
  scripts.check.exec = ''${limits} exec ${gentle} cargo check --workspace --all-targets "$@"'';
  # Not named `test`: the shell builtin of that name would win over PATH.
  scripts.tests.exec = ''${limits} exec ${gentle} cargo test --workspace "$@"'';
  scripts.lint.exec = ''
    ${limits}
    cargo fmt --all --check && exec ${gentle} cargo clippy --workspace --all-targets "$@" -- -D warnings
  '';
  scripts.nix-build-gentle.exec = ''exec ${gentle} nix build --max-jobs 1 --cores 4 "$@"'';
}
