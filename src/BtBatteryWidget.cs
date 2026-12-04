// Bluetooth battery desktop widget. Drag to move; right-click for Refresh / Devices / Start with Windows / Exit.
// Battery levels are the ones Windows itself reads (same as Settings > Bluetooth & devices).
// Written for the C# 5 compiler that ships with Windows (.NET Framework 4), so no newer syntax.
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Management;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

class Device
{
    public string Mac, Name;
    public int? Battery;
    public bool Connected;
}

static class Bluetooth
{
    const string BatKey = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";   // DEVPKEY_Bluetooth_Battery
    const string ConKey = "{83DA6326-97A6-4088-9453-A1923F573B29} 15";  // DEVPKEY_Device_IsConnected
    // Every node of a device (its main node and its profile nodes) ends with the device's address.
    static readonly Regex MacAtEnd = new Regex(@"([0-9A-F]{12})(_C\d+)?$", RegexOptions.IgnoreCase);
    static readonly Regex MainNode = new Regex(@"^BTH(ENUM|LE)\\DEV_", RegexOptions.IgnoreCase);

    // One entry per paired Bluetooth device. Takes a few seconds, so call it off the UI thread.
    public static List<Device> Read()
    {
        var byMac = new Dictionary<string, Device>();
        var query = new ManagementObjectSearcher(
            @"SELECT * FROM Win32_PnPEntity WHERE DeviceID LIKE 'BTHENUM\\%' OR DeviceID LIKE 'BTHLE\\%'");
        foreach (ManagementObject o in query.Get())
        {
            string id = (string)o["DeviceID"];
            Match m = MacAtEnd.Match(id);
            if (!m.Success) continue;
            string mac = m.Groups[1].Value.ToUpperInvariant();
            Device d;
            if (!byMac.TryGetValue(mac, out d)) { d = new Device { Mac = mac }; byMac[mac] = d; }
            if (MainNode.IsMatch(id)) d.Name = (string)o["Name"];

            ManagementBaseObject outParams;
            try
            {
                var inParams = o.GetMethodParameters("GetDeviceProperties");
                inParams["devicePropertyKeys"] = new[] { BatKey, ConKey };
                outParams = o.InvokeMethod("GetDeviceProperties", inParams, null);
            }
            catch (ManagementException) { continue; }   // device vanished mid-query
            var props = outParams["deviceProperties"] as ManagementBaseObject[];
            if (props == null) continue;
            foreach (var p in props)
            {
                // A property the device lacks comes back as a base-class object with no Data field at all.
                object data = p.Properties.Cast<PropertyData>().Where(pd => pd.Name == "Data").Select(pd => pd.Value).FirstOrDefault();
                string key = p["KeyName"] as string;
                if (data == null || key == null) continue;
                if (key.Equals(BatKey, StringComparison.OrdinalIgnoreCase))
                {
                    int b = Convert.ToInt32(data);
                    if (b >= 0 && b <= 100 && (d.Battery == null || b > d.Battery)) d.Battery = b;
                }
                else if (key.Equals(ConKey, StringComparison.OrdinalIgnoreCase) && data is bool && (bool)data)
                    d.Connected = true;
            }
        }
        return byMac.Values.Where(x => x.Name != null).OrderBy(x => x.Name).ToList();
    }
}

// Settings live in %LOCALAPPDATA%\BtBatteryWidget\config.txt as key=value lines.
static class Config
{
    static readonly string Dir = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "BtBatteryWidget");
    static readonly string FilePath = Path.Combine(Dir, "config.txt");
    public static HashSet<string> Tracked;   // null until the first refresh picks defaults
    public static int? Left, Top;

    public static void Load()
    {
        if (!File.Exists(FilePath)) return;
        Tracked = new HashSet<string>();
        foreach (var line in File.ReadAllLines(FilePath))
        {
            int eq = line.IndexOf('=');
            if (eq < 0) continue;
            string k = line.Substring(0, eq), v = line.Substring(eq + 1);
            int n;
            if (k == "track") Tracked.Add(v);
            else if (k == "left" && int.TryParse(v, out n)) Left = n;
            else if (k == "top" && int.TryParse(v, out n)) Top = n;
        }
    }

    public static void Save()
    {
        Directory.CreateDirectory(Dir);
        var lines = new List<string> { "left=" + Left, "top=" + Top };
        if (Tracked != null) lines.AddRange(Tracked.Select(m => "track=" + m));
        File.WriteAllLines(FilePath, lines);
    }
}

