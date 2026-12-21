# Builds WebRTC's audio processing (echo cancellation, noise suppression,
# automatic volume) for the Windows release, and tells the next build steps
# where it is.
#
# The Rust crate can build WebRTC by itself on Linux, but its build script
# relies on Unix tools, so on Windows it's built here with meson and Visual
# Studio's compiler instead, and the crate is pointed at the result.
#
# Needs Visual Studio's compiler in the environment (the workflow uses
# ilammy/msvc-dev-cmd), meson, ninja and LLVM (for bindgen).
# Run from the repository root.

$ErrorActionPreference = "Stop"
$root = (Get-Location).Path
$work = Join-Path $root "target-webrtc"
$src = Join-Path $work "src"
$build = Join-Path $work "build"
$prefix = Join-Path $work "install"
$libs = Join-Path $work "libs"

function Check($what) {
    if ($LASTEXITCODE -ne 0) { throw "$what failed (exit code $LASTEXITCODE)" }
}

# The WebRTC source that comes with the Rust crate, so the versions match.
cargo fetch --manifest-path desktop/src-tauri/Cargo.toml
Check "cargo fetch"
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
$crate = Get-ChildItem (Join-Path $cargoHome "registry\src\*\webrtc-audio-processing-sys-2.*") -Directory |
    Sort-Object Name | Select-Object -Last 1
if (-not $crate) { throw "webrtc-audio-processing-sys wasn't downloaded" }
Write-Host "Using $($crate.FullName)"

Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $work, $libs | Out-Null
Copy-Item (Join-Path $crate.FullName "webrtc-audio-processing") $src -Recurse

# Static, with the same C runtime Rust uses (/MD). Abseil comes along as a
# meson subproject.
meson setup $build $src --buildtype=release --default-library=static -Db_vscrt=md --prefix=$prefix
Check "meson setup"
meson compile -C $build
Check "meson compile"
meson install -C $build
Check "meson install"

# meson names static libraries libNAME.a even on Windows. Copy each as
# NAME.lib, the name the Visual Studio linker looks for.
$found = Get-ChildItem $build -Recurse -Include "*.a", "*.lib" -File |
    Where-Object { $_.FullName -notmatch "\\(test|tests|testing)\\" }
foreach ($lib in $found) {
    $name = $lib.BaseName -replace "^lib", ""
    Copy-Item $lib.FullName (Join-Path $libs "$name.lib") -Force
}
if (-not (Test-Path (Join-Path $libs "webrtc-audio-processing-2.lib"))) {
    throw "The WebRTC library wasn't built"
}
Write-Host "Libraries:"; Get-ChildItem $libs | ForEach-Object { Write-Host "  $($_.Name)" }

$include = Join-Path $prefix "include\webrtc-audio-processing-2"
$absl = Get-ChildItem (Join-Path $src "subprojects\abseil-cpp-*") -Directory | Select-Object -First 1
if (-not $absl) { throw "Abseil's headers weren't found" }
$defines = "-DWEBRTC_LIBRARY_IMPL -DWEBRTC_WIN -D_WIN32 -DNOMINMAX"

# For the next steps: where the crate finds WebRTC, and the flags its small
# C++ wrapper (cc) and its bindings (bindgen) need.
$llvm = "C:\Program Files\LLVM\bin"
@(
    "WEBRTC_AUDIO_PROCESSING_INCLUDE=$include"
    "WEBRTC_AUDIO_PROCESSING_LIB=$libs"
    "WIRED_WEBRTC_EXTRA_LIBS=$libs"
    "CXXFLAGS=/std:c++17 /EHsc $defines -I`"$($absl.FullName)`""
    "BINDGEN_EXTRA_CLANG_ARGS=$defines -I`"$($absl.FullName)`" -I`"$include`""
    "LIBCLANG_PATH=$llvm"
) | Out-File -FilePath $env:GITHUB_ENV -Encoding utf8 -Append

Write-Host "WebRTC is ready."
