@echo off
setlocal EnableExtensions DisableDelayedExpansion
set "rc=1"
pushd "%~dp0" || goto :finish
if not "%~1"=="" if /i not "%~1"=="--no-pause" (
    echo Usage: build.bat [--no-pause]
    goto :done
)

echo [1/4] Checking Rust toolchain...
where.exe /q $PATH:cargo.exe
if not errorlevel 1 goto :check
set "tools=D:\dev\one-resume-rust"
if not exist "%tools%\build\rust\bin\cargo.exe" goto :missing
set "CARGO_HOME=%tools%\cargo"
set "PATH=%tools%\build\rust\bin;%tools%\build\rust\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained;%PATH%"

:check
cargo.exe --version || goto :missing
rustc.exe --version || goto :missing
set "CARGO_TARGET_DIR=target"
echo [2/4] Resolving locked dependencies and running tests...
cargo.exe test --locked || goto :done
echo [3/4] Building Release...
cargo.exe build --release --locked || goto :done

echo [4/4] Verifying and publishing dist\one-resume.exe...
powershell.exe -NoProfile -NonInteractive -Command ^
    "$ErrorActionPreference='Stop';" ^
    "$src = (Get-Item -LiteralPath 'target\release\one-resume.exe').FullName;" ^
    "$dir = [IO.Directory]::CreateDirectory('dist').FullName;" ^
    "$dest = Join-Path $dir 'one-resume.exe';" ^
    "$tmp = Join-Path $dir ([IO.Path]::GetRandomFileName());" ^
    "[IO.File]::Copy($src, $tmp);" ^
    "try {" ^
    "  if ((Get-FileHash -LiteralPath $src).Hash -ne (Get-FileHash -LiteralPath $tmp).Hash) { throw 'SHA-256 mismatch' };" ^
    "  if ([IO.File]::Exists($dest)) { [IO.File]::Replace($tmp,$dest,[System.Management.Automation.Language.NullString]::Value) } else { [IO.File]::Move($tmp,$dest) }" ^
    "} finally { if ([IO.File]::Exists($tmp)) { [IO.File]::Delete($tmp) } }"
if errorlevel 1 goto :done
echo Build successful: dist\one-resume.exe
set "rc=0"
goto :done

:missing
echo Install Rust for Windows x64 from https://rustup.rs/ and reopen this script.
:done
popd
:finish
if not "%rc%"=="0" echo Build failed. Check the error above and close any running copy before retrying.
if /i not "%~1"=="--no-pause" pause
exit /b %rc%
