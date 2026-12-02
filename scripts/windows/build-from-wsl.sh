#!/usr/bin/env bash
set -euo pipefail
# One attached terminal owns staging and the native build until cmd.exe exits.
bridge_repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
bridge_profile="$(cd /mnt/c && cmd.exe /d /c 'echo %USERPROFILE%' | tr -d '\r')"
bridge_cache="${BRIDGE_WINDOWS_CACHE:-$(wslpath -u "$bridge_profile")/ShtabiumBridge-build-cache}"
bridge_build_jobs="${BRIDGE_BUILD_JOBS:-0}"
[[ "$bridge_build_jobs" =~ ^[0-6]$ ]] || { echo 'BRIDGE_BUILD_JOBS must be 0 (automatic) through 6.' >&2; exit 2; }
mkdir -p "$bridge_cache"
exec 9>"$bridge_cache/.bridge-stage.lock"
flock -n 9 || { echo 'Another WSL staging/build owner is active; wait for its terminal.' >&2; exit 73; }
python3 "$bridge_repo/scripts/windows/stage-from-wsl.py" "$bridge_cache/source"
cat > "$bridge_cache/build-current.cmd" <<'CMD'
@echo off
setlocal
set "BRIDGE_CACHE=%~dp0"
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
for /f "usebackq delims=" %%I in (`"%VSWHERE%" -latest -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "BRIDGE_VS=%%I"
if not defined BRIDGE_VS (
  echo Visual Studio C++ x64 build tools are required.
  exit /b 1
)
call "%BRIDGE_VS%\VC\Auxiliary\Build\vcvars64.bat" >nul
if errorlevel 1 exit /b 1
set "PATH=%USERPROFILE%\.cargo\bin;%BRIDGE_CACHE%tools\node-v24.21.0-win-x64;%PATH%"
set "CARGO_TARGET_DIR=%BRIDGE_CACHE%source\apps\bridge-manager\src-tauri\target"
cd /d "%BRIDGE_CACHE%source"
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\windows\build-development.ps1 -Configuration Release -BuildJobs "%~1" -OutputDirectory "%USERPROFILE%\ShtabiumBridge-ui-candidate\ShtabiumBridge-Windows-universal-runtime"
exit /b %errorlevel%
CMD
cd "$bridge_cache"
/mnt/c/Windows/System32/cmd.exe /d /c build-current.cmd "$bridge_build_jobs"