// "Start with Windows" = a value under the current user's Run key, the standard place apps use.
static class Startup
{
    const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run", ValueName = "BtBatteryWidget";
    static string Command { get { return "\"" + Application.ExecutablePath + "\""; } }

    public static bool Enabled
    {
        get
        {
            using (var k = Registry.CurrentUser.OpenSubKey(RunKey))
                return k != null && Command.Equals(k.GetValue(ValueName) as string, StringComparison.OrdinalIgnoreCase);
        }
        set
        {
            using (var k = Registry.CurrentUser.CreateSubKey(RunKey))
            {
                if (value) k.SetValue(ValueName, Command);
                else k.DeleteValue(ValueName, false);
            }
        }
    }
}

static class Native
{
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern IntPtr FindWindow(string cls, string name);
    [DllImport("user32.dll")] public static extern int SetWindowLong(IntPtr h, int index, int value);
    [DllImport("user32.dll")] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string name);
    [DllImport("dwmapi.dll")] public static extern int DwmSetWindowAttribute(IntPtr h, int attr, ref int value, int size);
}

class Widget : Form
{
    static readonly Color Bg = Color.FromArgb(30, 30, 30), Light = Color.FromArgb(225, 225, 225), Gray = Color.FromArgb(136, 136, 136);
    static readonly Color Green = Color.FromArgb(76, 175, 80), Amber = Color.FromArgb(255, 193, 7), Red = Color.FromArgb(244, 67, 54);

    readonly Font titleFont = new Font("Segoe UI Semibold", 10f);
    readonly Font rowFont = new Font("Segoe UI", 9.5f);
    readonly Font pctFont = new Font("Segoe UI Semibold", 9.5f);
    readonly Font smallFont = new Font("Segoe UI", 7.5f);
    readonly System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer { Interval = 5 * 60 * 1000 };
    readonly float scale;
    List<Device> last = new List<Device>();
    string status = "Refreshing...";
    bool busy;
    Rectangle refreshRect;
    Point dragOffset;
    bool dragging;

    public Widget()
    {
        Text = "Bluetooth battery";
        FormBorderStyle = FormBorderStyle.None;
        StartPosition = FormStartPosition.Manual;
        BackColor = Bg;
        DoubleBuffered = true;
        Opacity = 0.92;
        using (var g = CreateGraphics()) scale = g.DpiX / 96f;
        Size = new Size(S(250), S(80));

        // Default spot is the top-right corner; a saved spot is used only if it is still on a screen.
        var wa = Screen.PrimaryScreen.WorkingArea;
        Location = new Point(wa.Right - Width - S(20), wa.Top + S(20));
        if (Config.Left != null && Config.Top != null)
        {
            var p = new Point(Config.Left.Value, Config.Top.Value);
            if (Screen.AllScreens.Any(sc => sc.WorkingArea.Contains(p))) Location = p;
        }

        ContextMenuStrip = new ContextMenuStrip();
        ContextMenuStrip.Opening += BuildMenu;
        timer.Tick += delegate { RefreshDevices(); };
    }

    int S(int px) { return (int)Math.Round(px * scale); }

    public bool ExitRequested;   // false when the window went away because Explorer restarted

    // The top-level window that holds the desktop icons: Progman, or a WorkerW on some setups.
    static IntPtr DesktopWindow()
    {
        IntPtr progman = Native.FindWindow("Progman", null);
        if (Native.FindWindowEx(progman, IntPtr.Zero, "SHELLDLL_DefView", null) != IntPtr.Zero) return progman;
        for (IntPtr w = IntPtr.Zero; (w = Native.FindWindowEx(IntPtr.Zero, w, "WorkerW", null)) != IntPtr.Zero; )
            if (Native.FindWindowEx(w, IntPtr.Zero, "SHELLDLL_DefView", null) != IntPtr.Zero) return w;
        return progman;
    }

    // WS_EX_TOOLWINDOW keeps it out of Alt+Tab and the taskbar.
    protected override CreateParams CreateParams
    {
        get { var cp = base.CreateParams; cp.ExStyle |= 0x80; return cp; }
    }

    protected override void OnFormClosing(FormClosingEventArgs e) { ExitRequested = true; base.OnFormClosing(e); }

    protected override void OnHandleCreated(EventArgs e)
    {
        base.OnHandleCreated(e);
        int round = 2;   // DWMWA_WINDOW_CORNER_PREFERENCE = round (Windows 11; ignored elsewhere)
        Native.DwmSetWindowAttribute(Handle, 33, ref round, sizeof(int));
    }

