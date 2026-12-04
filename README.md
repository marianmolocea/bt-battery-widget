<div align="center">

# 🔋 Bluetooth Battery Widget

**See the battery level of your Bluetooth devices right on the Windows desktop.**

![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)
![.NET Framework](https://img.shields.io/badge/.NET%20Framework-4.x-512BD4)
![No install](https://img.shields.io/badge/dependencies-none-success)

<img src="docs/widget.svg" alt="Widget preview" width="280">

</div>

## ✨ Features

- 🖥️ **A real desktop widget.** It sits on the desktop behind your apps and stays visible when you press <kbd>Win</kbd>+<kbd>D</kbd>.
- 🎧 **Shows connected devices only.** Each device gets a colour-coded bar: 🟢 50% and up, 🟡 20–49%, 🔴 below 20%.
- ✅ **You pick the devices.** Right-click → **Devices** to add or remove any paired device.
- 🔄 **Refreshes every 5 minutes.** Click **↻** to refresh now.
- 🚀 **Can start with Windows.** Turn it on from the right-click menu.
- 🪶 **One small exe.** No installer, no background services and no admin rights.

## 🚀 Get started

```powershell
git clone https://github.com/marianmolocea/bt-battery-widget
cd bt-battery-widget
.\build.cmd
.\bin\BtBatteryWidget.exe
```

`build.cmd` uses the C# compiler that ships with Windows, so you don't need Visual Studio or the .NET SDK.

## 🖱️ Using it

| Action | How |
| --- | --- |
| Move the widget | Drag it |
| Refresh now | Click **↻** or right-click → **Refresh now** |
| Add or remove devices | Right-click → **Devices** |
| Start with Windows | Right-click → **Start with Windows** |
| Quit | Right-click → **Exit** |

> [!NOTE]
> Only devices that report their battery level to Windows show a percentage. Other devices show **—**. Settings are saved in `%LOCALAPPDATA%\BtBatteryWidget\config.txt`.
