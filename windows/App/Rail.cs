using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Text.Json;
using Microsoft.Win32;

namespace TokenRail;

sealed class Rail : Form
{
    readonly string path;
    readonly IEnumerable<(Agent, string)> roots;
    readonly Scanner scanner = new();
    readonly Alerts alerts = new();
    readonly NotifyIcon tray = new();
    readonly ContextMenuStrip menu = new();
    readonly ToolTip tips = new() { InitialDelay = 250, ReshowDelay = 100, AutoPopDelay = 16000 };
    readonly System.Windows.Forms.Timer poll = new() { Interval = 15000 };
    readonly System.Windows.Forms.Timer hover = new() { Interval = 200 };
    readonly Dictionary<Agent, Bitmap> marks = new() {
        [Agent.Claude] = Asset("claude.png"), [Agent.Codex] = Asset("openai.png")
    };
    readonly Bitmap darkOrb = Asset("orb.png"), lightOrb = Asset("orb-light.png");
    Preferences prefs;
    Settings? settings;
    Dictionary<Agent, Reading> readings = [];
    bool folded, pinned, scanning, failed, dark;
    long hideAfter;
    int target = -1;
    const int SettingsButton = 2;
    float ScaleFactor => DeviceDpi / 96f;
    bool Vertical => prefs.Layout == LayoutMode.Vertical;
    int CellWidth => prefs.Compact ? 82 : 194;
    int CellHeight => prefs.Compact ? 80 : 74;
    Size RailSize => folded ? new(56, 56) : Vertical ? new(CellWidth, CellHeight * 2 + 36)
        : new(CellWidth * 2 + 36, CellHeight);
    Rectangle Cell(int i) => new(Vertical ? 0 : CellWidth * i, Vertical ? CellHeight * i : 0, CellWidth, CellHeight);
    Rectangle Gear => Vertical ? new(0, 2 * CellHeight, CellWidth, 36) : new(2 * CellWidth, 0, 36, CellHeight);
    protected override bool ShowWithoutActivation => true;

    static readonly Dictionary<string, string[][]> iconColors = LoadIconColors();

    static Dictionary<string, string[][]> LoadIconColors()
    {
        using var stream = typeof(Rail).Assembly.GetManifestResourceStream("Icons.colors.json")!;
        return JsonSerializer.Deserialize<Dictionary<string, string[][]>>(stream)!;
    }

    static Bitmap Asset(string name)
    {
        using var stream = typeof(Rail).Assembly.GetManifestResourceStream(name)!;
        using var image = Image.FromStream(stream);
        return new Bitmap(image);
    }

    public Rail(string path, IEnumerable<(Agent, string)> roots, bool smoke = false)
    {
        this.path = path;
        this.roots = roots;
        prefs = Preferences.Load(path);
        Text = "TokenRail";
        Icon = Icon.ExtractAssociatedIcon(Environment.ProcessPath!);
        FormBorderStyle = FormBorderStyle.None;
        ShowInTaskbar = false;
        StartPosition = FormStartPosition.Manual;
        DoubleBuffered = true;
        TopMost = !smoke;
        AutoScaleMode = AutoScaleMode.None;
        menu.Items.Add("Settings…", null, (_, _) => OpenSettings());
        menu.Items.Add("Refresh now", null, (_, _) => _ = RefreshUsage());
        var pin = menu.Items.Add("Pin open", null, (_, _) => Pin());
        var toggle = menu.Items.Add("Hide rail", null, (_, _) => Toggle());
        menu.Opening += (_, _) => {
            pin.Text = pinned ? "Unpin" : "Pin open";
            pin.Enabled = prefs.Fold;
            toggle.Text = Visible ? "Hide rail" : "Show rail";
        };
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add("Quit TokenRail", null, (_, _) => Close());
        ContextMenuStrip = menu;
        tray.ContextMenuStrip = menu;
        tray.Icon = Icon;
        tray.Text = "TokenRail • Checking local logs";
        tray.MouseClick += (_, e) => { if (e.Button == MouseButtons.Left) Toggle(); };
        tray.Visible = !smoke;
        poll.Tick += (_, _) => { Place(); _ = RefreshUsage(); };
        hover.Tick += (_, _) => {
            if (!Visible || !prefs.Fold || menu.Visible) return;
            if (Bounds.Contains(Cursor.Position))
            {
                hideAfter = Environment.TickCount64 + 1100;
                if (folded) Expand();
            }
            else if (!pinned && !folded && Environment.TickCount64 >= hideAfter && settings == null)
            {
                folded = true;
                Place();
            }
        };
        MouseMove += (_, e) => {
            if (folded) { Expand(); return; }
            var i = Hit(e.Location);
            if (i == target) return;
            target = i;
            ShowHint();
            Invalidate();
        };
        MouseLeave += (_, _) => { target = -1; Invalidate(); };
        MouseClick += (_, e) => {
            if (e.Button != MouseButtons.Left) return;
            if (!folded && Hit(e.Location) == SettingsButton) OpenSettings();
            else if (prefs.Fold) Pin();
            else OpenSettings();
        };
        DpiChanged += (_, _) => BeginInvoke(Place);
        Place();
        if (smoke) return;
        Shown += (_, _) => {
            Expand();
            hover.Start();
            poll.Start();
            _ = RefreshUsage();
            if (!File.Exists(path)) OpenSettings(true);
        };
    }