    protected override void OnShown(EventArgs e)
    {
        base.OnShown(e);
        // Owned by the desktop window: it sits just above the desktop, under every app, and stays
        // visible when "Show desktop" (Win+D) brings the desktop to the front. Set here because
        // WinForms resets a form's owner while creating it. HWNDs fit in 32 bits, so SetWindowLong is safe on 64-bit.
        Native.SetWindowLong(Handle, -8, DesktopWindow().ToInt32());   // GWL_HWNDPARENT = owner
        StayBehindApps();
        RefreshDevices();
        timer.Start();
    }

    protected override void OnActivated(EventArgs e) { base.OnActivated(e); StayBehindApps(); }

    // Bottom of the stack; being owned by the desktop keeps it from dropping behind the desktop itself.
    void StayBehindApps()
    {
        Native.SetWindowPos(Handle, (IntPtr)1, 0, 0, 0, 0, 0x0013);   // HWND_BOTTOM; NOSIZE | NOMOVE | NOACTIVATE
    }

    void RefreshDevices()
    {
        if (busy) return;
        busy = true;
        status = "Refreshing...";
        Invalidate();
        ThreadPool.QueueUserWorkItem(delegate
        {
            List<Device> result = null;
            string error = null;
            try { result = Bluetooth.Read(); }
            catch (Exception ex) { error = ex.Message; }   // shown in the widget instead of crashing it
            try { BeginInvoke((Action)(() => FinishRefresh(result, error))); }
            catch (InvalidOperationException) { }   // widget closed while refreshing
        });
    }

    void FinishRefresh(List<Device> result, string error)
    {
        busy = false;
        if (result != null)
        {
            last = result;
            if (Config.Tracked == null)
            {
                // First run: track every device that reports a battery level.
                Config.Tracked = new HashSet<string>(result.Where(d => d.Battery != null).Select(d => d.Mac));
                Config.Save();
            }
            status = "Updated " + DateTime.Now.ToString("HH:mm");
        }
        else status = "Refresh failed: " + error;
        Invalidate();
    }

