@echo off
setlocal
set PATH=%PATH%;"%LOCALAPPDATA%\Programs\NSIS";"C:\Program Files (x86)\NSIS";"C:\Program Files\NSIS"

set VERSION=2.38.0.0-loq-rust
if not "%1"=="" set VERSION=%1
for /f "tokens=1 delims=-" %%a in ("%VERSION%") do set NUMERIC_VERSION=%%a
for /f %%i in ('powershell -NoProfile -Command "Get-Date -Format yyyyMMdd"') do set BUILD_DATE=%%i

echo ===================================================
echo Building Pure-Rust + Pluto NSIS Installer
echo Version: %VERSION% (Build %BUILD_DATE%)
echo Zero .NET Desktop Runtime required
echo ===================================================

pushd "%~dp0\.."
cargo build --release -j 4 --workspace || exit /b 1
popd

pushd "%~dp0"
if exist "staging" rd /s /q "staging"
mkdir "staging"
copy /Y "..\target\release\lenovo-legion-toolkit.exe" "staging\Lenovo Legion Toolkit.exe" || exit /b 1
copy /Y "..\target\release\llt.exe" "staging\llt.exe" || exit /b 1
copy /Y "..\target\release\llt-probe.exe" "staging\Probe.exe" || exit /b 1
copy /Y "..\target\release\llt-spectrum-tester.exe" "staging\SpectrumTester.exe" || exit /b 1

mkdir "staging\Resources\WPF"
mkdir "staging\Resources\Lib"
mkdir "staging\Resources\Automation"
mkdir "staging\Resources\Macro"
copy /Y "..\..\LenovoLegionToolkit.WPF\Resources\*.resx" "staging\Resources\WPF\" >nul || exit /b 1
copy /Y "..\..\LenovoLegionToolkit.Lib\Resources\*.resx" "staging\Resources\Lib\" >nul || exit /b 1
copy /Y "..\..\LenovoLegionToolkit.Lib.Automation\Resources\*.resx" "staging\Resources\Automation\" >nul || exit /b 1
copy /Y "..\..\LenovoLegionToolkit.Lib.Macro\Resources\*.resx" "staging\Resources\Macro\" >nul || exit /b 1

if not exist "build_installer" mkdir "build_installer"
makensis.exe /DVERSION=%VERSION% /DNUMERIC_VERSION=%NUMERIC_VERSION% /DBUILD_DATE=%BUILD_DATE% make_installer_rust.nsi || exit /b 1
popd

echo [SUCCESS] Installer created in rust\installer\build_installer\
endlocal
