# Checks and builds the app in a Podman container, runs its tests on Windows and puts the
# program into dist. Rust does not need to be installed.
# After changing the Containerfile, run: podman rmi pedal-desktop-build
$ErrorActionPreference = 'Stop'
$parent = Split-Path $PSScriptRoot

podman image exists pedal-desktop-build
if ($LASTEXITCODE -ne 0) {
    podman build -t pedal-desktop-build $PSScriptRoot
    if ($LASTEXITCODE -ne 0) { throw 'Image build failed.' }
}

# Old test programs are removed, so that only the new one runs below.
$steps = @'
set -e
mkdir -p target dist
find target -name 'pedal_desktop-*.exe' -delete
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --lib --no-run
cargo build --locked --release
cp target/x86_64-pc-windows-gnu/release/pedal-desktop.exe dist/
# This kind of build needs the DLL next to the program. The released exe does not.
find target -path '*release*x64/WebView2Loader.dll' -exec cp {} dist/ \;
'@ -replace "`r", ''
podman run --rm `
    -v "${PSScriptRoot}:/work/pedal-desktop" `
    -v "${parent}/record-rs:/work/record-rs:ro" `
    -v "${parent}/pedal-rs:/work/pedal-rs:ro" `
    -v pedal-desktop-cache:/usr/local/cargo/registry `
    pedal-desktop-build sh -c $steps
if ($LASTEXITCODE -ne 0) { throw 'A check failed.' }

& (Get-ChildItem "$PSScriptRoot/target" -Recurse -Filter 'pedal_desktop-*.exe').FullName
if ($LASTEXITCODE -ne 0) { throw 'Tests failed.' }
