@echo off
rem Builds bin\BtBatteryWidget.exe with the C# compiler that ships with Windows (.NET Framework 4).
cd /d "%~dp0"
if not exist bin mkdir bin
"%WINDIR%\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe /optimize /out:bin\BtBatteryWidget.exe ^
  /r:System.Management.dll /r:System.Windows.Forms.dll /r:System.Drawing.dll /r:System.Core.dll src\BtBatteryWidget.cs
