@echo off
rem Builds bin\BtBatteryWidget.exe. Needs Rust plus Visual Studio's C++ tools with the Windows SDK.
cd /d "%~dp0"
for /f "usebackq delims=" %%i in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VS=%%i"
if not defined VS (echo Visual Studio's C++ tools were not found. & exit /b 1)
call "%VS%\VC\Auxiliary\Build\vcvars64.bat" >nul 2>&1
cargo build --release || exit /b 1
if not exist bin mkdir bin
copy /y target\release\BtBatteryWidget.exe bin\ >nul || (echo Could not replace bin\BtBatteryWidget.exe - exit the running widget first. & exit /b 1)
echo Built bin\BtBatteryWidget.exe