    void BuildMenu(object sender, CancelEventArgs e)
    {
        var menu = ContextMenuStrip;
        menu.Items.Clear();
        menu.Items.Add("Refresh now", null, delegate { RefreshDevices(); });

        var devices = new ToolStripMenuItem("Devices");
        foreach (var d in last)
        {
            string label = d.Name.Replace("&", "&&") + (d.Battery != null ? "  (" + d.Battery + "%)" : "  (no battery info)");
            var item = new ToolStripMenuItem(label) { CheckOnClick = true };
            item.Checked = Config.Tracked != null && Config.Tracked.Contains(d.Mac);
            string mac = d.Mac;
            item.Click += delegate
            {
                if (Config.Tracked == null) Config.Tracked = new HashSet<string>();
                if (item.Checked) Config.Tracked.Add(mac); else Config.Tracked.Remove(mac);
                Config.Save();
                Invalidate();
            };
            devices.DropDownItems.Add(item);
        }
        if (devices.DropDownItems.Count == 0) devices.DropDownItems.Add(new ToolStripMenuItem("(none found yet)") { Enabled = false });
        // Keep the list open so several devices can be ticked in one go.
        devices.DropDown.Closing += (o, a) => { if (a.CloseReason == ToolStripDropDownCloseReason.ItemClicked) a.Cancel = true; };
        menu.Items.Add(devices);

        var startup = new ToolStripMenuItem("Start with Windows") { CheckOnClick = true, Checked = Startup.Enabled };
        startup.Click += delegate { Startup.Enabled = startup.Checked; };
        menu.Items.Add(startup);
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add("Exit", null, delegate { Close(); });
        e.Cancel = false;   // the strip starts empty, so WinForms would otherwise cancel opening
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        int pad = S(14), y = S(10), w = ClientSize.Width - 2 * pad;

        TextRenderer.DrawText(g, "Bluetooth battery", titleFont, new Point(pad, y), Color.FromArgb(238, 238, 238), TextFormatFlags.NoPadding);
        Size rs = TextRenderer.MeasureText("↻", titleFont, Size.Empty, TextFormatFlags.NoPadding);
        refreshRect = new Rectangle(pad + w - rs.Width - S(2), y - S(2), rs.Width + S(4), rs.Height + S(4));
        TextRenderer.DrawText(g, "↻", titleFont, new Point(pad + w - rs.Width, y), busy ? Gray : Light, TextFormatFlags.NoPadding);
        y += titleFont.Height + S(8);

        var shown = last.Where(d => d.Connected && Config.Tracked != null && Config.Tracked.Contains(d.Mac)).ToList();
        if (shown.Count == 0)
        {
            TextRenderer.DrawText(g, busy ? "Looking for devices..." : "No tracked devices connected.", rowFont, new Point(pad, y), Gray, TextFormatFlags.NoPadding);
            y += rowFont.Height + S(6);
        }
        foreach (var d in shown)
        {
            Color c = d.Battery == null ? Gray : d.Battery >= 50 ? Green : d.Battery >= 20 ? Amber : Red;
            string pct = d.Battery == null ? "—" : d.Battery + "%";
            Size ps = TextRenderer.MeasureText(pct, pctFont, Size.Empty, TextFormatFlags.NoPadding);
            TextRenderer.DrawText(g, pct, pctFont, new Point(pad + w - ps.Width, y), c, TextFormatFlags.NoPadding);
            TextRenderer.DrawText(g, d.Name, rowFont, new Rectangle(pad, y, w - ps.Width - S(8), rowFont.Height), Light,
                TextFormatFlags.NoPadding | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
            y += rowFont.Height + S(3);
            using (var track = new SolidBrush(Color.FromArgb(60, 60, 60))) g.FillRectangle(track, pad, y, w, S(3));
            if (d.Battery != null)
                using (var fill = new SolidBrush(c)) g.FillRectangle(fill, pad, y, w * d.Battery.Value / 100, S(3));
            y += S(3) + S(9);
        }

        TextRenderer.DrawText(g, status, smallFont, new Point(pad, y), Gray, TextFormatFlags.NoPadding);
        y += smallFont.Height + S(10);
        if (ClientSize.Height != y) ClientSize = new Size(ClientSize.Width, y);   // grows/shrinks with the list
    }

    protected override void OnMouseDown(MouseEventArgs e)
    {
        base.OnMouseDown(e);
        if (e.Button != MouseButtons.Left) return;
        if (refreshRect.Contains(e.Location)) { RefreshDevices(); return; }
        dragging = true;
        dragOffset = e.Location;
    }

    protected override void OnMouseMove(MouseEventArgs e)
    {
        base.OnMouseMove(e);
        Cursor = refreshRect.Contains(e.Location) ? Cursors.Hand : Cursors.Default;
        if (dragging) Location = new Point(Cursor.Position.X - dragOffset.X, Cursor.Position.Y - dragOffset.Y);
    }

    protected override void OnMouseUp(MouseEventArgs e)
    {
        base.OnMouseUp(e);
        if (!dragging) return;
        dragging = false;
        Config.Left = Left; Config.Top = Top;
        Config.Save();
    }
}

static class Program
{
    [STAThread]
    static void Main(string[] args)
    {
        if (args.Length > 0 && args[0] == "--selftest") { SelfTest(); return; }

        bool firstInstance;
        using (new Mutex(true, @"Local\BtBatteryWidget", out firstInstance))
        {
            if (!firstInstance) return;   // already running
            Native.SetProcessDPIAware();
            Application.EnableVisualStyles();
            Config.Load();
            while (true)
            {
                // Wait for Explorer (it may not be up yet at sign-in, or may be restarting).
                while (Native.FindWindow("Progman", null) == IntPtr.Zero) Thread.Sleep(2000);
                var widget = new Widget();
                Application.Run(widget);
                if (widget.ExitRequested) break;   // otherwise Explorer restarted and took the window with it
                Thread.Sleep(2000);
            }
        }
    }

    // Prints what the widget would see and exits 0 if every entry looks sane.
    static void SelfTest()
    {
        var list = Bluetooth.Read();
        int bad = 0;
        foreach (var d in list)
        {
            Console.WriteLine("{0,-28} {1,5} {2,-4} {3}", d.Name, d.Battery == null ? "-" : d.Battery + "%", d.Connected ? "on" : "off", d.Mac);
            if (!Regex.IsMatch(d.Mac, "^[0-9A-F]{12}$") || string.IsNullOrEmpty(d.Name)) bad++;
        }
        bool ok = list.Count > 0 && bad == 0;
        Console.WriteLine(ok
            ? "SELF-TEST OK: " + list.Count + " devices, " + list.Count(d => d.Battery != null) + " with battery"
            : "SELF-TEST FAILED");
        Environment.Exit(ok ? 0 : 1);
    }
}
