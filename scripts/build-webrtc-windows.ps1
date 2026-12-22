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

# A previous run's result (restored by the workflow's cache) is reused.
$cached = (Test-Path (Join-Path $libs "webrtc-audio-processing-2.lib")) -and
    (Test-Path (Join-Path $prefix "include")) -and
    (Test-Path (Join-Path $src "subprojects"))
if ($cached) {
    Write-Host "Reusing the WebRTC build from the cache."
} else {
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force $work, $libs | Out-Null
    Copy-Item (Join-Path $crate.FullName "webrtc-audio-processing") $src -Recurse

    # Static, with the C runtime built in (/MT), like the Rust side
    # (crt-static, set by the workflow): WIRED then doesn't need the Visual
    # C++ Redistributable installed. Abseil comes along as a meson subproject. C++20: some WebRTC files use C++20 initializers, which
    # GCC and Clang accept in C++17 mode but Visual Studio doesn't.
    meson setup $build $src --buildtype=release --default-library=static -Db_vscrt=mt -Dcpp_std=c++20 --prefix=$prefix
    Check "meson setup"
    # Keep the output, so the real compiler errors can be shown on failure.
    $log = Join-Path $work "compile.log"
    # -k0: keep going after an error, so one run shows every file that fails.
    meson compile -C $build --ninja-args=-k0 2>&1 | Tee-Object -FilePath $log
    if ($LASTEXITCODE -ne 0) {
        $errors = Select-String -Path $log -Pattern "error C|fatal error|FAILED:" | Select-Object -First 60
        Write-Host "----- compiler errors -----"
        $errors | ForEach-Object { Write-Host $_.Line }
        # The first few also show on the run's summary page.
        $errors | Select-Object -First 5 | ForEach-Object { Write-Host "::error::$($_.Line)" }
        throw "meson compile failed (exit code $LASTEXITCODE)"
    }
    meson install -C $build
    Check "meson install"

    # meson names static libraries libNAME.a even on Windows. Copy each as
    # NAME.lib, the name the Visual Studio linker looks for. Only those: the
    # build also makes demo programs, whose .lib files would make WIRED
    # depend on those programs' .exe files.
    $found = Get-ChildItem $build -Recurse -Filter "lib*.a" -File |
        Where-Object { $_.FullName -notmatch "\\(test|tests|testing|examples)\\" }
    foreach ($lib in $found) {
        $name = $lib.BaseName -replace "^lib", ""
        Copy-Item $lib.FullName (Join-Path $libs "$name.lib") -Force
    }
    if (-not (Test-Path (Join-Path $libs "webrtc-audio-processing-2.lib"))) {
        throw "The WebRTC library wasn't built"
    }
}
Write-Host "Libraries:"; Get-ChildItem $libs | ForEach-Object { Write-Host "  $($_.Name)" }

$include = Join-Path $prefix "include\webrtc-audio-processing-2"
$absl = Get-ChildItem (Join-Path $src "subprojects\abseil-cpp-*") -Directory | Select-Object -First 1
if (-not $absl) { throw "Abseil's headers weren't found" }
$defines = "-DWEBRTC_LIBRARY_IMPL -DWEBRTC_WIN -D_WIN32 -DNOMINMAX"
# Clang older than the Visual Studio C++ library expects is refused unless
# this is set (Microsoft's switch for that check).
$clangOk = "-D_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH"
# Visual Studio's own clang-cl matches its C++ library; fall back to PATH.
$clangCl = Join-Path $env:VCINSTALLDIR "Tools\Llvm\x64\bin\clang-cl.exe"
if (-not (Test-Path $clangCl)) { $clangCl = "clang-cl" }
Write-Host "Wrapper compiler: $clangCl"
# cc splits flags on spaces and keeps quotes, so no quotes; these paths
# have no spaces.
if ("$($absl.FullName)$include" -match " ") { throw "A build path has a space in it" }

# For the next steps: where the crate finds WebRTC, and the flags its small
# C++ wrapper (cc) and its bindings (bindgen) need.
$llvm = "C:\Program Files\LLVM\bin"
@(
    "WEBRTC_AUDIO_PROCESSING_INCLUDE=$include"
    "WEBRTC_AUDIO_PROCESSING_LIB=$libs"
    "WIRED_WEBRTC_EXTRA_LIBS=$libs"
    "CXXFLAGS=/std:c++20 /EHsc $defines $clangOk -I$($absl.FullName)"
    # The crate's wrapper is built with GCC-style flags that Visual Studio's
    # cl rejects; clang-cl accepts them and makes compatible objects.
    "CXX_x86_64_pc_windows_msvc=$clangCl"
    # bindgen splits this like a Unix shell (a backslash escapes the next
    # character), so it gets forward slashes.
    "BINDGEN_EXTRA_CLANG_ARGS=$defines $clangOk -I$($absl.FullName -replace '\\', '/') -I$($include -replace '\\', '/')"
    "LIBCLANG_PATH=$llvm"
) | Out-File -FilePath $env:GITHUB_ENV -Encoding utf8 -Append

Write-Host "WebRTC is ready."