    void Toggle()
    {
        if (Visible) Hide();
        else { Expand(); Show(); }
    }

    void Pin()
    {
        pinned = !pinned;
        Expand();
        if (!Visible) Show();
        ShowHint();
    }

    void Expand()
    {
        folded = false;
        hideAfter = Environment.TickCount64 + 3000;
        Place();
    }

    int Hit(Point p) => Gear.Contains((int)(p.X / ScaleFactor), (int)(p.Y / ScaleFactor))
        ? SettingsButton : Math.Clamp((int)((Vertical ? p.Y : p.X) / ScaleFactor) / (Vertical ? CellHeight : CellWidth), 0, 1);

    void OpenSettings(bool first = false)
    {
        if (settings != null) { settings.WindowState = FormWindowState.Normal; settings.Activate(); return; }
        settings = new Settings(prefs, first, next => {
            next.Save(path);
            prefs = next;
            pinned = false;
            Expand();
            if (!Visible) Show();
            _ = RefreshUsage();
        });
        settings.UpdateReadings(readings);
        settings.FormClosed += (_, _) => { settings = null; hideAfter = Environment.TickCount64 + 1200; };
        settings.Show();
    }

    void Place()
    {
        dark = prefs.Theme == Theme.Dark || (prefs.Theme == Theme.System &&
            Registry.GetValue(@"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "AppsUseLightTheme", 1) is 0);
        var display = Screen.AllScreens.FirstOrDefault(s => s.DeviceName == prefs.Display) ?? Screen.PrimaryScreen!;
        var area = display.WorkingArea;
        var size = Size.Round(RailSize * ScaleFactor);
        int margin = (int)(8 * ScaleFactor);
        int dx = Math.Max(0, area.Width - size.Width - 2 * margin);
        int dy = Math.Max(0, area.Height - size.Height - 2 * margin);
        var pos = Math.Clamp(prefs.Position, 0, 100);
        int x = prefs.Edge switch { Edge.Left => 0, Edge.Right => dx, _ => dx * pos / 100 };
        int y = prefs.Edge switch { Edge.Top => 0, Edge.Bottom => dy, _ => dy * pos / 100 };
        var bounds = new Rectangle(new Point(area.Left + margin + x, area.Top + margin + y), size);
        if (Bounds != bounds || Region == null)
        {
            Bounds = bounds;
            using var shape = new GraphicsPath();
            int radius = (int)((folded ? 28 : 20) * ScaleFactor);
            shape.AddRoundedRectangle(ClientRectangle, new Size(radius, radius));
            Region = new Region(shape);
            target = -1;
            tips.SetToolTip(this, null);
        }
        Invalidate();
    }

    async Task RefreshUsage()
    {
        if (scanning) return;
        scanning = true;
        var day = DateOnly.FromDateTime(DateTime.Today);
        try
        {
            var next = await Task.Run(() => scanner.Scan(roots, day));
            if (IsDisposed) return;
            failed = false;
            readings = next;
            settings?.UpdateReadings(readings);
            var warnings = new List<string>();
            foreach (var (agent, r) in readings)
            {
                var (ratio, label) = prefs.For(agent).Limit(r.Tokens);
                if (prefs.Notify && alerts.Check(day, agent, ratio) > 0)
                    warnings.Add($"{NameOf(agent)} · {label} at {ratio:P0}");
            }
            if (warnings.Count > 0)
                tray.ShowBalloonTip(6000, "TokenRail • Daily limits", string.Join("\n", warnings), ToolTipIcon.Warning);
            tray.Text = $"TokenRail • Today\nClaude {Value(Agent.Claude).Text}  ·  Codex {Value(Agent.Codex).Text}";
            ShowHint();
            Invalidate();
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or ArgumentException)
        {
            failed = true;
            tray.Text = "TokenRail • Scan failed. Refresh to retry.";
            Invalidate();
        }
        finally { scanning = false; }
    }

    static string NameOf(Agent a) => a == Agent.Claude ? "Claude Code" : "Codex";

    static string Short(decimal n) => n switch {
        >= 1_000_000_000 => $"{n / 1_000_000_000:0.#}B",
        >= 1_000_000 => $"{n / 1_000_000:0.#}M",
        >= 1_000 => $"{n / 1_000:0.#}k",
        _ => n.ToString("0")
    };

    (string Text, string Label) Value(Agent agent)
    {
        if (failed) return ("!", "Retry");
        if (!readings.TryGetValue(agent, out var r)) return ("…", "Scanning");
        if (r.Errors > 0 && r.Responses == 0) return ("!", "Partial scan");
        if (r.Files == 0) return ("—", "No logs");
        var b = prefs.For(agent);
        var (ratio, label) = b.Limit(r.Tokens);
        if (prefs.Metric == Metric.LimitOrTokens && label != "") return (ratio > 99 ? ">9900%" : $"{ratio:0.#%}", label);
        if (prefs.Metric == Metric.Cost)
        {
            if (!b.Priced) return ("—", "Set rates");
            decimal usd = b.Estimate(r.Tokens);
            return (usd >= 1000 ? "$" + Short(usd) : $"$\u2009{usd:0.00}", "Est. USD");
        }
        return b.Cap > 0 || (b.Dollars > 0 && b.Priced)
            ? (Short(r.Tokens.Total), "Processed") : (Short(r.Tokens.Fresh), "New tokens");
    }

    void ShowHint()
    {
        if (target < 0) return;
        if (target == SettingsButton) { tips.SetToolTip(this, "TokenRail settings"); return; }
        var agent = (Agent)target;
        if (!readings.TryGetValue(agent, out var r)) return;
        var b = prefs.For(agent);
        var t = r.Tokens;
        string hint = $"{NameOf(agent)} · Today\n";
        if (failed || r.Errors > 0) hint += "Incomplete scan. Refresh to retry.\n";
        hint += r.Files == 0 ? "No logs found. Run a prompt in the CLI." :
            $"{t.Fresh:N0} new  ·  {t.Total:N0} processed\n{t.Input:N0} input  ·  {t.Output:N0} output\n" +
            $"{t.Read:N0} cache reads  ·  {t.Write:N0} writes";
        if (b.Cap > 0) hint += $"\nDaily cap {b.Cap:N0} tokens";
        if (b.Priced) hint += $"\nEst. USD \u0024{b.Estimate(t):N4}" + (b.Dollars > 0 ? $" / \u0024{b.Dollars:N2}" : "");
        if (prefs.Fold) hint += pinned ? "\nClick to unpin" : "\nClick to pin";
        tips.SetToolTip(this, hint);
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
        g.TextRenderingHint = System.Drawing.Text.TextRenderingHint.AntiAliasGridFit;
        g.ScaleTransform(ScaleFactor, ScaleFactor);
        var ink = dark ? Color.WhiteSmoke : Color.FromArgb(30, 28, 43);
        var muted = dark ? Color.FromArgb(184, 184, 199) : Color.FromArgb(84, 84, 102);
        g.Clear(dark ? Color.FromArgb(26, 26, 35) : Color.FromArgb(248, 248, 252));
        var red = Color.FromArgb(255, 88, 111);
        var amber = Color.FromArgb(255, 174, 45);
        if (folded)
        {
            g.DrawImage(dark ? darkOrb : lightOrb, -5, 0, 66, 55);
            var peak = readings.Count == 0 ? 0 : readings.Max(pair => prefs.For(pair.Key).Limit(pair.Value.Tokens).Ratio);
            if (peak >= .8m || failed)
            {
                using var dot = new SolidBrush(peak >= 1 || failed ? red : amber);
                g.FillEllipse(dot, 24, 45, 8, 8);
            }
            return;
        }
        using var format = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center,
            FormatFlags = StringFormatFlags.NoWrap, Trimming = StringTrimming.EllipsisCharacter };
        void Label(string text, Color color, int size, Rectangle rect, bool bold = false, string font = "Segoe UI")
        {
            using var type = new Font(font, size, bold ? FontStyle.Bold : FontStyle.Regular, GraphicsUnit.Pixel);
            using var brush = new SolidBrush(color);
            g.DrawString(text, type, brush, rect, format);
        }
        if (target >= 0)
        {
            using var highlight = new SolidBrush(Color.FromArgb(19, ink));
            g.FillRectangle(highlight, target == SettingsButton ? Gear : Cell(target));
        }
        foreach (var (agent, mark) in marks)
        {
            var box = Cell((int)agent);
            int cx = box.X + (prefs.Compact ? CellWidth / 2 : 36);
            int cy = box.Y + (prefs.Compact ? 29 : CellHeight / 2);
            var (ratio, label) = prefs.For(agent).Limit(readings.GetValueOrDefault(agent)?.Tokens ?? default);
            if (label != "")
            {
                var ring = new Rectangle(cx - 22, cy - 22, 44, 44);
                using var track = new Pen(Color.FromArgb(52, ink), 3) { DashStyle = DashStyle.Dot };
                g.DrawEllipse(track, ring);
                using var arc = new Pen(ratio >= 1 ? red : ratio >= .8m ? amber :
                    agent == Agent.Claude ? Color.FromArgb(182, 136, 255) : Color.FromArgb(54, 210, 175), 3.5f)
                    { StartCap = LineCap.Round, EndCap = LineCap.Round };
                if (ratio > 0) g.DrawArc(arc, ring, -90, (float)Math.Min(1, ratio) * 360);
            }
            if (prefs.ColoredIcons)
            {
                var name = agent == Agent.Claude ? "claude" : "openai";
                var color = ColorTranslator.FromHtml(iconColors[name][0][dark ? 0 : 1]);
                using var tint = new ImageAttributes();
                tint.SetColorMatrix(new ColorMatrix {
                    Matrix00 = 0, Matrix11 = 0, Matrix22 = 0,
                    Matrix40 = color.R / 255f, Matrix41 = color.G / 255f, Matrix42 = color.B / 255f
                });
                g.DrawImage(mark, new Rectangle(cx - 13, cy - 13, 26, 26),
                    0, 0, mark.Width, mark.Height, GraphicsUnit.Pixel, tint);
            }
            else
            {
                var accent = agent == Agent.Claude ? Color.FromArgb(213, 108, 70) : Color.FromArgb(27, 143, 123);
                using var fill = new SolidBrush(accent);
                g.FillEllipse(fill, cx - 17, cy - 17, 34, 34);
                g.DrawImage(mark, cx - 11, cy - 11, 22, 22);
            }
            var value = Value(agent);
            if (prefs.Compact)
                Label(value.Text, ink, 14, new(box.X, box.Y + 52, CellWidth, 23), true);
            else
            {
                Label(NameOf(agent), muted, 12, new(box.X + 62, box.Y + 6, 122, 18));
                Label(value.Text, ink, 18, new(box.X + 62, box.Y + 22, 122, 26), true);
                Label(value.Label, muted, 11, new(box.X + 62, box.Y + 48, 122, 18));
            }
        }
        Label("\uE713", pinned ? Color.MediumPurple : muted, 17, Gear, font: "Segoe MDL2 Assets");
    }

    internal void CheckViews()
    {
        _ = Handle;
        readings = scanner.Scan(roots, DateOnly.FromDateTime(DateTime.Today));
        if (readings[Agent.Claude].Tokens.Total != 820) throw new InvalidDataException("Fixture scan failed");
        foreach (var view in new[] { prefs, prefs with { ColoredIcons = false },
            prefs with { Compact = false, Layout = LayoutMode.Horizontal, Theme = Theme.Dark } })
        {
            prefs = view;
            Place();
            using var image = new Bitmap(Width, Height);
            DrawToBitmap(image, ClientRectangle);
        }
        folded = true;
        Place();
        using var orb = new Bitmap(Width, Height);
        DrawToBitmap(orb, ClientRectangle);
        using var dialog = new Settings(prefs, true, _ => { });
        dialog.UpdateReadings(readings);
        _ = dialog.Handle;
    }

    protected override void Dispose(bool disposing)
    {
        if (disposing)
        {
            settings?.Dispose();
            hover.Dispose();
            poll.Dispose();
            tray.Dispose();
            tips.Dispose();
            menu.Dispose();
            darkOrb.Dispose();
            lightOrb.Dispose();
            foreach (var mark in marks.Values) mark.Dispose();
        }
        base.Dispose(disposing);
    }
}
