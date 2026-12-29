# Single source of truth for the toolchain and native libraries, shared by
# devenv.nix and flake.nix so both always use the same versions.
pkgs: rec {
  toolchain = with pkgs; [ rustc cargo clippy rustfmt ];
  nativeBuildInputs = with pkgs; [ pkg-config mold ];
  buildInputs = with pkgs; [ fontconfig freetype libxkbcommon wayland vulkan-loader ];
  # Libraries opened with dlopen at run time.
  runtimeLibs = with pkgs; [ vulkan-loader wayland libxkbcommon libGL fontconfig freetype ];
}
